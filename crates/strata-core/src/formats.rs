//! One front door for every archive format.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use sevenz_rust2::{
    encoder_options::{AesEncoderOptions, Lzma2Options},
    ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration, EncoderMethod, EntryDecision,
    NtTime, Password, SourceReader,
};

use crate::analyze::{self, Route};
use crate::native;
use crate::safety::{self, Extractor, Pending};
use crate::source::{self, SourceFile};
use crate::{CreateOptions, EntryInfo, Error, ExtractOptions, Level, Progress, Report, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Strata,
    Zip,
    SevenZ,
    Rar,
    Tar,
    TarGz,
    TarXz,
    TarZst,
}

impl Format {
    /// Identifies an existing archive by content, falling back to its name.
    pub fn detect(path: &Path) -> Result<Format> {
        let mut head = Vec::new();
        File::open(path)?.take(512).read_to_end(&mut head)?;
        let is = |m: &[u8]| head.starts_with(m);
        Ok(if is(native::MAGIC) {
            Format::Strata
        } else if is(b"PK\x03\x04") || is(b"PK\x05\x06") {
            Format::Zip
        } else if is(b"7z\xbc\xaf\x27\x1c") {
            Format::SevenZ
        } else if is(b"Rar!\x1a\x07") {
            Format::Rar
        } else if is(b"\x28\xb5\x2f\xfd") {
            Format::TarZst
        } else if is(b"\x1f\x8b") {
            Format::TarGz
        } else if is(b"\xfd7zXZ\x00") {
            Format::TarXz
        } else if head.get(257..262) == Some(b"ustar") {
            Format::Tar
        } else {
            Format::from_name(path)?
        })
    }

    /// The format a new archive's file name asks for.
    pub fn from_name(path: &Path) -> Result<Format> {
        let name = path.to_string_lossy().to_ascii_lowercase();
        let ends = |s: &str| name.ends_with(s);
        Ok(if ends(".strata") {
            Format::Strata
        } else if ends(".zip") {
            Format::Zip
        } else if ends(".7z") {
            Format::SevenZ
        } else if ends(".rar") {
            Format::Rar
        } else if ends(".tar.zst") || ends(".tzst") || ends(".zst") {
            Format::TarZst
        } else if ends(".tar.gz") || ends(".tgz") {
            Format::TarGz
        } else if ends(".tar.xz") || ends(".txz") {
            Format::TarXz
        } else if ends(".tar") {
            Format::Tar
        } else {
            return Err(Error::Unsupported("unrecognised archive type".into()));
        })
    }
}

fn zip_error(e: zip::result::ZipError) -> Error {
    use zip::result::ZipError;
    match e {
        ZipError::Io(e) => Error::Io(e),
        ZipError::InvalidPassword => Error::BadPassword,
        ZipError::UnsupportedArchive(s) if s == ZipError::PASSWORD_REQUIRED => {
            Error::PasswordRequired
        }
        other => Error::corrupt(other.to_string()),
    }
}

fn sevenz_error(e: sevenz_rust2::Error) -> Error {
    match e {
        sevenz_rust2::Error::PasswordRequired => Error::PasswordRequired,
        sevenz_rust2::Error::MaybeBadPassword(_) => Error::BadPassword,
        other => Error::other(other),
    }
}

fn rar_error(e: unrar::error::UnrarError) -> Error {
    use unrar::error::Code;
    match e.code {
        Code::MissingPassword => Error::PasswordRequired,
        Code::BadPassword => Error::BadPassword,
        Code::EOpen => Error::other("cannot open the archive or one of its other volumes"),
        _ => Error::corrupt(e.to_string()),
    }
}

/// Days-from-civil, so that archive timestamps need no date library.
fn unix_time(year: i64, month: i64, day: i64, h: i64, m: i64, s: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400 + h * 3600 + m * 60 + s
}

fn civil(seconds: i64) -> (i64, i64, i64, i64, i64, i64) {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day, rest / 3600, rest / 60 % 60, rest % 60)
}

fn zip_time(t: zip::DateTime) -> i64 {
    unix_time(
        t.year().into(),
        t.month().into(),
        t.day().into(),
        t.hour().into(),
        t.minute().into(),
        t.second().into(),
    )
}

