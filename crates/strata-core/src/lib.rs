//! Strata: the archive engine shared by the CLI and the desktop app.

pub mod analyze;
pub mod crypto;
pub mod error;
pub mod formats;
pub mod native;
mod pipeline;
pub mod recovery;
pub mod safety;
pub mod source;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

pub use error::{Error, Result};
pub use formats::Format;
pub use safety::Conflict;

/// Shared progress and cancellation state. Cheap to poll from a UI thread.
#[derive(Default)]
pub struct Progress {
    pub total: AtomicU64,
    pub done: AtomicU64,
    cancelled: AtomicBool,
    current: Mutex<String>,
}

impl Progress {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
    pub fn add(&self, n: u64) {
        self.done.fetch_add(n, Ordering::Relaxed);
    }
    pub fn set_current(&self, name: &str) {
        if let Ok(mut c) = self.current.lock() {
            c.clear();
            c.push_str(name);
        }
    }
    pub fn current(&self) -> String {
        self.current.lock().map(|c| c.clone()).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    Fast,
    #[default]
    Normal,
    Max,
}

#[derive(Clone, Default)]
pub struct CreateOptions {
    pub password: Option<String>,
    pub level: Level,
    /// Reed-Solomon parity, 0..=30 percent. Only the `.strata` format supports it.
    pub recovery_percent: u8,
    /// Worker threads; `None` picks from the core count and level.
    pub threads: Option<usize>,
}

#[derive(Clone, Default)]
pub struct ExtractOptions {
    pub password: Option<String>,
    pub conflict: Conflict,
    /// Entry paths to extract. A directory selects everything beneath it. `None` extracts all.
    pub selection: Option<Vec<String>>,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct EntryInfo {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Compressed size, where the format records one. Solid blocks make this a share.
    pub packed: Option<u64>,
    /// Seconds since the Unix epoch.
    pub modified: Option<i64>,
    pub encrypted: bool,
    pub method: String,
}

#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct Report {
    pub files: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
    /// Files routed to each method by the analyzer.
    pub stored: u64,
    pub zstd: u64,
    pub lzma: u64,
    /// Human-readable reasons for anything left out. Never silently dropped.
    pub skipped: Vec<String>,
}

pub fn create(
    output: &Path,
    inputs: &[PathBuf],
    options: &CreateOptions,
    progress: &Progress,
) -> Result<Report> {
    formats::create(output, inputs, options, progress)
}

pub fn list(archive: &Path, password: Option<&str>) -> Result<Vec<EntryInfo>> {
    formats::list(archive, password)
}

pub fn extract(
    archive: &Path,
    destination: &Path,
    options: &ExtractOptions,
    progress: &Progress,
) -> Result<Report> {
    formats::extract(archive, destination, options, progress)
}

/// Decompresses every entry and checks it, writing nothing that survives the call.
pub fn test(archive: &Path, password: Option<&str>, progress: &Progress) -> Result<Report> {
    formats::test(archive, password, progress)
}

/// First `limit` bytes of one entry, for previews.
pub fn preview(
    archive: &Path,
    entry: &str,
    password: Option<&str>,
    limit: usize,
) -> Result<Vec<u8>> {
    formats::preview(archive, entry, password, limit)
}
