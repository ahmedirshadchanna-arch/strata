use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use liblzma::stream::Stream;

use super::*;
use crate::safety::{Extractor, Pending};
use crate::{pipeline, EntryInfo, Progress};

const DAMAGED: &str = "damaged data; try `strata repair` if the archive has recovery records";

/// An opened `.strata` archive. Opening reads only the header and index.
pub struct Archive {
    path: PathBuf,
    pub(super) header: Header,
    header_bytes: [u8; HEADER_LEN],
    pub(super) key: Option<Key>,
    pub(super) index: Index,
}

pub(super) fn decode(
    block: &Block,
    mut data: Vec<u8>,
    key: Option<&Key>,
    header: &[u8; HEADER_LEN],
) -> Result<Vec<u8>> {
    if let Some(key) = key {
        // The password already opened the index, so a failure here is damage.
        data = key
            .open(&data, &block_aad(header, block.id))
            .map_err(|_| Error::corrupt(DAMAGED))?;
    }
    let limit = block.raw_len as usize;
    let raw = match block.codec {
        Codec::Store => data,
        Codec::Zstd => zstd::bulk::decompress(&data, limit).map_err(|_| Error::corrupt(DAMAGED))?,
        Codec::Lzma | Codec::LzmaX86 => {
            let stream = Stream::new_stream_decoder(1 << 30, 0).map_err(Error::other)?;
            let mut raw = Vec::with_capacity(limit);
            liblzma::read::XzDecoder::new_stream(data.as_slice(), stream)
                .take(block.raw_len + 1)
                .read_to_end(&mut raw)
                .map_err(|_| Error::corrupt(DAMAGED))?;
            raw
        }
    };
    if raw.len() != limit || blake3::hash(&raw).as_bytes() != &block.hash {
        return Err(Error::corrupt(DAMAGED));
    }
    Ok(raw)
}

impl Archive {
    pub fn open(path: &Path, password: Option<&str>) -> Result<Archive> {
        let mut file = File::open(path)?;
        let mut header_bytes = [0u8; HEADER_LEN];
        file.read_exact(&mut header_bytes)
            .map_err(|_| Error::corrupt("file is too short"))?;
        let header = Header::decode(&header_bytes)?;
        let key = header.key(password)?;
        let trailer = Trailer::read(&mut file)?;
        if trailer.index_len > MAX_INDEX || trailer.index_raw_len > MAX_INDEX {
            return Err(Error::corrupt("index is implausibly large"));
        }
        let mut data = vec![0; trailer.index_len as usize];
        file.seek(SeekFrom::Start(trailer.index_offset))?;
        file.read_exact(&mut data)?;
        if let Some(key) = &key {
            data = key.open(&data, &index_aad(&header_bytes))?;
        }
        let json = zstd::bulk::decompress(&data, trailer.index_raw_len as usize)
            .map_err(|_| Error::corrupt(DAMAGED))?;
        let index: Index = serde_json::from_slice(&json).map_err(|_| Error::corrupt(DAMAGED))?;
        validate(&index, trailer.index_offset)?;
        Ok(Archive {
            path: path.to_path_buf(),
            header,
            header_bytes,
            key,
            index,
        })
    }

    pub fn recovery_percent(&self) -> u8 {
        self.index.recovery_percent
    }

    pub fn entries(&self) -> Vec<EntryInfo> {
        self.index
            .entries
            .iter()
            .map(|e| EntryInfo {
                path: e.path.clone(),
                is_dir: e.dir,
                size: e.size,
                packed: Some(
                    e.extents
                        .iter()
                        .map(|x| {
                            let b = &self.index.blocks[x.block as usize];
                            (b.stored_len as u128 * x.len as u128 / b.raw_len.max(1) as u128) as u64
                        })
                        .sum(),
                ),
                modified: e.modified,
                encrypted: self.header.encrypted,
                method: e
                    .extents
                    .first()
                    .map(|x| self.index.blocks[x.block as usize].codec.name())
                    .unwrap_or("")
                    .to_string(),
            })
            .collect()
    }

    pub(super) fn stored(&self, file: &mut File, block: &Block) -> Result<Vec<u8>> {
        let mut data = vec![0; block.stored_len as usize];
        file.seek(SeekFrom::Start(block.offset))?;
        file.read_exact(&mut data)?;
        Ok(data)
    }

    pub(super) fn load(&self, file: &mut File, number: u32) -> Result<Vec<u8>> {
        let block = &self.index.blocks[number as usize];
        let data = self.stored(file, block)?;
        decode(block, data, self.key.as_ref(), &self.header_bytes)
    }

    /// Decodes the given blocks in parallel and visits them in order.
    fn for_blocks(
        &self,
        numbers: &[u32],
        progress: &Progress,
        visit: impl FnMut((u32, Vec<u8>)) -> Result<()>,
    ) -> Result<()> {
        let threads = std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .min(8);
        pipeline::ordered(
            threads,
            |emit| {
                let mut file = File::open(&self.path)?;
                for &n in numbers {
                    progress.check()?;
                    let data = self.stored(&mut file, &self.index.blocks[n as usize])?;
                    emit((n, data))?;
                }
                Ok(())
            },
            |(n, data): (u32, Vec<u8>)| {
                let block = &self.index.blocks[n as usize];
                Ok((
                    n,
                    decode(block, data, self.key.as_ref(), &self.header_bytes)?,
                ))
            },
            visit,
        )
    }