fn dos_time(t: u32) -> i64 {
    unix_time(
        1980 + i64::from(t >> 25),
        i64::from((t >> 21) & 15).max(1),
        i64::from((t >> 16) & 31).max(1),
        i64::from((t >> 11) & 31),
        i64::from((t >> 5) & 63),
        i64::from((t & 31) * 2),
    )
}

/// Copies with progress and cancellation.
fn pump(from: &mut dyn Read, to: &mut dyn Write, progress: &Progress) -> Result<u64> {
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0;
    loop {
        progress.check()?;
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(total);
        }
        to.write_all(&buf[..n])?;
        progress.add(n as u64);
        total += n as u64;
    }
}

fn write_entry(
    sink: &mut Extractor,
    name: &str,
    modified: Option<i64>,
    from: &mut dyn Read,
    progress: &Progress,
) -> Result<()> {
    progress.set_current(name);
    if let Some(mut pending) = sink.begin(name)? {
        let size = pump(from, &mut pending.temp, progress)?;
        sink.commit(pending, modified, size)?;
    }
    Ok(())
}

// ---------------------------------------------------------------- listing

pub(crate) fn list(path: &Path, password: Option<&str>) -> Result<Vec<EntryInfo>> {
    match Format::detect(path)? {
        Format::Strata => Ok(native::Archive::open(path, password)?.entries()),
        Format::Zip => {
            let mut zip = zip::ZipArchive::new(File::open(path)?).map_err(zip_error)?;
            (0..zip.len())
                .map(|i| {
                    let f = zip.by_index_raw(i).map_err(zip_error)?;
                    Ok(EntryInfo {
                        path: f
                            .name()
                            .map_err(zip_error)?
                            .trim_end_matches('/')
                            .to_string(),
                        is_dir: f.is_dir(),
                        size: f.size(),
                        packed: Some(f.compressed_size()),
                        modified: f.last_modified().map(zip_time),
                        encrypted: f.encrypted(),
                        method: f.compression().to_string(),
                    })
                })
                .collect()
        }
        Format::SevenZ => {
            let reader = ArchiveReader::open(path, Password::new(password.unwrap_or("")))
                .map_err(sevenz_error)?;
            Ok(reader
                .archive()
                .files
                .iter()
                .filter(|f| !f.is_anti_item)
                .map(|f| EntryInfo {
                    path: f.name.clone(),
                    is_dir: f.is_directory,
                    size: f.size,
                    packed: (f.compressed_size > 0).then_some(f.compressed_size),
                    modified: f
                        .has_last_modified_date
                        .then(|| std::time::SystemTime::from(f.last_modified_date))
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64),
                    encrypted: password.is_some(),
                    method: "7z".into(),
                })
                .collect())
        }
        Format::Rar => {
            let archive = match password {
                Some(p) => unrar::Archive::with_password(path, p),
                None => unrar::Archive::new(path),
            };
            archive
                .open_for_listing()
                .map_err(rar_error)?
                .map(|header| {
                    let h = header.map_err(rar_error)?;
                    Ok(EntryInfo {
                        path: h.filename.to_string_lossy().replace('\\', "/"),
                        is_dir: h.is_directory(),
                        size: h.unpacked_size,
                        packed: None,
                        modified: Some(dos_time(h.file_time)),
                        encrypted: h.is_encrypted(),
                        method: "RAR".into(),
                    })
                })
                .collect()
        }
        format => {
            let mut out = Vec::new();
            each_tar(path, format, password, |entry, name| {
                let header = entry.header();
                out.push(EntryInfo {
                    path: name.to_string(),
                    is_dir: header.entry_type().is_dir(),
                    size: entry.size(),
                    packed: None,
                    modified: header.mtime().ok().map(|t| t as i64),
                    encrypted: false,
                    method: "tar".into(),
                });
                Ok(true)
            })?;
            Ok(out)
        }
    }
}

type TarEntry<'a> = tar::Entry<'a, Box<dyn Read>>;

