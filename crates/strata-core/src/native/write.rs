use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use liblzma::stream::{Check, Filters, LzmaOptions, Stream};
use tempfile::NamedTempFile;

use super::*;
use crate::analyze::{self, Route};
use crate::source::{self, SourceFile};
use crate::{pipeline, recovery, CreateOptions, Level, Progress, Report};

fn block_size(codec: Codec, level: Level) -> usize {
    let mib = match (codec, level) {
        (Codec::Store, _) => 4,
        (_, Level::Fast) => 4,
        (Codec::Zstd, Level::Normal) => 8,
        (Codec::Zstd, Level::Max) => 16,
        (_, Level::Normal) => 8,
        (_, Level::Max) => 32,
    };
    mib << 20
}

pub(crate) fn default_threads(level: Level) -> usize {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    // Higher levels need far more memory per thread.
    match level {
        Level::Fast => cores,
        Level::Normal => cores.min(8),
        Level::Max => cores.min(4),
    }
}

fn compress(raw: &[u8], codec: Codec, level: Level) -> Result<Vec<u8>> {
    match codec {
        Codec::Store => Ok(raw.to_vec()),
        Codec::Zstd => {
            let level = match level {
                Level::Fast => 3,
                Level::Normal => 12,
                Level::Max => 19,
            };
            Ok(zstd::bulk::compress(raw, level)?)
        }
        Codec::Lzma | Codec::LzmaX86 => {
            let preset = match level {
                Level::Fast => 2,
                Level::Normal => 6,
                Level::Max => 9,
            };
            let mut options = LzmaOptions::new_preset(preset).map_err(Error::other)?;
            options.dict_size((raw.len() as u32).max(4096));
            let mut filters = Filters::new();
            if codec == Codec::LzmaX86 {
                filters.x86();
            }
            filters.lzma2(&options);
            let stream = Stream::new_stream_encoder(&filters, Check::None).map_err(Error::other)?;
            let mut encoder = liblzma::write::XzEncoder::new_stream(Vec::new(), stream);
            encoder.write_all(raw)?;
            Ok(encoder.finish()?)
        }
    }
}

struct Piece {
    entry: usize,
    offset: u64,
    len: u64,
}

struct Job {
    codec: Codec,
    raw: Vec<u8>,
    pieces: Vec<Piece>,
    /// Files whose last byte is in this block: (entry, size, hash).
    finished: Vec<(usize, u64, [u8; 32])>,
}

impl Job {
    fn new(codec: Codec, capacity: usize) -> Job {
        Job {
            codec,
            raw: Vec::with_capacity(capacity),
            pieces: Vec::new(),
            finished: Vec::new(),
        }
    }
    fn is_empty(&self) -> bool {
        self.pieces.is_empty() && self.finished.is_empty()
    }
}

struct Packed {
    block: Block,
    data: Vec<u8>,
    pieces: Vec<Piece>,
}

/// Compresses and seals one block. `offset` is filled in when it is written.
fn pack(
    raw: &[u8],
    codec: Codec,
    level: Level,
    key: Option<&Key>,
    header: &[u8; HEADER_LEN],
) -> Result<(Block, Vec<u8>)> {
    let mut used = codec;
    let mut data = compress(raw, codec, level)?;
    if data.len() >= raw.len() {
        used = Codec::Store;
        data = raw.to_vec();
    }
    let id = u64::from_le_bytes(crate::crypto::random()?);
    if let Some(key) = key {
        data = key.seal(&data, &block_aad(header, id))?;
    }
    let block = Block {
        offset: 0,
        stored_len: data.len() as u64,
        raw_len: raw.len() as u64,
        codec: used,
        id,
        hash: *blake3::hash(raw).as_bytes(),
    };
    Ok((block, data))
}

/// An archive being written to a temporary file beside its destination.
pub(super) struct Builder {
    temp: NamedTempFile,
    position: u64,
    header: [u8; HEADER_LEN],
    key: Option<Key>,
    pub index: Index,
}

