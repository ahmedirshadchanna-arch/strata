//! The file-manager side: browsing folders, opening files, recycling.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use strata_core::{Error, ExtractOptions, Progress};
use tempfile::TempDir;

use crate::{blocking, Outcome};

/// Temporary folders holding files opened from archives; removed on exit.
#[derive(Clone, Default)]
pub struct Scratch(Arc<Mutex<Vec<TempDir>>>);

impl Scratch {
    pub(crate) fn unpack(
        &self,
        archive: &Path,
        entry: String,
        password: Option<String>,
        progress: &Progress,
    ) -> Result<Outcome, Error> {
        let dir = tempfile::Builder::new().prefix("strata-view-").tempdir()?;
        let relative = strata_core::safety::sanitize(&entry)
            .map_err(|why| Error::Other(format!("{entry}: {why}")))?;
        let options = ExtractOptions {
            password,
            selection: Some(vec![entry]),
            ..Default::default()
        };
        strata_core::extract(archive, dir.path(), &options, progress)?;
        let path = dir.path().join(relative);
        if !path.is_file() {
            return Err(Error::Other("that entry could not be unpacked".into()));
        }
        if let Ok(mut held) = self.0.lock() {
            held.push(dir);
        }
        Ok(Outcome {
            path: Some(path),
            ..Default::default()
        })
    }

    pub fn clear(&self) {
        if let Ok(mut held) = self.0.lock() {
            held.clear();
        }
    }
}

#[derive(Serialize)]
pub struct Item {
    name: String,
    path: PathBuf,
    is_dir: bool,
    size: u64,
    modified: Option<i64>,
}

/// Lists a folder. An empty path lists the drives.
#[tauri::command]
pub async fn list_dir(path: String) -> Result<Vec<Item>, String> {
    blocking(move || {
        if path.is_empty() {
            let roots: Vec<String> = if cfg!(windows) {
                ('A'..='Z').map(|d| format!("{d}:\\")).collect()
            } else {
                vec!["/".into()]
            };
            return Ok(roots
                .into_iter()
                .filter(|r| Path::new(r).exists())
                .map(|r| Item {
                    name: r.clone(),
                    path: r.into(),
                    is_dir: true,
                    size: 0,
                    modified: None,
                })
                .collect());
        }
        let entries = std::fs::read_dir(&path).map_err(|e| format!("{path}: {e}"))?;
        Ok(entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                // Entries we may not stat (locked system files) are left out.
                let meta = entry.metadata().ok()?;
                Some(Item {
                    name: entry.file_name().to_string_lossy().into_owned(),
                    path: entry.path(),
                    is_dir: meta.is_dir(),
                    size: if meta.is_dir() { 0 } else { meta.len() },
                    modified: meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64),
                })
            })
            .collect())
    })
    .await
}

#[derive(Serialize)]
pub struct Launch {
    args: Vec<String>,
    home: String,
}

/// Arguments from the Explorer menu or a file association, and where to start.
#[tauri::command]
pub fn launch_info() -> Launch {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_default();
    Launch {
        args: std::env::args_os()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned())
            .collect(),
        home,
    }
}

/// Opens a file with whatever the system uses for it.
#[tauri::command]
pub async fn open_file(path: PathBuf) -> Result<(), String> {
    blocking(move || tauri_plugin_opener::open_path(path, None::<&str>).map_err(|e| e.to_string()))
        .await
}

/// Deleting from the file manager always goes to the Recycle Bin.
#[tauri::command]
pub async fn recycle(paths: Vec<PathBuf>) -> Result<(), String> {
    blocking(move || trash::delete_all(paths).map_err(|e| e.to_string())).await
}

#[tauri::command]
pub fn path_exists(path: PathBuf) -> bool {
    path.exists()
}