/// Visits each tar entry until the callback returns false.
fn each_tar(
    path: &Path,
    format: Format,
    password: Option<&str>,
    mut visit: impl FnMut(&mut TarEntry<'_>, &str) -> Result<bool>,
) -> Result<()> {
    if password.is_some() {
        return Err(Error::Unsupported(
            "tar archives cannot be encrypted".into(),
        ));
    }
    let file = File::open(path)?;
    let reader: Box<dyn Read> = match format {
        Format::Tar => Box::new(file),
        Format::TarGz => Box::new(flate2::read::MultiGzDecoder::new(file)),
        Format::TarXz => Box::new(liblzma::read::XzDecoder::new_multi_decoder(file)),
        Format::TarZst => Box::new(zstd::Decoder::new(file)?),
        _ => return Err(Error::other("not a tar archive")),
    };
    let mut archive = tar::Archive::new(reader);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let name = String::from_utf8_lossy(&entry.path_bytes())
            .trim_end_matches('/')
            .to_string();
        if !visit(&mut entry, &name)? {
            break;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- extraction

pub(crate) fn extract(
    path: &Path,
    destination: &Path,
    options: &ExtractOptions,
    progress: &Progress,
) -> Result<Report> {
    let format = Format::detect(path)?;
    let password = options.password.as_deref();
    let mut sink = Extractor::new(
        destination,
        options.conflict,
        safety::read_mark_of_the_web(path),
        options.selection.as_deref(),
    )?;
    if !matches!(format, Format::Strata) {
        let total = match format {
            Format::Zip | Format::SevenZ | Format::Rar => list(path, password)?
                .iter()
                .filter(|e| sink.wants(&e.path))
                .map(|e| e.size)
                .sum(),
            _ => 0,
        };
        progress.total.store(total, Ordering::Relaxed);
    }

    match format {
        Format::Strata => native::Archive::open(path, password)?.extract(&mut sink, progress)?,
        Format::Zip => {
            let mut zip = zip::ZipArchive::new(File::open(path)?).map_err(zip_error)?;
            for i in 0..zip.len() {
                progress.check()?;
                let (name, is_dir, is_link, encrypted, modified) = {
                    let f = zip.by_index_raw(i).map_err(zip_error)?;
                    (
                        f.name().map_err(zip_error)?.into_owned(),
                        f.is_dir(),
                        f.is_symlink(),
                        f.encrypted(),
                        f.last_modified().map(zip_time),
                    )
                };
                if !sink.wants(&name) {
                    continue;
                }
                if is_dir {
                    sink.directory(&name)?;
                } else if is_link {
                    sink.skip(&name, "symbolic link");
                } else {
                    let mut entry = match (encrypted, password) {
                        (false, _) => zip.by_index(i),
                        (true, Some(p)) => zip.by_index_decrypt(i, p.as_bytes()),
                        (true, None) => return Err(Error::PasswordRequired),
                    }
                    .map_err(zip_error)?;
                    write_entry(&mut sink, &name, modified, &mut entry, progress)?;
                }
            }
        }
        Format::SevenZ => {
            let mut reader = ArchiveReader::open(path, Password::new(password.unwrap_or("")))
                .map_err(sevenz_error)?;
            let mut failure = None;
            reader
                .for_each_entries_with_decision(|entry, data| {
                    let name = entry.name.clone();
                    if entry.is_anti_item || !sink.wants(&name) {
                        return Ok(EntryDecision::Continue);
                    }
                    let done = if entry.is_directory {
                        sink.directory(&name)
                    } else {
                        let modified = entry
                            .has_last_modified_date
                            .then(|| std::time::SystemTime::from(entry.last_modified_date))
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64);
                        write_entry(&mut sink, &name, modified, data, progress)
                    };
                    Ok(match done {
                        Ok(()) => EntryDecision::Continue,
                        Err(e) => {
                            failure = Some(e);
                            EntryDecision::Stop
                        }
                    })
                })
                .map_err(sevenz_error)?;
            if let Some(e) = failure {
                return Err(e);
            }
        }
        Format::Rar => {
            let archive = match password {
                Some(p) => unrar::Archive::with_password(path, p),
                None => unrar::Archive::new(path),
            };
            let mut cursor = archive.open_for_processing().map_err(rar_error)?;
            while let Some(header) = cursor.read_header().map_err(rar_error)? {
                progress.check()?;
                let entry = header.entry();
                let name = entry.filename.to_string_lossy().replace('\\', "/");
                let (is_dir, size, modified) = (
                    entry.is_directory(),
                    entry.unpacked_size,
                    Some(dos_time(entry.file_time)),
                );
                if !sink.wants(&name) || is_dir {
                    if is_dir && sink.wants(&name) {
                        sink.directory(&name)?;
                    }
                    cursor = header.skip().map_err(rar_error)?;
                    continue;
                }
                progress.set_current(&name);
                let Some(pending) = sink.begin(&name)? else {
                    cursor = header.skip().map_err(rar_error)?;
                    continue;
                };
                // UnRAR only ever sees our temporary name, never the archive's. It
                // needs the file closed, so the handle is released around the call.
                let Pending { temp, target } = pending;
                let temp = temp.into_temp_path();
                cursor = header.extract_to(&temp).map_err(rar_error)?;
                let meta = std::fs::symlink_metadata(&temp)?;
                if meta.is_file() {
                    let file = File::options().write(true).open(&temp)?;
                    let pending = Pending {
                        temp: tempfile::NamedTempFile::from_parts(file, temp),
                        target,
                    };
                    progress.add(size);
                    sink.commit(pending, modified, size)?;
                } else {
                    sink.skip(&name, "symbolic link");
                }
            }
        }
        format => each_tar(path, format, password, |entry, name| {
            progress.check()?;
            if !sink.wants(name) {
                return Ok(true);
            }
            let kind = entry.header().entry_type();
            if kind.is_dir() {
                sink.directory(name)?;
            } else if kind.is_file() {
                let modified = entry.header().mtime().ok().map(|t| t as i64);
                write_entry(&mut sink, name, modified, entry, progress)?;
            } else {
                sink.skip(name, "links and special files are not extracted");
            }
            Ok(true)
        })?,
    }
    Ok(sink.report)
}

// ---------------------------------------------------------------- testing

pub(crate) fn test(path: &Path, password: Option<&str>, progress: &Progress) -> Result<Report> {
    let format = Format::detect(path)?;
    let mut report = Report::default();
    let mut drain = |data: &mut dyn Read| -> Result<()> {
        report.bytes_out += pump(data, &mut io::sink(), progress)?;
        report.files += 1;
        Ok(())
    };
    match format {
        Format::Strata => {
            let (files, bytes) = native::Archive::open(path, password)?.test(progress)?;
            report.files = files;
            report.bytes_out = bytes;
        }
        Format::Zip => {
            let mut zip = zip::ZipArchive::new(File::open(path)?).map_err(zip_error)?;
            for i in 0..zip.len() {
                let encrypted = zip.by_index_raw(i).map_err(zip_error)?.encrypted();
                let mut entry = match (encrypted, password) {
                    (false, _) => zip.by_index(i),
                    (true, Some(p)) => zip.by_index_decrypt(i, p.as_bytes()),
                    (true, None) => return Err(Error::PasswordRequired),
                }
                .map_err(zip_error)?;
                if !entry.is_dir() {
                    drain(&mut entry)?;
                }
            }
        }
        Format::SevenZ => {
            let mut reader = ArchiveReader::open(path, Password::new(password.unwrap_or("")))
                .map_err(sevenz_error)?;
            let mut failure = None;
            reader
                .for_each_entries_with_decision(|entry, data| {
                    if entry.is_directory {
                        return Ok(EntryDecision::Continue);
                    }
                    Ok(match drain(data) {
                        Ok(()) => EntryDecision::Continue,
                        Err(e) => {
                            failure = Some(e);
                            EntryDecision::Stop
                        }
                    })
                })
                .map_err(sevenz_error)?;
            if let Some(e) = failure {
                return Err(e);
            }
        }
        Format::Rar => {
            let archive = match password {
                Some(p) => unrar::Archive::with_password(path, p),
                None => unrar::Archive::new(path),
            };
            let mut cursor = archive.open_for_processing().map_err(rar_error)?;
            while let Some(header) = cursor.read_header().map_err(rar_error)? {
                progress.check()?;
                if header.entry().is_directory() {
                    cursor = header.skip().map_err(rar_error)?;
                } else {
                    report.files += 1;
                    report.bytes_out += header.entry().unpacked_size;
                    cursor = header.test().map_err(rar_error)?;
                }
            }
        }
        format => each_tar(path, format, password, |entry, _| {
            if entry.header().entry_type().is_file() {
                drain(entry)?;
            }
            Ok(true)
        })?,
    }
    Ok(report)
}

// ---------------------------------------------------------------- preview

pub(crate) fn preview(
    path: &Path,
    name: &str,
    password: Option<&str>,
    limit: usize,
) -> Result<Vec<u8>> {
    let missing = || Error::other("no such file in the archive");
    let take = |data: &mut dyn Read| -> Result<Vec<u8>> {
        let mut out = Vec::new();
        data.take(limit as u64).read_to_end(&mut out)?;
        Ok(out)
    };
    match Format::detect(path)? {
        Format::Strata => native::Archive::open(path, password)?.preview(name, limit),
        Format::Zip => {
            let mut zip = zip::ZipArchive::new(File::open(path)?).map_err(zip_error)?;
            let index = zip.index_for_name(name).ok_or_else(missing)?;
            let encrypted = zip.by_index_raw(index).map_err(zip_error)?.encrypted();
            let mut entry = match (encrypted, password) {
                (false, _) => zip.by_index(index),
                (true, Some(p)) => zip.by_index_decrypt(index, p.as_bytes()),
                (true, None) => return Err(Error::PasswordRequired),
            }
            .map_err(zip_error)?;
            take(&mut entry)
        }
        Format::SevenZ => {
            let mut reader = ArchiveReader::open(path, Password::new(password.unwrap_or("")))
                .map_err(sevenz_error)?;
            let mut found = None;
            reader
                .for_each_entries_with_decision(|entry, data| {
                    Ok(if entry.name == name {
                        found = Some(take(data));
                        EntryDecision::Stop
                    } else {
                        EntryDecision::Continue
                    })
                })
                .map_err(sevenz_error)?;
            found.ok_or_else(missing)?
        }
        Format::Rar => {
            let archive = match password {
                Some(p) => unrar::Archive::with_password(path, p),
                None => unrar::Archive::new(path),
            };
            let mut cursor = archive.open_for_processing().map_err(rar_error)?;
            while let Some(header) = cursor.read_header().map_err(rar_error)? {
                if header.entry().filename.to_string_lossy().replace('\\', "/") == name {
                    if header.entry().unpacked_size > 64 << 20 {
                        return Err(Error::Unsupported("too large to preview from RAR".into()));
                    }
                    let (mut data, _) = header.read().map_err(rar_error)?;
                    data.truncate(limit);
                    return Ok(data);
                }
                cursor = header.skip().map_err(rar_error)?;
            }
            Err(missing())
        }
        format => {
            let mut found = None;
            each_tar(path, format, password, |entry, n| {
                if n == name {
                    found = Some(take(entry)?);
                    return Ok(false);
                }
                Ok(true)
            })?;
            found.ok_or_else(missing)
        }
    }
}

// ---------------------------------------------------------------- creation

pub(crate) fn create(
    output: &Path,
    inputs: &[PathBuf],
    options: &CreateOptions,
    progress: &Progress,
) -> Result<Report> {
    let format = Format::from_name(output)?;
    if format == Format::Strata {
        return native::create(output, inputs, options, progress);
    }
    if options.recovery_percent > 0 {
        return Err(Error::Unsupported(
            "recovery records are only available in .strata archives".into(),
        ));
    }
    match format {
        Format::Zip | Format::SevenZ => {}
        Format::TarZst if options.password.is_none() => {}
        Format::TarZst => {
            return Err(Error::Unsupported("tar.zst cannot be encrypted".into()));
        }
        Format::Rar => {
            return Err(Error::Unsupported(
                "RAR compression is proprietary; create .strata, .7z, .zip or .tar.zst".into(),
            ));
        }
        _ => {
            return Err(Error::Unsupported(
                "create .strata, .7z, .zip or .tar.zst".into(),
            ));
        }
    }

    let mut report = Report::default();
    let files = source::collect(inputs, output, &mut report.skipped)?;
    progress
        .total
        .store(files.iter().map(|f| f.size).sum(), Ordering::Relaxed);

    let parent = match output.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    // Written beside the target and renamed, so a failure leaves nothing behind.
    let mut temp = tempfile::Builder::new()
        .prefix(".strata-")
        .suffix(".part")
        .tempfile_in(parent)?;
    let file = temp.as_file_mut();
    match format {
        Format::Zip => create_zip(file, &files, options, progress, &mut report)?,
        Format::SevenZ => create_7z(file, &files, options, progress, &mut report)?,
        _ => create_tar_zst(file, &files, options, progress, &mut report)?,
    }
    report.bytes_out = file.seek(SeekFrom::End(0))?;
    file.sync_all()?;
    temp.persist(output).map_err(|e| Error::Io(e.error))?;
    Ok(report)
}

fn counted(report: &mut Report, file: &SourceFile) {
    report.files += 1;
    report.bytes_in += file.size;
}

fn create_zip(
    out: &mut File,
    files: &[SourceFile],
    options: &CreateOptions,
    progress: &Progress,
    report: &mut Report,
) -> Result<()> {
    use zip::write::SimpleFileOptions;
    use zip::{AesMode, CompressionMethod};

    let mut zip = zip::ZipWriter::new(out);
    let level = match options.level {
        Level::Fast => 1,
        Level::Normal => 6,
        Level::Max => 9,
    };
    for file in files {
        progress.check()?;
        progress.set_current(&file.name);
        let mut entry = SimpleFileOptions::default();
        if let Some(seconds) = file.modified {
            let (y, mo, d, h, mi, s) = civil(seconds);
            if let Ok(t) = zip::DateTime::from_date_and_time(
                y as u16, mo as u8, d as u8, h as u8, mi as u8, s as u8,
            ) {
                entry = entry.last_modified_time(t);
            }
        }
        if file.is_dir {
            zip.add_directory(file.name.as_str(), entry)
                .map_err(zip_error)?;
            continue;
        }
        if analyze::route(&file.name, &source::head(&file.path)?) == Route::Store {
            report.stored += 1;
            entry = entry.compression_method(CompressionMethod::Stored);
        } else {
            entry = entry
                .compression_method(CompressionMethod::Deflated)
                .compression_level(Some(level));
        }
        entry = entry.large_file(file.size >= u32::MAX as u64 - (1 << 20));
        match &options.password {
            Some(p) => zip
                .start_file(
                    file.name.as_str(),
                    entry.with_aes_encryption(AesMode::Aes256, p),
                )
                .map_err(zip_error)?,
            None => zip
                .start_file(file.name.as_str(), entry)
                .map_err(zip_error)?,
        }
        pump(&mut File::open(&file.path)?, &mut zip, progress)?;
        counted(report, file);
    }
    zip.finish().map_err(zip_error)?;
    Ok(())
}

/// Opens its file only when first read, so a large solid block does not hold
/// thousands of handles open.
struct LazyFile<'a> {
    path: PathBuf,
    file: Option<File>,
    progress: &'a Progress,
}

impl Read for LazyFile<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.progress
            .check()
            .map_err(|e| io::Error::other(e.to_string()))?;
        if self.file.is_none() {
            self.file = Some(File::open(&self.path)?);
        }
        let n = self.file.as_mut().map_or(Ok(0), |f| f.read(buf))?;
        if n == 0 {
            // Reopened only if the reader is polled again after EOF.
            self.file = None;
            self.path = PathBuf::from(if cfg!(windows) { "NUL" } else { "/dev/null" });
        }
        self.progress.add(n as u64);
        Ok(n)
    }
}

