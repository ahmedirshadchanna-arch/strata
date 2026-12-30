//! Everything that stands between an untrusted archive and the file system.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::{Error, Report, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Conflict {
    /// Keep both: the new file gets a " (2)" suffix. Never loses data.
    #[default]
    Rename,
    Skip,
    Overwrite,
}

const RESERVED: [&str; 4] = ["con", "prn", "aux", "nul"];

/// Turns an archive entry name into a safe relative path, or explains why not.
///
/// The same rules apply on every OS so that an archive cannot be harmless on the
/// machine that tested it and hostile on the one that extracts it.
pub fn sanitize(name: &str) -> std::result::Result<PathBuf, &'static str> {
    if name.starts_with('/') || name.starts_with('\\') {
        return Err("absolute path");
    }
    let mut out = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return Err("path escapes the destination"),
            _ => {}
        }
        if part.contains(':') {
            return Err("drive letter or alternate data stream");
        }
        if part
            .chars()
            .any(|c| c.is_control() || "<>\"|?*".contains(c))
        {
            return Err("illegal character in name");
        }
        if part.ends_with('.') || part.ends_with(' ') {
            return Err("name ends with a dot or space");
        }
        let stem = part
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_lowercase();
        let numbered = stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.as_bytes()[3].is_ascii_digit();
        if numbered || RESERVED.contains(&stem.as_str()) {
            return Err("reserved device name");
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        return Err("empty name");
    }
    Ok(out)
}

fn is_link(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Ok(m) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                // Any reparse point: symlinks, junctions, mount points.
                m.file_attributes() & 0x400 != 0
            }
            #[cfg(not(windows))]
            {
                m.file_type().is_symlink()
            }
        }
        Err(_) => false,
    }
}

/// Reads the Mark-of-the-Web from a downloaded archive so it can follow its contents.
pub fn read_mark_of_the_web(archive: &Path) -> Option<Vec<u8>> {
    if !cfg!(windows) {
        return None;
    }
    let mut ads = archive.as_os_str().to_owned();
    ads.push(":Zone.Identifier");
    fs::read(PathBuf::from(ads)).ok()
}

/// A file being written beside its final location; dropped means discarded.
pub struct Pending {
    pub temp: NamedTempFile,
    pub(crate) target: PathBuf,
}

pub struct Extractor {
    root: PathBuf,
    conflict: Conflict,
    motw: Option<Vec<u8>>,
    selection: Option<HashSet<String>>,
    pub report: Report,
}

fn normalize(name: &str) -> String {
    name.replace('\\', "/").trim_matches('/').to_string()
}

impl Extractor {
    pub fn new(
        root: &Path,
        conflict: Conflict,
        motw: Option<Vec<u8>>,
        selection: Option<&[String]>,
    ) -> Result<Self> {
        fs::create_dir_all(root)?;
        Ok(Extractor {
            root: root.to_path_buf(),
            conflict,
            motw,
            selection: selection.map(|s| s.iter().map(|n| normalize(n)).collect()),
            report: Report::default(),
        })
    }

    pub fn wants(&self, name: &str) -> bool {
        let Some(selection) = &self.selection else {
            return true;
        };
        let name = normalize(name);
        let mut prefix = name.as_str();
        loop {
            if selection.contains(prefix) {
                return true;
            }
            match prefix.rfind('/') {
                Some(i) => prefix = &prefix[..i],
                None => return false,
            }
        }
    }

    pub fn skip(&mut self, name: &str, why: &str) {
        self.report.skipped.push(format!("{name}: {why}"));
    }

    /// Resolves a name under the root, refusing to pass through any link.
    fn resolve(&mut self, name: &str) -> Option<PathBuf> {
        let relative = match sanitize(name) {
            Ok(p) => p,
            Err(why) => {
                self.skip(name, why);
                return None;
            }
        };
        let mut path = self.root.clone();
        for part in relative.components() {
            path.push(part);
            if is_link(&path) {
                self.skip(name, "destination passes through a link");
                return None;
            }
        }
        Some(path)
    }