impl Builder {
    pub fn new(output: &Path, header: Header, key: Option<Key>) -> Result<Builder> {
        let parent = match output.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let mut temp = tempfile::Builder::new()
            .prefix(".strata-")
            .suffix(".part")
            .tempfile_in(parent)?;
        let header = header.encode();
        temp.write_all(&header)?;
        Ok(Builder {
            temp,
            position: HEADER_LEN as u64,
            header,
            key,
            index: Index::default(),
        })
    }

    pub fn push_stored(&mut self, mut block: Block, data: &[u8]) -> Result<u32> {
        block.offset = self.position;
        self.temp.write_all(data)?;
        self.position += data.len() as u64;
        self.index.blocks.push(block);
        u32::try_from(self.index.blocks.len() - 1).map_err(Error::other)
    }

    pub fn push_raw(&mut self, raw: &[u8], codec: Codec, level: Level) -> Result<u32> {
        let (block, data) = pack(raw, codec, level, self.key.as_ref(), &self.header)?;
        self.push_stored(block, &data)
    }

    pub fn add_files(
        &mut self,
        files: Vec<SourceFile>,
        options: &CreateOptions,
        progress: &Progress,
        report: &mut Report,
    ) -> Result<()> {
        let level = options.level;
        let first = self.index.entries.len();
        // One queue per codec, so that similar data shares a solid block.
        let mut queues: [Vec<(usize, PathBuf, String)>; 4] = Default::default();
        for (i, file) in files.iter().enumerate() {
            progress.check()?;
            self.index.entries.push(Entry {
                path: file.name.clone(),
                dir: file.is_dir,
                size: 0,
                modified: file.modified,
                readonly: file.readonly,
                extents: Vec::new(),
                hash: [0; 32],
            });
            if file.is_dir {
                continue;
            }
            let route = analyze::route(&file.name, &source::head(&file.path)?);
            let queue = match route {
                Route::Store => {
                    report.stored += 1;
                    0
                }
                Route::Zstd => {
                    report.zstd += 1;
                    1
                }
                // LZMA is too slow to be worth it when speed was asked for.
                Route::Lzma | Route::LzmaX86 if level == Level::Fast => {
                    report.zstd += 1;
                    1
                }
                Route::Lzma => {
                    report.lzma += 1;
                    2
                }
                Route::LzmaX86 => {
                    report.lzma += 1;
                    3
                }
            };
            queues[queue].push((first + i, file.path.clone(), file.name.clone()));
        }
        // Neighbouring files of the same type compress better together.
        for queue in &mut queues {
            queue.sort_by_cached_key(|(_, _, name)| {
                let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                (ext, name.clone())
            });
        }

        let threads = options.threads.unwrap_or_else(|| default_threads(level));
        let header = self.header;
        let key = self.key.take();
        let result = pipeline::ordered(
            threads,
            |emit| {
                let codecs = [Codec::Store, Codec::Zstd, Codec::Lzma, Codec::LzmaX86];
                for (codec, queue) in codecs.into_iter().zip(&queues) {
                    let capacity = block_size(codec, level);
                    let mut job = Job::new(codec, 0);
                    for (entry, path, name) in queue {
                        progress.check()?;
                        progress.set_current(name);
                        let mut file = File::open(path)?;
                        let mut hasher = blake3::Hasher::new();
                        let mut size = 0u64;
                        loop {
                            let start = job.raw.len();
                            let room = (capacity - start) as u64;
                            let n = (&mut file).take(room).read_to_end(&mut job.raw)?;
                            if n > 0 {
                                hasher.update(&job.raw[start..]);
                                job.pieces.push(Piece {
                                    entry: *entry,
                                    offset: start as u64,
                                    len: n as u64,
                                });
                                size += n as u64;
                            }
                            if job.raw.len() == capacity {
                                emit(std::mem::replace(&mut job, Job::new(codec, capacity)))?;
                            }
                            if (n as u64) < room {
                                break;
                            }
                        }
                        job.finished
                            .push((*entry, size, *hasher.finalize().as_bytes()));
                    }
                    if !job.is_empty() {
                        emit(job)?;
                    }
                }
                Ok(())
            },
            |job: Job| {
                progress.check()?;
                let (block, data) = if job.raw.is_empty() {
                    (None, Vec::new())
                } else {
                    let (b, d) = pack(&job.raw, job.codec, level, key.as_ref(), &header)?;
                    (Some(b), d)
                };
                let packed = block.map(|block| Packed {
                    block,
                    data,
                    pieces: job.pieces,
                });
                Ok((packed, job.finished))
            },
            |(packed, finished)| {
                if let Some(packed) = packed {
                    let raw_len = packed.block.raw_len;
                    let number = self.push_stored(packed.block, &packed.data)?;
                    for p in packed.pieces {
                        self.index.entries[p.entry].extents.push(Extent {
                            block: number,
                            offset: p.offset,
                            len: p.len,
                        });
                    }
                    progress.add(raw_len);
                }
                for (entry, size, hash) in finished {
                    let e = &mut self.index.entries[entry];
                    e.size = size;
                    e.hash = hash;
                    report.files += 1;
                    report.bytes_in += size;
                }
                Ok(())
            },
        );
        self.key = key;
        result
    }

