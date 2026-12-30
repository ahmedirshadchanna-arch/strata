#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};
use strata_core::{
    Conflict, CreateOptions, EntryInfo, Error, ExtractOptions, Format, Level, Progress, Report,
};
use tauri::{AppHandle, Emitter, State};

mod files;

/// The one long-running job, if any.
#[derive(Default)]
struct Jobs(Mutex<Option<Arc<Progress>>>);

/// Errors cross to the UI as strings; the two password cases get fixed codes.
fn message(e: Error) -> String {
    match e {
        Error::PasswordRequired => "PASSWORD_REQUIRED".into(),
        Error::BadPassword => "BAD_PASSWORD".into(),
        other => other.to_string(),
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
struct Listing {
    format: String,
    editable: bool,
    entries: Vec<EntryInfo>,
}

#[tauri::command]
async fn open_archive(path: PathBuf, password: Option<String>) -> Result<Listing, String> {
    blocking(move || {
        let format = Format::detect(&path).map_err(message)?;
        let entries = strata_core::list(&path, password.as_deref()).map_err(message)?;
        Ok(Listing {
            format: format!("{format:?}"),
            editable: format == Format::Strata,
            entries,
        })
    })
    .await
}

#[derive(Serialize)]
struct Preview {
    kind: &'static str,
    data: String,
    truncated: bool,
}

#[tauri::command]
async fn preview_entry(
    path: PathBuf,
    entry: String,
    size: u64,
    password: Option<String>,
) -> Result<Preview, String> {
    const IMAGE_LIMIT: u64 = 8 << 20;
    const TEXT_LIMIT: usize = 64 * 1024;
    blocking(move || {
        let ext = entry.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        // SVG is deliberately shown as text: it can carry script.
        let mime = match ext.as_str() {
            "png" => Some("image/png"),
            "jpg" | "jpeg" => Some("image/jpeg"),
            "gif" => Some("image/gif"),
            "webp" => Some("image/webp"),
            "bmp" => Some("image/bmp"),
            _ => None,
        };
        let is_image = mime.is_some() && size <= IMAGE_LIMIT;
        let limit = if is_image {
            IMAGE_LIMIT as usize
        } else {
            TEXT_LIMIT
        };
        let bytes =
            strata_core::preview(&path, &entry, password.as_deref(), limit).map_err(message)?;
        let truncated = (bytes.len() as u64) < size;
        if let (Some(mime), true) = (mime, is_image) {
            let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
            return Ok(Preview {
                kind: "image",
                data: format!("data:{mime};base64,{encoded}"),
                truncated,
            });
        }
        if bytes.contains(&0) {
            return Ok(Preview {
                kind: "binary",
                data: String::new(),
                truncated,
            });
        }
        Ok(Preview {
            kind: "text",
            data: String::from_utf8_lossy(&bytes).into_owned(),
            truncated,
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Job {
    Create {
        output: PathBuf,
        inputs: Vec<PathBuf>,
        password: Option<String>,
        level: String,
        recovery: u8,
    },
    Extract {
        archive: PathBuf,
        destination: PathBuf,
        password: Option<String>,
        selection: Option<Vec<String>>,
        conflict: String,
    },
    Test {
        archive: PathBuf,
        password: Option<String>,
    },
    Add {
        archive: PathBuf,
        inputs: Vec<PathBuf>,
        password: Option<String>,
    },
    Remove {
        archive: PathBuf,
        names: Vec<String>,
        password: Option<String>,
    },
    Repair {
        archive: PathBuf,
        output: PathBuf,
    },
    /// Extract one entry to a private temporary folder so it can be opened.
    Unpack {
        archive: PathBuf,
        entry: String,
        password: Option<String>,
    },
}

#[derive(Default, Serialize)]
struct Outcome {
    message: String,
    skipped: usize,
    /// The unpacked file, for `Unpack`.
    path: Option<PathBuf>,
}

fn execute(job: Job, progress: &Progress, scratch: &files::Scratch) -> Result<Outcome, Error> {
    let summary = |verb: &str, r: &Report| {
        let noun = if r.files == 1 { "item" } else { "items" };
        let mut s = format!("{verb} {} {noun}.", r.files);
        if !r.skipped.is_empty() {
            s.push_str(&format!(
                " Skipped {}: {}",
                r.skipped.len(),
                r.skipped
                    .iter()
                    .take(5)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }
        Outcome {
            message: s,
            skipped: r.skipped.len(),
            path: None,
        }
    };
    Ok(match job {
        Job::Create {
            output,
            inputs,
            password,
            level,
            recovery,
        } => {
            let options = CreateOptions {
                password,
                level: match level.as_str() {
                    "fast" => Level::Fast,
                    "max" => Level::Max,
                    _ => Level::Normal,
                },
                recovery_percent: recovery,
                threads: None,
            };
            let r = strata_core::create(&output, &inputs, &options, progress)?;
            summary("Archived", &r)
        }
        Job::Extract {
            archive,
            destination,
            password,
            selection,
            conflict,
        } => {
            let options = ExtractOptions {
                password,
                selection,
                conflict: match conflict.as_str() {
                    "skip" => Conflict::Skip,
                    "overwrite" => Conflict::Overwrite,
                    _ => Conflict::Rename,
                },
            };
            let r = strata_core::extract(&archive, &destination, &options, progress)?;
            summary("Extracted", &r)
        }
        Job::Test { archive, password } => {
            let r = strata_core::test(&archive, password.as_deref(), progress)?;
            summary("Verified", &r)
        }
        Job::Add {
            archive,
            inputs,
            password,
        } => {
            let options = CreateOptions {
                password,
                ..Default::default()
            };
            let r = strata_core::native::add(&archive, &inputs, &options, progress)?;
            summary("Added", &r)
        }
        Job::Remove {
            archive,
            names,
            password,
        } => {
            let r = strata_core::native::remove(&archive, &names, password.as_deref(), progress)?;
            summary("Removed", &r)
        }
        Job::Repair { archive, output } => {
            let r = strata_core::recovery::repair(&archive, &output, progress)?;
            Outcome {
                message: if r.written {
                    format!(
                        "Repaired {} damaged shards into {}",
                        r.damaged,
                        output.display()
                    )
                } else {
                    "No damage found.".into()
                },
                ..Default::default()
            }
        }
        Job::Unpack {
            archive,
            entry,
            password,
        } => scratch.unpack(&archive, entry, password, progress)?,
    })
}

#[derive(Clone, Serialize)]
struct Tick {
    done: u64,
    total: u64,
    speed: u64,
    current: String,
    cores: Vec<f32>,
}

#[tauri::command]
async fn run_job(
    app: AppHandle,
    jobs: State<'_, Jobs>,
    scratch: State<'_, files::Scratch>,
    job: Job,
) -> Result<Outcome, String> {
    let progress = Arc::new(Progress::default());
    {
        let mut slot = jobs.0.lock().map_err(|e| e.to_string())?;
        if slot.is_some() {
            return Err("Another operation is still running.".into());
        }
        *slot = Some(progress.clone());
    }

    let watched = progress.clone();
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let meter = std::thread::spawn(move || {
        // Without system information the meters stay empty; progress still flows.
        let mut system = sysinfo::System::new().ok();
        let start = Instant::now();
        if let Some(s) = system.as_mut() {
            s.refresh_cpu_usage();
        }
        while stopped.recv_timeout(Duration::from_millis(250)).is_err() {
            if let Some(s) = system.as_mut() {
                s.refresh_cpu_usage();
            }
            let done = watched.done.load(Ordering::Relaxed);
            let tick = Tick {
                done,
                total: watched.total.load(Ordering::Relaxed),
                speed: (done as f64 / start.elapsed().as_secs_f64()) as u64,
                current: watched.current(),
                cores: system
                    .iter()
                    .flat_map(|s| s.cpus())
                    .map(|c| c.usage())
                    .collect(),
            };
            let _ = app.emit("progress", tick);
        }
    });

    let scratch = scratch.inner().clone();
    let result = blocking(move || execute(job, &progress, &scratch).map_err(message)).await;
    let _ = stop.send(());
    let _ = meter.join();
    *jobs.0.lock().map_err(|e| e.to_string())? = None;
    result
}

#[tauri::command]
fn cancel_job(jobs: State<'_, Jobs>) {
    if let Ok(slot) = jobs.0.lock() {
        if let Some(progress) = slot.as_ref() {
            progress.cancel();
        }
    }
}

fn main() {
    let scratch = files::Scratch::default();
    let cleanup = scratch.clone();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Jobs::default())
        .manage(scratch)
        .invoke_handler(tauri::generate_handler![
            open_archive,
            preview_entry,
            run_job,
            cancel_job,
            files::launch_info,
            files::list_dir,
            files::open_file,
            files::recycle,
            files::path_exists
        ])
        .build(tauri::generate_context!())
        .expect("failed to start Strata")
        .run(move |_, event| {
            if let tauri::RunEvent::Exit = event {
                cleanup.clear();
            }
        });
}
