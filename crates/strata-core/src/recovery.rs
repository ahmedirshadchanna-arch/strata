//! Reed-Solomon recovery records for `.strata`.
//!
//! The protected region (header, blocks, index) is cut into shards. Shards are
//! dealt round-robin into stripes, so one long run of damage is spread thinly
//! over many stripes instead of overwhelming one.
//!
//! ```text
//! [table len][table][parity shards][table][table len]
//! ```
//!
//! This repairs overwritten bytes (bad sectors, bit rot, a corrupted download).
//! It cannot repair a file that was truncated or had bytes inserted.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use reed_solomon_erasure::galois_8::ReedSolomon;

use crate::native::{Trailer, TRAILER_LEN};
use crate::{Error, Progress, Result};

const MAGIC: &[u8; 4] = b"RSV1";
const DATA_PER_STRIPE: u64 = 128;
const HASH: usize = 16;

#[derive(Clone, Copy)]
struct Layout {
    shard: u64,
    percent: u8,
    protected: u64,
}

impl Layout {
    fn choose(protected: u64, percent: u8) -> Layout {
        let shard = (protected / 4000).next_multiple_of(64).clamp(4096, 1 << 20);
        Layout {
            shard,
            percent,
            protected,
        }
    }
    fn data_shards(&self) -> u64 {
        self.protected.div_ceil(self.shard)
    }
    fn stripes(&self) -> u64 {
        self.data_shards().div_ceil(DATA_PER_STRIPE)
    }
    fn data_in(&self, stripe: u64) -> usize {
        let (n, s) = (self.data_shards(), self.stripes());
        (n / s + u64::from(stripe < n % s)) as usize
    }
    fn parity_in(&self, stripe: u64) -> usize {
        (self.data_in(stripe) * self.percent as usize)
            .div_ceil(100)
            .max(1)
    }
    fn parity_shards(&self) -> u64 {
        (0..self.stripes()).map(|s| self.parity_in(s) as u64).sum()
    }

    /// Reads one stripe's data shards, zero-padding the final short one.
    fn read_stripe(&self, file: &mut File, stripe: u64) -> Result<Vec<Vec<u8>>> {
        (0..self.data_in(stripe) as u64)
            .map(|j| {
                let at = (stripe + j * self.stripes()) * self.shard;
                let mut buf = vec![0u8; self.shard as usize];
                let n = self.shard.min(self.protected - at) as usize;
                file.seek(SeekFrom::Start(at))?;
                file.read_exact(&mut buf[..n])?;
                Ok(buf)
            })
            .collect()
    }
}

fn short_hash(data: &[u8]) -> [u8; HASH] {
    blake3::hash(data).as_bytes()[..HASH].try_into().unwrap()
}

fn encode_table(layout: &Layout, data: &[[u8; HASH]], parity: &[[u8; HASH]]) -> Vec<u8> {
    let mut t = Vec::new();
    t.extend_from_slice(MAGIC);
    t.extend_from_slice(&(layout.shard as u32).to_le_bytes());
    t.push(layout.percent);
    t.extend_from_slice(&layout.protected.to_le_bytes());
    for h in data.iter().chain(parity) {
        t.extend_from_slice(h);
    }
    let sum = blake3::hash(&t);
    t.extend_from_slice(sum.as_bytes());
    t
}

const FIXED: usize = 4 + 4 + 1 + 8;

type Table = (Layout, Vec<[u8; HASH]>, Vec<[u8; HASH]>);

fn decode_table(t: &[u8]) -> Option<Table> {
    let body_len = t.len().checked_sub(32)?;
    let (body, sum) = t.split_at(body_len);
    if body.len() < FIXED || &body[..4] != MAGIC || blake3::hash(body).as_bytes()[..] != *sum {
        return None;
    }
    let layout = Layout {
        shard: u32::from_le_bytes(body[4..8].try_into().ok()?) as u64,
        percent: body[8],
        protected: u64::from_le_bytes(body[9..17].try_into().ok()?),
    };
    if layout.shard == 0 || layout.shard > 1 << 20 || layout.percent > 30 || layout.protected == 0 {
        return None;
    }
    let hashes = body[FIXED..].as_chunks::<HASH>().0.to_vec();
    let data = layout.data_shards();
    if data > hashes.len() as u64 || hashes.len() as u64 != data + layout.parity_shards() {
        return None;
    }
    let (d, p) = hashes.split_at(data as usize);
    Some((layout, d.to_vec(), p.to_vec()))
}

/// Appends a recovery section at `protected` and returns its length.
pub(crate) fn append(
    file: &mut File,
    protected: u64,
    percent: u8,
    progress: &Progress,
) -> Result<u64> {
    let layout = Layout::choose(protected, percent);
    let table_len =
        (FIXED + HASH * (layout.data_shards() + layout.parity_shards()) as usize + 32) as u64;
    let parity_start = protected + 8 + table_len;

    let mut data_hashes = vec![[0u8; HASH]; layout.data_shards() as usize];
    let mut parity_hashes = Vec::new();
    let mut at = parity_start;
    for stripe in 0..layout.stripes() {
        progress.check()?;
        let data = layout.read_stripe(file, stripe)?;
        for (j, shard) in data.iter().enumerate() {
            data_hashes[(stripe + j as u64 * layout.stripes()) as usize] = short_hash(shard);
        }
        let m = layout.parity_in(stripe);
        let mut parity = vec![vec![0u8; layout.shard as usize]; m];
        ReedSolomon::new(data.len(), m)
            .map_err(Error::other)?
            .encode_sep(&data, &mut parity)
            .map_err(Error::other)?;
        file.seek(SeekFrom::Start(at))?;
        for shard in &parity {
            parity_hashes.push(short_hash(shard));
            file.write_all(shard)?;
            at += layout.shard;
        }
    }

    let table = encode_table(&layout, &data_hashes, &parity_hashes);
    debug_assert_eq!(table.len() as u64, table_len);
    file.seek(SeekFrom::Start(protected))?;
    file.write_all(&table_len.to_le_bytes())?;
    file.write_all(&table)?;
    file.seek(SeekFrom::Start(at))?;
    file.write_all(&table)?;
    file.write_all(&table_len.to_le_bytes())?;
    Ok(at + table_len + 8 - protected)
}

