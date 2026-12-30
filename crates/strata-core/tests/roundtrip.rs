use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use strata_core::*;

fn noise(len: usize, seed: &str) -> Vec<u8> {
    let mut out = vec![0; len];
    blake3::Hasher::new()
        .update(seed.as_bytes())
        .finalize_xof()
        .fill(&mut out);
    out
}

/// A tree with every routing class, an empty file, an empty dir, unicode names
/// and one file larger than a solid block.
fn sample(root: &Path) -> PathBuf {
    let src = root.join("src");
    fs::create_dir_all(src.join("logs")).unwrap();
    fs::create_dir_all(src.join("empty dir")).unwrap();
    fs::write(src.join("readme.txt"), "hello strata\n".repeat(500)).unwrap();
    fs::write(src.join("empty"), "").unwrap();
    fs::write(src.join("café ünï.json"), r#"{"a":1}"#.repeat(100)).unwrap();
    let big: String = (0..400_000)
        .map(|i| format!("{i},row,{}\n", i * 7 % 1000))
        .collect();
    fs::write(src.join("logs/big.csv"), big).unwrap();
    let mut jpg = vec![0xff, 0xd8, 0xff, 0xe0];
    jpg.extend(noise(200_000, "jpg"));
    fs::write(src.join("photo.jpg"), jpg).unwrap();
    let mut exe = vec![0u8; 100_000];
    exe[0..2].copy_from_slice(b"MZ");
    exe[0x3c] = 0x80;
    exe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
    fs::write(src.join("app.exe"), exe).unwrap();
    src
}

/// Every file under `root`, keyed by relative path; directories map to None.
fn tree(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    walkdir::WalkDir::new(root)
        .min_depth(1)
        .into_iter()
        .map(|e| {
            let e = e.unwrap();
            let name = e
                .path()
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let data = e.file_type().is_file().then(|| fs::read(e.path()).unwrap());
            (name, data)
        })
        .collect()
}

fn options(password: Option<&str>, recovery: u8, level: Level) -> CreateOptions {
    CreateOptions {
        password: password.map(str::to_string),
        recovery_percent: recovery,
        level,
        threads: None,
    }
}

fn unpack(archive: &Path, to: &Path, password: Option<&str>) -> Result<Report> {
    let options = ExtractOptions {
        password: password.map(str::to_string),
        ..Default::default()
    };
    extract(archive, to, &options, &Progress::default())
}

#[test]
fn every_writable_format_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    let src = sample(dir.path());
    let expected = tree(&src);
    let cases: [(&str, Option<&str>, Level); 8] = [
        ("a.strata", None, Level::Fast),
        ("b.strata", Some("pässword"), Level::Normal),
        ("c.strata", None, Level::Max),
        ("d.zip", None, Level::Normal),
        ("e.zip", Some("pw"), Level::Normal),
        ("f.7z", None, Level::Normal),
        ("g.7z", Some("pw"), Level::Normal),
        ("h.tar.zst", None, Level::Normal),
    ];
    for (name, password, level) in cases {
        let archive = dir.path().join(name);
        let progress = Progress::default();
        create(
            &archive,
            std::slice::from_ref(&src),
            &options(password, 0, level),
            &progress,
        )
        .unwrap_or_else(|e| panic!("create {name}: {e}"));
        let out = dir.path().join(format!("out-{name}"));
        let report = unpack(&archive, &out, password).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(report.skipped.is_empty(), "{name}: {:?}", report.skipped);
        assert_eq!(tree(&out.join("src")), expected, "{name}");
        test(&archive, password, &Progress::default())
            .unwrap_or_else(|e| panic!("test {name}: {e}"));
        assert_eq!(
            preview(&archive, "src/readme.txt", password, 5).unwrap(),
            b"hello",
            "{name}"
        );
        assert!(list(&archive, password).unwrap().len() >= 6, "{name}");
    }
}

#[test]
fn encrypted_strata_hides_names_and_rejects_wrong_password() {
    let dir = tempfile::tempdir().unwrap();
    let src = sample(dir.path());
    let archive = dir.path().join("s.strata");
    create(
        &archive,
        &[src],
        &options(Some("right"), 0, Level::Fast),
        &Progress::default(),
    )
    .unwrap();
    let bytes = fs::read(&archive).unwrap();
    assert!(!bytes.windows(6).any(|w| w == b"readme"));
    assert!(matches!(list(&archive, None), Err(Error::PasswordRequired)));
    assert!(matches!(
        list(&archive, Some("wrong")),
        Err(Error::BadPassword)
    ));
}

#[test]
fn recovery_records_repair_damage() {
    let dir = tempfile::tempdir().unwrap();
    let src = sample(dir.path());
    for password in [None, Some("pw")] {
        let archive = dir.path().join("r.strata");
        create(
            &archive,
            std::slice::from_ref(&src),
            &options(password, 10, Level::Fast),
            &Progress::default(),
        )
        .unwrap();
        let good = fs::read(&archive).unwrap();

        let mut bad = good.clone();
        // A burst in the data, and one of the two trailers.
        let at = bad.len() / 3;
        bad[at..at + 8_000].fill(0xAA);
        let end = bad.len();
        bad[end - 20..].fill(0);
        fs::write(&archive, &bad).unwrap();
        assert!(test(&archive, password, &Progress::default()).is_err());

        let fixed = dir.path().join("fixed.strata");
        let report = recovery::repair(&archive, &fixed, &Progress::default()).unwrap();
        assert!(report.written && report.damaged > 0);
        assert_eq!(fs::read(&fixed).unwrap(), good);
        fs::remove_file(&fixed).unwrap();
    }
}

