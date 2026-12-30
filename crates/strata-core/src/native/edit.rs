//! Add and delete without extracting. Untouched blocks are copied byte for byte;
//! a block that loses some of its files is rebuilt so deleted data is really gone.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use super::write::Builder;
use super::*;
use crate::source::{self, SourceFile};
use crate::{CreateOptions, Level, Progress, Report};

fn rewrite(
    path: &Path,
    old: Archive,
    drop: impl Fn(&str) -> bool,
    files: Vec<SourceFile>,
    options: &CreateOptions,
    progress: &Progress,
    mut report: Report,
) -> Result<Report> {
    let key = old.header.key(options.password.as_deref())?;
    let mut builder = Builder::new(path, old.header, key)?;
    builder.index.recovery_percent = old.index.recovery_percent;

    let mut kept: Vec<Entry> = old
        .index
        .entries
        .iter()
        .filter(|e| !drop(&e.path))
        .cloned()
        .collect();
    let mut users: HashMap<u32, Vec<(usize, usize)>> = HashMap::new();
    for (i, e) in kept.iter().enumerate() {
        for (j, x) in e.extents.iter().enumerate() {
            users.entry(x.block).or_default().push((i, j));
        }
    }

    let mut source = File::open(path)?;
    for (number, block) in old.index.blocks.iter().enumerate() {
        progress.check()?;
        let number = number as u32;
        let Some(users) = users.get(&number) else {
            continue;
        };
        let live: u64 = users.iter().map(|&(i, j)| kept[i].extents[j].len).sum();
        let new_number = if live == block.raw_len {
            let data = old.stored(&mut source, block)?;
            builder.push_stored(block.clone(), &data)?
        } else {
            let raw = old.load(&mut source, number)?;
            let mut compacted = Vec::with_capacity(live as usize);
            for &(i, j) in users {
                let x = &mut kept[i].extents[j];
                let start = compacted.len() as u64;
                compacted.extend_from_slice(&raw[x.offset as usize..(x.offset + x.len) as usize]);
                x.offset = start;
            }
            builder.push_raw(&compacted, block.codec, Level::Normal)?
        };
        for &(i, j) in users {
            kept[i].extents[j].block = new_number;
        }
    }
    // The old file must be closed before it can be replaced on Windows.
    std::mem::drop(source);
    builder.index.entries = kept;
    builder.add_files(files, options, progress, &mut report)?;
    report.bytes_out = builder.finish(path, progress)?;
    Ok(report)
}

/// Adds files, replacing entries of the same name.
pub fn add(
    path: &Path,
    inputs: &[PathBuf],
    options: &CreateOptions,
    progress: &Progress,
) -> Result<Report> {
    let old = Archive::open(path, options.password.as_deref())?;
    let mut report = Report::default();
    let files = source::collect(inputs, path, &mut report.skipped)?;
    let replaced: std::collections::HashSet<String> =
        files.iter().map(|f| f.name.to_lowercase()).collect();
    rewrite(
        path,
        old,
        |name| replaced.contains(&name.to_lowercase()),
        files,
        options,
        progress,
        report,
    )
}

/// Deletes entries; naming a directory deletes everything under it.
pub fn remove(
    path: &Path,
    names: &[String],
    password: Option<&str>,
    progress: &Progress,
) -> Result<Report> {
    let old = Archive::open(path, password)?;
    let names: Vec<String> = names
        .iter()
        .map(|n| n.replace('\\', "/").trim_matches('/').to_string())
        .collect();
    let matches = |entry: &str| {
        names.iter().any(|n| {
            entry == n
                || entry
                    .strip_prefix(n.as_str())
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    };
    let removed = old
        .index
        .entries
        .iter()
        .filter(|e| matches(&e.path))
        .count();
    if removed == 0 {
        return Err(Error::other("nothing in the archive matches"));
    }
    let options = CreateOptions {
        password: password.map(str::to_string),
        ..Default::default()
    };
    let report = Report {
        files: removed as u64,
        ..Default::default()
    };
    rewrite(path, old, matches, Vec::new(), &options, progress, report)
}
