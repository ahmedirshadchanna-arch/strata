//! The `.strata` container.
//!
//! ```text
//! [header 64] [block]* [index] [recovery]? [trailer 80] [trailer 80]
//! ```
//!
//! Each block is compressed on its own (so blocks can be processed in parallel
//! and read at random) and, if a password is set, sealed with AES-256-GCM. The
//! index, which holds every name and size, is compressed and sealed the same way.

mod edit;
mod read;
mod write;

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

use serde::{Deserialize, Serialize};

use crate::crypto::{KdfParams, Key};
use crate::{Error, Result};

pub use edit::{add, remove};
pub use read::Archive;
pub use write::create;
pub(crate) use write::default_threads;

pub const MAGIC: &[u8; 8] = b"STRATA\x1a\x01";
const TRAILER_MAGIC: &[u8; 8] = b"STRAEND1";
pub const HEADER_LEN: usize = 64;
pub const TRAILER_LEN: usize = 80;
const MAX_INDEX: u64 = 512 << 20;
const MAX_BLOCK: u64 = 256 << 20;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub enum Codec {
    Store,
    Zstd,
    Lzma,
    LzmaX86,
}

impl Codec {
    pub fn name(self) -> &'static str {
        match self {
            Codec::Store => "Store",
            Codec::Zstd => "Zstandard",
            Codec::Lzma => "LZMA2",
            Codec::LzmaX86 => "LZMA2+x86",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Block {
    offset: u64,
    stored_len: u64,
    raw_len: u64,
    codec: Codec,
    /// Binds the ciphertext to this block, so blocks cannot be swapped around.
    id: u64,
    /// BLAKE3 of the uncompressed bytes.
    hash: [u8; 32],
}

#[derive(Clone, Copy, Serialize, Deserialize)]
struct Extent {
    block: u32,
    offset: u64,
    len: u64,
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    path: String,
    dir: bool,
    size: u64,
    modified: Option<i64>,
    readonly: bool,
    extents: Vec<Extent>,
    hash: [u8; 32],
}

#[derive(Default, Serialize, Deserialize)]
struct Index {
    recovery_percent: u8,
    blocks: Vec<Block>,
    entries: Vec<Entry>,
}

#[derive(Clone, Copy)]
struct Header {
    encrypted: bool,
    salt: [u8; 16],
    kdf: KdfParams,
}

impl Header {
    fn encode(&self) -> [u8; HEADER_LEN] {
        let mut h = [0u8; HEADER_LEN];
        h[0..8].copy_from_slice(MAGIC);
        h[8] = self.encrypted as u8;
        h[9..25].copy_from_slice(&self.salt);
        h[25..29].copy_from_slice(&self.kdf.memory_kib.to_le_bytes());
        h[29..33].copy_from_slice(&self.kdf.iterations.to_le_bytes());
        h[33..37].copy_from_slice(&self.kdf.lanes.to_le_bytes());
        h
    }

    fn decode(h: &[u8; HEADER_LEN]) -> Result<Header> {
        if &h[0..8] != MAGIC {
            return Err(Error::corrupt(
                "not a Strata archive, or its header is damaged",
            ));
        }
        let u = |at: usize| u32::from_le_bytes(h[at..at + 4].try_into().unwrap());
        let mut salt = [0u8; 16];
        salt.copy_from_slice(&h[9..25]);
        Ok(Header {
            encrypted: h[8] & 1 != 0,
            salt,
            kdf: KdfParams {
                memory_kib: u(25),
                iterations: u(29),
                lanes: u(33),
            },
        })
    }

    fn key(&self, password: Option<&str>) -> Result<Option<Key>> {
        if !self.encrypted {
            return Ok(None);
        }
        let password = password.ok_or(Error::PasswordRequired)?;
        Ok(Some(Key::derive(password, &self.salt, self.kdf)?))
    }
}

fn block_aad(header: &[u8; HEADER_LEN], id: u64) -> Vec<u8> {
    [header.as_slice(), b"blk", &id.to_le_bytes()].concat()
}

fn index_aad(header: &[u8; HEADER_LEN]) -> Vec<u8> {
    [header.as_slice(), b"idx"].concat()
}

#[derive(Clone, Copy)]
pub(crate) struct Trailer {
    pub index_offset: u64,
    pub index_len: u64,
    pub index_raw_len: u64,
    pub recovery_offset: u64,
    pub recovery_len: u64,
}

impl Trailer {
    pub fn encode(&self) -> [u8; TRAILER_LEN] {
        let mut t = [0u8; TRAILER_LEN];
        t[0..8].copy_from_slice(TRAILER_MAGIC);
        for (i, v) in [
            self.index_offset,
            self.index_len,
            self.index_raw_len,
            self.recovery_offset,
            self.recovery_len,
        ]
        .iter()
        .enumerate()
        {
            t[8 + i * 8..16 + i * 8].copy_from_slice(&v.to_le_bytes());
        }
        let sum = blake3::hash(&t[..48]);
        t[48..80].copy_from_slice(sum.as_bytes());
        t
    }

    fn decode(t: &[u8; TRAILER_LEN]) -> Option<Trailer> {
        if &t[0..8] != TRAILER_MAGIC || blake3::hash(&t[..48]).as_bytes()[..] != t[48..80] {
            return None;
        }
        let u = |at: usize| u64::from_le_bytes(t[at..at + 8].try_into().unwrap());
        Some(Trailer {
            index_offset: u(8),
            index_len: u(16),
            index_raw_len: u(24),
            recovery_offset: u(32),
            recovery_len: u(40),
        })
    }

    /// Reads whichever of the two trailing copies is intact.
    pub fn read(file: &mut File) -> Result<Trailer> {
        let len = file.metadata()?.len();
        for copy in 1..=2u64 {
            let Some(at) = len.checked_sub(copy * TRAILER_LEN as u64) else {
                break;
            };
            let mut buf = [0u8; TRAILER_LEN];
            file.seek(SeekFrom::Start(at))?;
            file.read_exact(&mut buf)?;
            if let Some(t) = Trailer::decode(&buf) {
                let end = t.index_offset.checked_add(t.index_len);
                let recovery_end = t.recovery_offset.checked_add(t.recovery_len);
                if end.is_some_and(|e| e <= len) && recovery_end.is_some_and(|e| e <= len) {
                    return Ok(t);
                }
            }
        }
        Err(Error::corrupt(
            "the end of the archive is missing or unreadable",
        ))
    }
}
