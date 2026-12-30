use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use clap::{Parser, Subcommand, ValueEnum};
use strata_core::{Conflict, CreateOptions, Error, ExtractOptions, Level, Progress, Report};

#[derive(Parser)]
#[command(
    name = "strata",
    version,
    about = "Fast, encrypted, self-repairing archives"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum LevelArg {
    Fast,
    Normal,
    Max,
}

#[derive(Clone, Copy, ValueEnum)]
enum ConflictArg {
    Rename,
    Skip,
    Overwrite,
}

/// Where the password comes from. It is never taken as a plain argument, which
/// would leave it in shell history and visible to other processes.
#[derive(clap::Args)]
struct Secret {
    /// Ask for a password
    #[arg(short = 'p', long)]
    password: bool,
}

#[derive(Subcommand)]
enum Command {
    /// Create an archive (.strata, .7z, .zip or .tar.zst)
    #[command(visible_alias = "a")]
    Add {
        archive: PathBuf,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
        #[arg(short, long, value_enum, default_value = "normal")]
        level: LevelArg,
        /// Reed-Solomon recovery data, percent (.strata only)
        #[arg(short, long, default_value_t = 0)]
        recovery: u8,
        #[arg(short, long)]
        threads: Option<usize>,
        /// Add to an existing .strata archive instead of replacing it
        #[arg(short, long)]
        update: bool,
        #[command(flatten)]
        secret: Secret,
    },
    /// Extract an archive
    #[command(visible_alias = "x")]
    Extract {
        archive: PathBuf,
        /// Defaults to a folder named after the archive
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// What to do when a file already exists
        #[arg(long, value_enum, default_value = "rename")]
        conflict: ConflictArg,
        /// Only these entries (and anything under them)
        only: Vec<String>,
        #[command(flatten)]
        secret: Secret,
    },
    /// Show what an archive contains
    #[command(visible_alias = "l")]
    List {
        archive: PathBuf,
        #[command(flatten)]
        secret: Secret,
    },
    /// Verify every file without writing anything
    #[command(visible_alias = "t")]
    Test {
        archive: PathBuf,
        #[command(flatten)]
        secret: Secret,
    },
    /// Delete entries from a .strata archive
    #[command(visible_alias = "d")]
    Delete {
        archive: PathBuf,
        #[arg(required = true)]
        names: Vec<String>,
        #[command(flatten)]
        secret: Secret,
    },
    /// Write a repaired copy of a damaged .strata archive
    Repair {
        archive: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
}

fn read_password(confirm: bool) -> Result<String> {
    if let Ok(p) = std::env::var("STRATA_PASSWORD") {
        if !p.is_empty() {
            return Ok(p);
        }
    }
    let password = rpassword::prompt_password("Password: ")?;
    if password.is_empty() {
        bail!("empty password");
    }
    if confirm && rpassword::prompt_password("Repeat password: ")? != password {
        bail!("passwords do not match");
    }
    Ok(password)
}

/// Runs an operation, asking for a password if it turns out to need one.
fn with_password<T>(
    secret: &Secret,
    mut run: impl FnMut(Option<&str>) -> strata_core::Result<T>,
) -> Result<T> {
    let password = if secret.password {
        Some(read_password(false)?)
    } else {
        None
    };
    match run(password.as_deref()) {
        Err(Error::PasswordRequired) if password.is_none() => {
            Ok(run(Some(&read_password(false)?))?)
        }
        other => Ok(other?),
    }
}

/// Draws a progress line on stderr while `work` runs.
fn watched<T: Send>(progress: &Progress, work: impl FnOnce() -> T + Send) -> T {
    let finished = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let meter = scope.spawn(|| {
            let start = Instant::now();
            let mut drawn = false;
            while !finished.load(Ordering::Relaxed) {
                std::thread::park_timeout(Duration::from_millis(200));
                let done = progress.done.load(Ordering::Relaxed);
                let total = progress.total.load(Ordering::Relaxed);
                if done == 0 || !std::io::stderr().is_terminal() || finished.load(Ordering::Relaxed)
                {
                    continue;
                }
                let speed = done as f64 / start.elapsed().as_secs_f64().max(0.001);
                let percent = (done * 100)
                    .checked_div(total)
                    .map(|p| format!("{:3}% ", p.min(100)))
                    .unwrap_or_default();
                eprint!("\r{percent}{} at {}/s    ", size(done), size(speed as u64));
                drawn = true;
            }
            if drawn {
                eprint!("\r{:50}\r", "");
            }
        });
        let out = work();
        finished.store(true, Ordering::Relaxed);
        meter.thread().unpark();
        out
    })
}