/// Loads whichever copy of the shard table is intact.
fn load_table(file: &mut File, offset: u64, len: u64) -> Result<(Table, u64)> {
    let lost = || Error::corrupt("both copies of the recovery table are damaged");
    for front in [true, false] {
        let mut n = [0u8; 8];
        let length_at = if front {
            offset
        } else {
            offset + len.checked_sub(8).ok_or_else(lost)?
        };
        file.seek(SeekFrom::Start(length_at))?;
        file.read_exact(&mut n)?;
        let n = u64::from_le_bytes(n);
        if n > len.saturating_sub(8) || n > 256 << 20 {
            continue;
        }
        let at = if front {
            offset + 8
        } else {
            offset + len - 8 - n
        };
        let mut table = vec![0u8; n as usize];
        file.seek(SeekFrom::Start(at))?;
        if file.read_exact(&mut table).is_err() {
            continue;
        }
        if let Some(t) = decode_table(&table) {
            return Ok((t, offset + 8 + n));
        }
    }
    Err(lost())
}

#[derive(Debug, Default, serde::Serialize)]
pub struct RepairReport {
    pub shards: u64,
    pub damaged: u64,
    /// False when nothing was wrong and no output was written.
    pub written: bool,
}

/// Writes a repaired copy of `archive` to `output`, leaving the original alone.
pub fn repair(archive: &Path, output: &Path, progress: &Progress) -> Result<RepairReport> {
    if output.exists() {
        return Err(Error::other(format!("{} already exists", output.display())));
    }
    let mut original = File::open(archive)?;
    let trailer = Trailer::read(&mut original)?;
    if trailer.recovery_len == 0 {
        return Err(Error::Unsupported(
            "this archive has no recovery records".into(),
        ));
    }
    let ((layout, data_hashes, parity_hashes), parity_start) =
        load_table(&mut original, trailer.recovery_offset, trailer.recovery_len)?;
    if layout.protected != trailer.recovery_offset {
        return Err(Error::corrupt("recovery table does not match this archive"));
    }

    let parent = match output.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let temp = tempfile::Builder::new()
        .suffix(".part")
        .tempfile_in(parent)?;
    fs::copy(archive, temp.path())?;
    let mut copy = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(temp.path())?;

    let mut report = RepairReport {
        shards: layout.data_shards(),
        ..Default::default()
    };
    progress
        .total
        .store(layout.protected, std::sync::atomic::Ordering::Relaxed);
    let mut parity_index = 0usize;
    for stripe in 0..layout.stripes() {
        progress.check()?;
        let data = layout.read_stripe(&mut copy, stripe)?;
        let k = data.len();
        let m = layout.parity_in(stripe);
        let mut shards: Vec<Option<Vec<u8>>> = Vec::with_capacity(k + m);
        let mut bad = Vec::new();
        for (j, shard) in data.into_iter().enumerate() {
            let number = stripe + j as u64 * layout.stripes();
            progress.add(layout.shard.min(layout.protected - number * layout.shard));
            if short_hash(&shard) == data_hashes[number as usize] {
                shards.push(Some(shard));
            } else {
                shards.push(None);
                bad.push((j, number));
            }
        }
        for p in 0..m {
            let mut shard = vec![0u8; layout.shard as usize];
            copy.seek(SeekFrom::Start(
                parity_start + (parity_index + p) as u64 * layout.shard,
            ))?;
            let intact = copy.read_exact(&mut shard).is_ok()
                && short_hash(&shard) == parity_hashes[parity_index + p];
            shards.push(intact.then_some(shard));
        }
        parity_index += m;
        if bad.is_empty() {
            continue;
        }
        report.damaged += bad.len() as u64;
        ReedSolomon::new(k, m)
            .map_err(Error::other)?
            .reconstruct_data(&mut shards)
            .map_err(|_| Error::corrupt("too much damage for the amount of recovery data"))?;
        for (j, number) in bad {
            let shard = shards[j]
                .as_ref()
                .ok_or_else(|| Error::corrupt("repair failed"))?;
            if short_hash(shard) != data_hashes[number as usize] {
                return Err(Error::corrupt("repair failed verification"));
            }
            let at = number * layout.shard;
            let n = layout.shard.min(layout.protected - at) as usize;
            copy.seek(SeekFrom::Start(at))?;
            copy.write_all(&shard[..n])?;
        }
    }

    let end = copy.metadata()?.len();
    let mut tail = vec![0u8; 2 * TRAILER_LEN];
    copy.seek(SeekFrom::Start(end - tail.len() as u64))?;
    copy.read_exact(&mut tail)?;
    let good = trailer.encode();
    let trailer_damaged = tail[..TRAILER_LEN] != good || tail[TRAILER_LEN..] != good;
    if report.damaged == 0 && !trailer_damaged {
        return Ok(report);
    }
    copy.seek(SeekFrom::Start(end - tail.len() as u64))?;
    copy.write_all(&good)?;
    copy.write_all(&good)?;
    copy.sync_all()?;
    drop(copy);
    temp.persist_noclobber(output)
        .map_err(|e| Error::Io(e.error))?;
    report.written = true;
    Ok(report)
}