#[test]
fn too_much_damage_is_reported_not_hidden() {
    let dir = tempfile::tempdir().unwrap();
    let src = sample(dir.path());
    let archive = dir.path().join("r.strata");
    create(
        &archive,
        &[src],
        &options(None, 3, Level::Fast),
        &Progress::default(),
    )
    .unwrap();
    let mut bad = fs::read(&archive).unwrap();
    let len = bad.len();
    bad[100..len / 2].fill(0);
    fs::write(&archive, bad).unwrap();
    let fixed = dir.path().join("fixed.strata");
    assert!(recovery::repair(&archive, &fixed, &Progress::default()).is_err());
    assert!(!fixed.exists());
}

#[test]
fn add_and_delete_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let src = sample(dir.path());
    let archive = dir.path().join("e.strata");
    let opts = options(Some("pw"), 5, Level::Fast);
    create(
        &archive,
        std::slice::from_ref(&src),
        &opts,
        &Progress::default(),
    )
    .unwrap();

    let extra = dir.path().join("extra.txt");
    fs::write(&extra, "added later").unwrap();
    native::add(&archive, &[extra], &opts, &Progress::default()).unwrap();
    native::remove(
        &archive,
        &["src/readme.txt".into(), "src/logs".into()],
        Some("pw"),
        &Progress::default(),
    )
    .unwrap();

    let out = dir.path().join("out");
    unpack(&archive, &out, Some("pw")).unwrap();
    let mut expected = tree(&src);
    expected.retain(|k, _| k != "readme.txt" && !k.starts_with("logs"));
    assert_eq!(tree(&out.join("src")), expected);
    assert_eq!(fs::read(out.join("extra.txt")).unwrap(), b"added later");
    test(&archive, Some("pw"), &Progress::default()).unwrap();
}

#[test]
fn hostile_zip_cannot_escape() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("evil.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
    for name in [
        "../escaped.txt",
        "..\\escaped2.txt",
        "/abs.txt",
        "ok/fine.txt",
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"x").unwrap();
    }
    zip.finish().unwrap();

    let out = dir.path().join("deep/out");
    let report = unpack(&archive, &out, None).unwrap();
    assert_eq!(report.files, 1);
    assert_eq!(report.skipped.len(), 3);
    assert!(out.join("ok/fine.txt").exists());
    assert!(!dir.path().join("deep/escaped.txt").exists());
    assert!(!dir.path().join("deep/escaped2.txt").exists());
}

#[test]
fn existing_files_are_kept_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.txt");
    fs::write(&file, "from archive").unwrap();
    let archive = dir.path().join("n.strata");
    create(
        &archive,
        &[file],
        &options(None, 0, Level::Fast),
        &Progress::default(),
    )
    .unwrap();

    let out = dir.path().join("out");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("note.txt"), "mine").unwrap();
    unpack(&archive, &out, None).unwrap();
    assert_eq!(fs::read(out.join("note.txt")).unwrap(), b"mine");
    assert_eq!(fs::read(out.join("note (2).txt")).unwrap(), b"from archive");
}

#[cfg(windows)]
#[test]
fn mark_of_the_web_follows_extracted_files() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("setup.cmd");
    fs::write(&file, "echo hi").unwrap();
    let archive = dir.path().join("d.zip");
    create(
        &archive,
        &[file],
        &options(None, 0, Level::Fast),
        &Progress::default(),
    )
    .unwrap();
    let mark = "[ZoneTransfer]\r\nZoneId=3\r\n";
    fs::write(format!("{}:Zone.Identifier", archive.display()), mark).unwrap();
    let out = dir.path().join("out");
    unpack(&archive, &out, None).unwrap();
    let copied = fs::read_to_string(format!(
        "{}:Zone.Identifier",
        out.join("setup.cmd").display()
    ));
    assert_eq!(copied.unwrap(), mark);
}

/// Fixtures are from the `unrar` crate's test data (MIT / Apache-2.0).
#[test]
fn extracts_rar_including_encrypted_and_unicode() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, password) in [
        ("version.rar", None),
        ("unicode.rar", None),
        ("crypted.rar", Some("unrar")),
    ] {
        let archive = fixtures.join(name);
        let out = dir.path().join(name);
        let report = unpack(&archive, &out, password).unwrap_or_else(|e| panic!("{name}: {e}"));
        let files = tree(&out);
        assert_eq!(report.files, 1, "{name}: {:?}", report.skipped);
        assert_eq!(files.len(), 1, "{name}: temporary files left behind");
        let listed = list(&archive, password).unwrap();
        assert_eq!(
            files[&listed[0].path].as_ref().map(|d| d.len() as u64),
            Some(listed[0].size),
            "{name}"
        );
    }
    let out = dir.path().join("wrong");
    assert!(unpack(&fixtures.join("crypted.rar"), &out, Some("nope")).is_err());
    assert!(tree(&out).is_empty());
}
