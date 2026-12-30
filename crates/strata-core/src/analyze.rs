//! Picks a compression method per file from its first bytes.

/// How much of each file is inspected.
pub const SAMPLE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Already compressed or encrypted: compressing again wastes CPU.
    Store,
    Zstd,
    Lzma,
    /// LZMA2 behind a branch-call-jump filter, for x86 executables.
    LzmaX86,
}

fn has(head: &[u8], offset: usize, magic: &[u8]) -> bool {
    head.get(offset..offset + magic.len()) == Some(magic)
}

fn compressed_magic(head: &[u8]) -> bool {
    const AT_START: &[&[u8]] = &[
        b"PK\x03\x04",
        b"\x1f\x8b",
        b"\x28\xb5\x2f\xfd",
        b"7z\xbc\xaf\x27\x1c",
        b"Rar!\x1a\x07",
        b"\xfd7zXZ\x00",
        b"BZh",
        b"\xff\xd8\xff",
        b"\x89PNG\r\n",
        b"GIF8",
        b"OggS",
        b"fLaC",
        b"ID3",
        b"\x1a\x45\xdf\xa3", // Matroska / WebM
        b"STRATA\x1a",
    ];
    AT_START.iter().any(|m| head.starts_with(m))
        || has(head, 4, b"ftyp") // MP4, MOV, HEIC, AVIF
        || (has(head, 0, b"RIFF") && has(head, 8, b"WEBP"))
}

/// Shannon entropy in bits per byte.
pub fn entropy(data: &[u8]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let mut counts = [0u32; 256];
    for &b in data {
        counts[b as usize] += 1;
    }
    let len = data.len() as f64;
    counts
        .iter()
        .filter(|&&c| c > 0)
        .map(|&c| {
            let p = c as f64 / len;
            -p * p.log2()
        })
        .sum()
}

fn x86_executable(head: &[u8]) -> Option<bool> {
    if head.starts_with(b"MZ") {
        let at = head.get(0x3c..0x40)?;
        let pe = u32::from_le_bytes(at.try_into().ok()?) as usize;
        let machine = head.get(pe.checked_add(4)?..pe.checked_add(6)?)?;
        let machine = u16::from_le_bytes(machine.try_into().ok()?);
        return Some(machine == 0x14c || machine == 0x8664);
    }
    if head.starts_with(b"\x7fELF") {
        let machine = u16::from_le_bytes(head.get(18..20)?.try_into().ok()?);
        return Some(machine == 3 || machine == 62);
    }
    None
}

pub fn route(name: &str, head: &[u8]) -> Route {
    if compressed_magic(head) {
        return Route::Store;
    }
    if let Some(x86) = x86_executable(head) {
        return if x86 { Route::LzmaX86 } else { Route::Lzma };
    }
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    if matches!(
        ext.as_str(),
        "iso" | "img" | "bin" | "vhd" | "vhdx" | "pak" | "assets" | "wim"
    ) && entropy(head) < 7.9
    {
        return Route::Lzma;
    }
    if head.len() >= 4096 && entropy(head) > 7.5 {
        return Route::Store;
    }
    Route::Zstd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_by_content_not_just_name() {
        assert_eq!(route("a.txt", b"PK\x03\x04...."), Route::Store);
        assert_eq!(route("a.mp4", b"\0\0\0\x18ftypmp42"), Route::Store);
        assert_eq!(route("a.log", b"hello hello hello"), Route::Zstd);
        assert_eq!(route("x.iso", &[0u8; 8192]), Route::Lzma);

        // Deterministic pseudo-random bytes stand in for encrypted data.
        let mut noise = vec![0u8; 16384];
        blake3::Hasher::new().finalize_xof().fill(&mut noise);
        assert_eq!(route("secret.dat", &noise), Route::Store);

        let mut pe = vec![0u8; 256];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3c] = 0x80;
        pe[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
        assert_eq!(route("app.exe", &pe), Route::LzmaX86);
    }
}