    pub fn finish(mut self, output: &Path, progress: &Progress) -> Result<u64> {
        let json = serde_json::to_vec(&self.index).map_err(Error::other)?;
        let mut data = zstd::bulk::compress(&json, 9)?;
        if let Some(key) = &self.key {
            data = key.seal(&data, &index_aad(&self.header))?;
        }
        let mut trailer = Trailer {
            index_offset: self.position,
            index_len: data.len() as u64,
            index_raw_len: json.len() as u64,
            recovery_offset: 0,
            recovery_len: 0,
        };
        self.temp.write_all(&data)?;
        self.position += data.len() as u64;

        if self.index.recovery_percent > 0 {
            progress.set_current("Building recovery data");
            self.temp.flush()?;
            trailer.recovery_offset = self.position;
            trailer.recovery_len = recovery::append(
                self.temp.as_file_mut(),
                self.position,
                self.index.recovery_percent,
                progress,
            )?;
            self.position += trailer.recovery_len;
        }
        self.temp
            .as_file_mut()
            .seek(SeekFrom::Start(self.position))?;
        for _ in 0..2 {
            self.temp.write_all(&trailer.encode())?;
        }
        self.temp.as_file_mut().sync_all()?;
        self.temp.persist(output).map_err(|e| Error::Io(e.error))?;
        Ok(self.position + 2 * TRAILER_LEN as u64)
    }
}

pub(super) fn percent(requested: u8) -> Result<u8> {
    if requested > 30 {
        return Err(Error::other("recovery percentage must be 30 or less"));
    }
    Ok(requested)
}

pub fn create(
    output: &Path,
    inputs: &[PathBuf],
    options: &CreateOptions,
    progress: &Progress,
) -> Result<Report> {
    let mut report = Report::default();
    let files = source::collect(inputs, output, &mut report.skipped)?;
    progress.total.store(
        files.iter().map(|f| f.size).sum(),
        std::sync::atomic::Ordering::Relaxed,
    );
    let header = Header {
        encrypted: options.password.is_some(),
        salt: crate::crypto::random()?,
        kdf: KdfParams::default(),
    };
    let key = header.key(options.password.as_deref())?;
    let mut builder = Builder::new(output, header, key)?;
    builder.index.recovery_percent = percent(options.recovery_percent)?;
    builder.add_files(files, options, progress, &mut report)?;
    report.bytes_out = builder.finish(output, progress)?;
    Ok(report)
}