fn size(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < units.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else {
        format!("{value:.1} {}", units[unit])
    }
}

fn warn_skipped(report: &Report) {
    for s in &report.skipped {
        eprintln!("skipped: {s}");
    }
}

fn default_destination(archive: &Path) -> PathBuf {
    let name = archive
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    let suffixes = [
        ".tar.zst", ".tar.gz", ".tar.xz", ".strata", ".zip", ".7z", ".rar", ".tar", ".tgz",
        ".tzst", ".txz", ".zst",
    ];
    let stem = suffixes
        .iter()
        .find(|s| lower.ends_with(*s))
        .map(|s| &name[..name.len() - s.len()])
        .filter(|s| strata_core::safety::sanitize(s).is_ok())
        .unwrap_or("extracted");
    archive.with_file_name(stem)
}

fn run() -> Result<()> {
    let progress = Progress::default();
    match Cli::parse().command {
        Command::Add {
            archive,
            inputs,
            level,
            recovery,
            threads,
            update,
            secret,
        } => {
            let options = CreateOptions {
                password: if secret.password {
                    Some(read_password(!update)?)
                } else {
                    None
                },
                level: match level {
                    LevelArg::Fast => Level::Fast,
                    LevelArg::Normal => Level::Normal,
                    LevelArg::Max => Level::Max,
                },
                recovery_percent: recovery,
                threads,
            };
            let start = Instant::now();
            let report = watched(&progress, || {
                if update {
                    strata_core::native::add(&archive, &inputs, &options, &progress)
                } else {
                    strata_core::create(&archive, &inputs, &options, &progress)
                }
            })?;
            warn_skipped(&report);
            println!(
                "{} files, {} -> {} in {:.1}s",
                report.files,
                size(report.bytes_in),
                size(report.bytes_out),
                start.elapsed().as_secs_f64()
            );
            if report.stored + report.zstd + report.lzma > 0 {
                println!(
                    "routing: {} stored, {} zstd, {} lzma",
                    report.stored, report.zstd, report.lzma
                );
            }
        }
        Command::Extract {
            archive,
            output,
            conflict,
            only,
            secret,
        } => {
            let destination = output.unwrap_or_else(|| default_destination(&archive));
            let report = with_password(&secret, |password| {
                let options = ExtractOptions {
                    password: password.map(str::to_string),
                    conflict: match conflict {
                        ConflictArg::Rename => Conflict::Rename,
                        ConflictArg::Skip => Conflict::Skip,
                        ConflictArg::Overwrite => Conflict::Overwrite,
                    },
                    selection: (!only.is_empty()).then(|| only.clone()),
                };
                watched(&progress, || {
                    strata_core::extract(&archive, &destination, &options, &progress)
                })
            })?;
            warn_skipped(&report);
            println!(
                "{} files, {} -> {}",
                report.files,
                size(report.bytes_out),
                destination.display()
            );
        }
        Command::List { archive, secret } => {
            let entries = with_password(&secret, |p| strata_core::list(&archive, p))?;
            let mut out = std::io::stdout().lock();
            let mut total = 0;
            for e in &entries {
                total += e.size;
                let shown = if e.is_dir {
                    "<dir>".to_string()
                } else {
                    size(e.size)
                };
                // Control characters in names could rewrite the terminal.
                let name: String = e
                    .path
                    .chars()
                    .map(|c| if c.is_control() { '?' } else { c })
                    .collect();
                // A closed pipe (`| head`) is not an error.
                if writeln!(out, "{shown:>10}  {:<10} {name}", e.method).is_err() {
                    return Ok(());
                }
            }
            let _ = writeln!(out, "{} entries, {}", entries.len(), size(total));
        }
        Command::Test { archive, secret } => {
            let report = with_password(&secret, |p| {
                watched(&progress, || strata_core::test(&archive, p, &progress))
            })?;
            println!("OK: {} files, {}", report.files, size(report.bytes_out));
        }
        Command::Delete {
            archive,
            names,
            secret,
        } => {
            let report = with_password(&secret, |p| {
                strata_core::native::remove(&archive, &names, p, &progress)
            })?;
            println!(
                "removed {} entries; archive is now {}",
                report.files,
                size(report.bytes_out)
            );
        }
        Command::Repair { archive, output } => {
            let output = output.unwrap_or_else(|| archive.with_extension("repaired.strata"));
            let report = watched(&progress, || {
                strata_core::recovery::repair(&archive, &output, &progress)
            })?;
            if report.written {
                println!(
                    "repaired {} damaged of {} shards -> {}",
                    report.damaged,
                    report.shards,
                    output.display()
                );
            } else {
                println!("no damage found in {} shards", report.shards);
            }
        }
    }
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