    pub(crate) fn extract(&self, sink: &mut Extractor, progress: &Progress) -> Result<()> {
        // block -> (entry, offset within block, length)
        let mut plan: BTreeMap<u32, Vec<(usize, u64, u64)>> = BTreeMap::new();
        let mut total = 0;
        for (i, e) in self.index.entries.iter().enumerate() {
            if !sink.wants(&e.path) {
                continue;
            }
            if e.dir {
                sink.directory(&e.path)?;
            } else if e.extents.is_empty() {
                if let Some(pending) = sink.begin(&e.path)? {
                    sink.commit(pending, e.modified, 0)?;
                }
            } else {
                total += e.size;
                for x in &e.extents {
                    plan.entry(x.block).or_default().push((i, x.offset, x.len));
                }
            }
        }
        progress.total.store(total, Ordering::Relaxed);

        // None marks an entry the sink refused.
        let mut open: HashMap<usize, Option<(Pending, blake3::Hasher, u64)>> = HashMap::new();
        let numbers: Vec<u32> = plan.keys().copied().collect();
        self.for_blocks(&numbers, progress, |(n, raw)| {
            for &(i, offset, len) in &plan[&n] {
                let e = &self.index.entries[i];
                if let Entry::Vacant(slot) = open.entry(i) {
                    progress.set_current(&e.path);
                    let pending = sink.begin(&e.path)?;
                    slot.insert(pending.map(|p| (p, blake3::Hasher::new(), 0)));
                }
                progress.add(len);
                let done = match open.get_mut(&i).and_then(Option::as_mut) {
                    Some((pending, hasher, written)) => {
                        let bytes = &raw[offset as usize..(offset + len) as usize];
                        pending.temp.write_all(bytes)?;
                        hasher.update(bytes);
                        *written += len;
                        *written == e.size
                    }
                    None => false,
                };
                if done {
                    if let Some(Some((pending, hasher, _))) = open.remove(&i) {
                        if hasher.finalize().as_bytes() != &e.hash {
                            return Err(Error::corrupt(format!("checksum mismatch: {}", e.path)));
                        }
                        sink.commit(pending, e.modified, e.size)?;
                    }
                }
            }
            Ok(())
        })
    }

    /// Verifies every block and every file. Returns (files, bytes).
    pub(crate) fn test(&self, progress: &Progress) -> Result<(u64, u64)> {
        let mut plan: BTreeMap<u32, Vec<(usize, u64, u64)>> = BTreeMap::new();
        for (i, e) in self.index.entries.iter().enumerate() {
            for x in &e.extents {
                plan.entry(x.block).or_default().push((i, x.offset, x.len));
            }
        }
        progress.total.store(
            self.index.entries.iter().map(|e| e.size).sum(),
            Ordering::Relaxed,
        );
        let mut hashers: HashMap<usize, blake3::Hasher> = HashMap::new();
        let numbers: Vec<u32> = (0..self.index.blocks.len() as u32).collect();
        self.for_blocks(&numbers, progress, |(n, raw)| {
            for &(i, offset, len) in plan.get(&n).map(Vec::as_slice).unwrap_or_default() {
                hashers
                    .entry(i)
                    .or_default()
                    .update(&raw[offset as usize..(offset + len) as usize]);
                progress.add(len);
            }
            Ok(())
        })?;
        let mut files = 0;
        let mut bytes = 0;
        for (i, e) in self.index.entries.iter().enumerate() {
            if e.dir {
                continue;
            }
            let hash = hashers.remove(&i).unwrap_or_default().finalize();
            if hash.as_bytes() != &e.hash {
                return Err(Error::corrupt(format!("checksum mismatch: {}", e.path)));
            }
            files += 1;
            bytes += e.size;
        }
        Ok((files, bytes))
    }

    pub(crate) fn preview(&self, path: &str, limit: usize) -> Result<Vec<u8>> {
        let entry = self
            .index
            .entries
            .iter()
            .find(|e| e.path == path && !e.dir)
            .ok_or_else(|| Error::other("no such file in the archive"))?;
        let mut file = File::open(&self.path)?;
        let mut out = Vec::new();
        for x in &entry.extents {
            if out.len() >= limit {
                break;
            }
            let raw = self.load(&mut file, x.block)?;
            out.extend_from_slice(&raw[x.offset as usize..(x.offset + x.len) as usize]);
        }
        out.truncate(limit);
        Ok(out)
    }
}

/// An unencrypted index is attacker-controlled; every number must be checked
/// before it sizes an allocation or a slice.
fn validate(index: &Index, data_end: u64) -> Result<()> {
    let bad = || Error::corrupt("index is inconsistent");
    for b in &index.blocks {
        let end = b.offset.checked_add(b.stored_len).ok_or_else(bad)?;
        if b.raw_len > MAX_BLOCK || b.offset < HEADER_LEN as u64 || end > data_end {
            return Err(bad());
        }
    }
    for e in &index.entries {
        let mut total = 0u64;
        for x in &e.extents {
            let block = index.blocks.get(x.block as usize).ok_or_else(bad)?;
            let end = x.offset.checked_add(x.len).ok_or_else(bad)?;
            if end > block.raw_len {
                return Err(bad());
            }
            total = total.checked_add(x.len).ok_or_else(bad)?;
        }
        if total != e.size || (e.dir && total != 0) {
            return Err(bad());
        }
    }
    Ok(())
}
