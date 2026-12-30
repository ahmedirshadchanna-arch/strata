# Strata

An archive manager that works the way WinRAR does, with its own open archive
format. Rust engine, Tauri v2 window, command-line tool, Explorer menu.

Tested on Windows 11. macOS and Linux are untested.

## Using it

The window is a small file manager. Select files or folders and press **Add**.
Double-click an archive to go inside it, and **Backspace** to come back out.

| Key | Action |
|---|---|
| Alt+A | Add to archive |
| Alt+E | Extract to a folder |
| Alt+T | Test |
| Alt+V | View inside Strata |
| Enter / double-click | Open |
| Del | Delete (Recycle Bin on disk; permanent inside an archive) |
| F3, Ctrl+F | Find |
| F5 | Refresh |

Command line:

```
strata a backup.strata Documents -r 5 -p     # create, 5% recovery, ask for password
strata x backup.strata -o restored           # extract
strata l photos.rar                          # list
strata t backup.strata                       # test
strata d backup.strata Documents/old         # delete inside the archive
strata a backup.strata more.txt --update     # add to an existing archive
strata repair backup.strata                  # fix damaged bytes
```

Scripts can pass the password in the `STRATA_PASSWORD` environment variable.

## Formats

| Format | Create | Extract | Encryption when creating |
|---|---|---|---|
| `.strata` | yes | yes | AES-256-GCM, Argon2id, file names hidden |
| `.7z` | yes | yes | AES-256, file names hidden |
| `.zip` | yes | yes | AES-256, file names visible |
| `.tar.zst` | yes | yes | none |
| `.rar` | no (proprietary) | yes, v4 and v5 | |
| `.tar`, `.tar.gz`, `.tar.xz` | no | yes | |

A `.strata` file can only be opened by Strata. Send `.zip` or `.7z` to others.

## What `.strata` does

- **Picks a method per file** from its first 64 KB: already-compressed data is
  stored, x86 programs and disk images use LZMA2, everything else Zstandard.
- **Solid blocks in parallel.**
- **Recovery records** (Reed-Solomon, 0 to 30%) repair overwritten or rotten
  bytes. They cannot repair a truncated file.
- **Edit in place**: add and delete without extracting.

## Safety

- Entry names that would write outside the destination are refused.
- Extraction never writes through a symlink or junction, and links stored in
  archives are not recreated.
- The "downloaded from the internet" mark follows extracted files.
- Existing files are kept by default.

## Measured

158 MB (337 source and program files, plus 64 MB of incompressible data), 8
logical cores, warm cache:

| | Time | Output |
|---|---|---|
| Windows `tar` zip | 3.5 to 5.0 s | 75.5 MB |
| Strata zip | 1.7 to 1.8 s | 75.5 MB |
| `.strata` fast | 0.7 s | 75.5 MB |
| `.strata` normal | 6.7 to 7.8 s | 72.6 MB |
| `.strata` best | 43 s | 71.9 MB |
| `.7z` | 19 s | 72.7 MB |

`.strata`, `.7z` and `.tar.zst` peaked at about 440 to 560 MB of memory.
WinRAR was not installed, so there is no comparison with it.

## Not done

- Dragging files out of the window into Explorer
- Mounting an archive as a drive
- ISO extraction
- NTFS alternate data streams and permissions are not stored
- Creating multi-part archives
- A signed installer

## Building

Needs Rust (MSVC toolchain), Visual Studio C++ Build Tools and Node.

```
cargo build --release            # strata.exe and strata_shell.dll
cargo test --release
cd app
npm install
npx tauri build --no-bundle      # target\release\strata-app.exe
npx tauri build                  # installer (downloads NSIS the first time)
```

## Explorer menu

The installer adds entries under **Show more options**.

For the top-level Windows 11 menu, `packaging\register-modern-menu.ps1`
registers a package for your user. It needs Developer Mode. Read the script
before running it. This menu has not been tried inside Explorer yet.

## Layout

```
crates/strata-core    engine
crates/strata-cli     command line
crates/strata-shell   Windows 11 menu (IExplorerCommand)
app                   desktop window (React + Tauri)
packaging             installer hooks, package manifest
```

Licensed MIT. RAR reading uses RARLAB's UnRAR source, whose licence forbids
using it to build a RAR compressor.

## Download

Get the Windows installer from [Releases](https://github.com/ahmedirshadchanna-arch/strata/releases/latest). It is not code-signed, so Windows may warn you before it runs.

## Licence

MIT: see LICENSE.