fn create_7z(
    out: &mut File,
    files: &[SourceFile],
    options: &CreateOptions,
    progress: &Progress,
    report: &mut Report,
) -> Result<()> {
    const SOLID: u64 = 64 << 20;
    let threads = options
        .threads
        .unwrap_or_else(|| native::default_threads(options.level)) as u32;
    let level = match options.level {
        Level::Fast => 1,
        Level::Normal => 5,
        Level::Max => 9,
    };

    let mut writer = ArchiveWriter::new(out).map_err(sevenz_error)?;
    let aes: Option<EncoderConfiguration> = options
        .password
        .as_deref()
        .map(|p| AesEncoderOptions::new(Password::new(p)).into());
    let methods = |codec: EncoderConfiguration| -> Vec<EncoderConfiguration> {
        aes.iter().cloned().chain([codec]).collect()
    };

    let entry_for = |file: &SourceFile| {
        let mut e = if file.is_dir {
            ArchiveEntry::new_directory(&file.name)
        } else {
            ArchiveEntry::new_file(&file.name)
        };
        if let Some(t) = file.modified.and_then(|s| {
            let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(s.max(0) as u64);
            NtTime::try_from(at).ok()
        }) {
            e.has_last_modified_date = true;
            e.last_modified_date = t;
        }
        e
    };

    let mut stored = Vec::new();
    let mut packed = Vec::new();
    for file in files {
        progress.check()?;
        if file.is_dir {
            writer
                .push_archive_entry::<&[u8]>(entry_for(file), None)
                .map_err(sevenz_error)?;
        } else if analyze::route(&file.name, &source::head(&file.path)?) == Route::Store {
            report.stored += 1;
            stored.push(file);
        } else {
            report.lzma += 1;
            packed.push(file);
        }
    }

    let groups = [
        (stored, EncoderConfiguration::new(EncoderMethod::COPY)),
        (
            packed,
            Lzma2Options::from_level_mt(level, threads, 16 << 20).into(),
        ),
    ];
    for (mut group, codec) in groups {
        if group.is_empty() {
            continue;
        }
        writer.set_content_methods(methods(codec));
        group.sort_by_cached_key(|f| {
            let ext = f.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            (ext, f.name.clone())
        });
        let mut rest = group.as_slice();
        while !rest.is_empty() {
            let mut bytes = 0;
            let count = rest
                .iter()
                .take_while(|f| {
                    let fits = bytes < SOLID;
                    bytes += f.size;
                    fits
                })
                .count();
            let (now, later) = rest.split_at(count);
            rest = later;
            if let Some(first) = now.first() {
                progress.set_current(&first.name);
            }
            let entries = now.iter().map(|f| entry_for(f)).collect();
            let readers = now
                .iter()
                .map(|f| {
                    SourceReader::new(LazyFile {
                        path: f.path.clone(),
                        file: None,
                        progress,
                    })
                })
                .collect();
            writer
                .push_archive_entries(entries, readers)
                .map_err(sevenz_error)?;
            progress.check()?;
            for f in now {
                counted(report, f);
            }
        }
    }
    // Names are encrypted along with the data when a password is set.
    writer.set_content_methods(methods(EncoderMethod::LZMA2.into()));
    writer.finish()?;
    Ok(())
}

