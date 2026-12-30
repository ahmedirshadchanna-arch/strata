//! Turns the user's input paths into a flat list of things to archive.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use walkdir::WalkDir;

use crate::{analyze, Error, Result};

#[derive(Clone, Debug)]
pub struct SourceFile {
    pub path: PathBuf,
    /// Forward-slash path inside the archive.
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<i64>,
    pub readonly: bool,
}

/// Walks the inputs. Links are reported in `skipped`, never followed.
pub fn collect(
    inputs: &[PathBuf],
    exclude: &Path,
    skipped: &mut Vec<String>,
) -> Result<Vec<SourceFile>> {
    let exclude = fs::canonicalize(exclude).ok();
    let mut names = HashSet::new();
    let mut out = Vec::new();
    for input in inputs {
        let absolute = fs::canonicalize(input)
            .map_err(|e| Error::other(format!("cannot read {}: {e}", input.display())))?;
        // A drive or filesystem root has no name; its contents go at the top level.
        let base = absolute.parent().map(Path::to_path_buf);
        for entry in WalkDir::new(&absolute)
            .follow_links(false)
            .sort_by_file_name()
        {
            let entry = match entry {
                Ok(e) => e,
                Err(e) => {
                    skipped.push(e.to_string());
                    continue;
                }
            };
            let path = entry.path();
            if entry.path_is_symlink() {
                skipped.push(format!("{}: symbolic link or junction", path.display()));
                continue;
            }
            if exclude.as_deref() == Some(path) {
                continue;
            }
            let relative = path
                .strip_prefix(base.as_deref().unwrap_or(&absolute))
                .unwrap_or(path);
            let name = relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            if name.is_empty() {
                continue;
            }
            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(e) => {
                    skipped.push(e.to_string());
                    continue;
                }
            };
            if !meta.is_dir() && !meta.is_file() {
                skipped.push(format!("{}: not a regular file", path.display()));
                continue;
            }
            if !names.insert(name.to_lowercase()) {
                if !meta.is_dir() {
                    return Err(Error::other(format!(
                        "two inputs would both be stored as \"{name}\""
                    )));
                }
                continue;
            }
            out.push(SourceFile {
                path: path.to_path_buf(),
                name,
                is_dir: meta.is_dir(),
                size: if meta.is_dir() { 0 } else { meta.len() },
                modified: meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64),
                readonly: meta.permissions().readonly(),
            });
        }
    }
    Ok(out)
}

pub fn head(path: &Path) -> Result<Vec<u8>> {
    let mut buf = Vec::with_capacity(analyze::SAMPLE);
    File::open(path)?
        .take(analyze::SAMPLE as u64)
        .read_to_end(&mut buf)?;
    Ok(buf)
}