    pub fn directory(&mut self, name: &str) -> Result<()> {
        if let Some(path) = self.resolve(name) {
            fs::create_dir_all(path)?;
        }
        Ok(())
    }

    pub fn begin(&mut self, name: &str) -> Result<Option<Pending>> {
        let Some(target) = self.resolve(name) else {
            return Ok(None);
        };
        if self.conflict == Conflict::Skip && target.exists() {
            self.skip(name, "already exists");
            return Ok(None);
        }
        let parent = target.parent().unwrap_or(&self.root);
        fs::create_dir_all(parent)?;
        let temp = tempfile::Builder::new()
            .prefix(".strata-")
            .suffix(".part")
            .tempfile_in(parent)?;
        Ok(Some(Pending { temp, target }))
    }

    pub fn commit(&mut self, pending: Pending, modified: Option<i64>, size: u64) -> Result<()> {
        let Pending { mut temp, target } = pending;
        temp.flush()?;
        let path = match self.conflict {
            Conflict::Overwrite => {
                if let Ok(meta) = fs::metadata(&target) {
                    let mut permissions = meta.permissions();
                    if permissions.readonly() {
                        #[allow(clippy::permissions_set_readonly_false)]
                        permissions.set_readonly(false);
                        fs::set_permissions(&target, permissions)?;
                    }
                }
                temp.persist(&target).map_err(|e| Error::Io(e.error))?;
                target
            }
            Conflict::Skip => {
                temp.persist_noclobber(&target)
                    .map_err(|e| Error::Io(e.error))?;
                target
            }
            Conflict::Rename => persist_renaming(temp, &target)?,
        };
        if let Some(mark) = &self.motw {
            let mut ads = path.as_os_str().to_owned();
            ads.push(":Zone.Identifier");
            // Fails only on file systems without alternate streams (FAT, exFAT).
            if fs::write(PathBuf::from(ads), mark).is_err() {
                self.report.skipped.push(format!(
                    "{}: could not carry over the downloaded-from-internet mark",
                    path.display()
                ));
            }
        }
        if let Some(seconds) = modified {
            set_modified(&path, seconds);
        }
        self.report.files += 1;
        self.report.bytes_out += size;
        Ok(())
    }
}

/// Best effort: a wrong timestamp is not worth failing an extraction over.
fn set_modified(path: &Path, seconds: i64) {
    let since = std::time::Duration::from_secs(seconds.max(0) as u64);
    let _ = fs::OpenOptions::new()
        .write(true)
        .open(path)
        .and_then(|f| f.set_modified(std::time::UNIX_EPOCH + since));
}

fn persist_renaming(mut temp: NamedTempFile, target: &Path) -> Result<PathBuf> {
    let stem = target
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = target
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let mut candidate = target.to_path_buf();
    for n in 2..10_000 {
        match temp.persist_noclobber(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
                temp = e.file;
                candidate = target.with_file_name(format!("{stem} ({n}){ext}"));
            }
            Err(e) => return Err(Error::Io(e.error)),
        }
    }
    Err(Error::other("too many files with the same name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_hostile_names() {
        for bad in [
            "../evil",
            "a/../../evil",
            "a\\..\\..\\evil",
            "/etc/passwd",
            "\\\\server\\share",
            "C:\\Windows\\x",
            "file.txt:stream",
            "CON",
            "dir/nul.txt",
            "COM1",
            "trailing.",
            "trailing ",
            "",
            "./.",
        ] {
            assert!(sanitize(bad).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn accepts_ordinary_names() {
        for good in [
            "a.txt",
            "a/b/c",
            "./a",
            "dir/",
            "café/ünï.txt",
            ".gitignore",
            "console.log",
        ] {
            assert!(sanitize(good).is_ok(), "rejected {good:?}");
        }
    }

    #[test]
    fn selection_includes_children() {
        let dir = tempfile::tempdir().unwrap();
        let sel = vec!["a/b".to_string()];
        let ex = Extractor::new(dir.path(), Conflict::Rename, None, Some(&sel)).unwrap();
        assert!(ex.wants("a/b") && ex.wants("a/b/c"));
        assert!(!ex.wants("a/bc") && !ex.wants("a"));
    }
}