/// Yields exactly the size promised in the tar header, or fails.
struct Exact<'a> {
    file: File,
    left: u64,
    progress: &'a Progress,
}

impl Read for Exact<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.progress
            .check()
            .map_err(|e| io::Error::other(e.to_string()))?;
        let want = (buf.len() as u64).min(self.left) as usize;
        if want == 0 {
            return Ok(0);
        }
        let n = self.file.read(&mut buf[..want])?;
        if n == 0 {
            return Err(io::Error::other("file shrank while being archived"));
        }
        self.left -= n as u64;
        self.progress.add(n as u64);
        Ok(n)
    }
}

fn create_tar_zst(
    out: &mut File,
    files: &[SourceFile],
    options: &CreateOptions,
    progress: &Progress,
    report: &mut Report,
) -> Result<()> {
    let level = match options.level {
        Level::Fast => 3,
        Level::Normal => 12,
        Level::Max => 19,
    };
    let threads = options
        .threads
        .unwrap_or_else(|| native::default_threads(options.level));
    let mut encoder = zstd::Encoder::new(out, level)?;
    encoder.include_checksum(true)?;
    encoder.multithread(threads as u32)?;
    let mut tar = tar::Builder::new(encoder);
    for file in files {
        progress.check()?;
        progress.set_current(&file.name);
        let mut header = tar::Header::new_gnu();
        header.set_mtime(file.modified.unwrap_or(0).max(0) as u64);
        if file.is_dir {
            header.set_entry_type(tar::EntryType::Directory);
            header.set_mode(0o755);
            header.set_size(0);
            tar.append_data(&mut header, &file.name, io::empty())?;
        } else {
            header.set_entry_type(tar::EntryType::Regular);
            header.set_mode(if file.readonly { 0o444 } else { 0o644 });
            header.set_size(file.size);
            let data = Exact {
                file: File::open(&file.path)?,
                left: file.size,
                progress,
            };
            tar.append_data(&mut header, &file.name, data)?;
            counted(report, file);
        }
    }
    tar.into_inner()?.finish()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_round_trips() {
        for t in [0, 86_399, 951_782_400, 1_735_689_599, 4_102_444_800] {
            let (y, mo, d, h, mi, s) = civil(t);
            assert_eq!(unix_time(y, mo, d, h, mi, s), t);
        }
    }
}
