//! "Strata" submenu in the Windows 11 context menu.
//!
//! Explorer loads this DLL through a sparse package (see `packaging/`). It does
//! no archive work itself: each command starts `strata-app.exe`, found next to
//! the DLL, so a crash in the engine can never take Explorer down.

#![cfg(windows)]
#![allow(non_snake_case)]

use std::ffi::{c_void, OsString};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows::core::{
    implement, Error, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, PWSTR,
};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_NOTIMPL, E_POINTER, HINSTANCE,
    HMODULE, S_FALSE, S_OK,
};
use windows::Win32::System::Com::{CoTaskMemFree, IBindCtx, IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows::Win32::UI::Shell::{
    IEnumExplorerCommand, IEnumExplorerCommand_Impl, IExplorerCommand, IExplorerCommand_Impl,
    IShellItemArray, SHStrDupW, ECF_DEFAULT, ECF_HASSUBCOMMANDS, ECS_ENABLED, ECS_HIDDEN,
    SIGDN_FILESYSPATH,
};

/// Must match the CLSID in `packaging/AppxManifest.xml`.
pub const CLSID: GUID = GUID::from_u128(0x7c1d0f6a_3b52_4f0e_9a41_5d7e2c9b8a13);

static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

#[no_mangle]
extern "system" fn DllMain(instance: HINSTANCE, _reason: u32, _reserved: *mut c_void) -> BOOL {
    MODULE.store(instance.0, Ordering::Relaxed);
    true.into()
}

fn app_path() -> Result<PathBuf> {
    let mut buffer = [0u16; 32768];
    let module = HMODULE(MODULE.load(Ordering::Relaxed));
    // SAFETY: the buffer length is passed with the slice.
    let len = unsafe { GetModuleFileNameW(Some(module), &mut buffer) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err(Error::from(E_FAIL));
    }
    Ok(PathBuf::from(OsString::from_wide(&buffer[..len])).with_file_name("strata-app.exe"))
}

fn wide_string(text: &str) -> Result<PWSTR> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: `wide` is NUL-terminated; the shell frees the copy.
    unsafe { SHStrDupW(PWSTR(wide.as_ptr() as *mut _)) }
}

fn selected_paths(items: Ref<IShellItemArray>) -> Result<Vec<OsString>> {
    let items = items.ok()?;
    let mut paths = Vec::new();
    // SAFETY: indices stay below GetCount, and each returned string is freed once.
    unsafe {
        for i in 0..items.GetCount()? {
            let name = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            paths.push(OsString::from_wide(name.as_wide()));
            CoTaskMemFree(Some(name.0 as *const c_void));
        }
    }
    Ok(paths)
}

#[derive(Clone, Copy)]
struct Verb {
    title: &'static str,
    argument: &'static str,
    archives_only: bool,
}

const VERBS: [Verb; 4] = [
    Verb {
        title: "Extract here",
        argument: "--extract-here",
        archives_only: true,
    },
    Verb {
        title: "Extract to folder",
        argument: "--extract-to-folder",
        archives_only: true,
    },
    Verb {
        title: "Compress…",
        argument: "--compress",
        archives_only: false,
    },
    Verb {
        title: "Compress and encrypt…",
        argument: "--compress-encrypted",
        archives_only: false,
    },
];

fn is_archive(path: &OsString) -> bool {
    let name = path.to_string_lossy().to_ascii_lowercase();
    [
        ".strata", ".zip", ".7z", ".rar", ".tar", ".tar.gz", ".tgz", ".tar.xz", ".tar.zst",
    ]
    .iter()
    .any(|ext| name.ends_with(ext))
}

/// One entry in the submenu, or the submenu itself when `verb` is `None`.
#[implement(IExplorerCommand)]
struct Command {
    verb: Option<Verb>,
}

impl IExplorerCommand_Impl for Command_Impl {
    fn GetTitle(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        wide_string(self.verb.map_or("Strata", |v| v.title))
    }

    fn GetIcon(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        wide_string(&format!("{},0", app_path()?.display()))
    }

    fn GetToolTip(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        Err(Error::from(E_NOTIMPL))
    }

    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(GUID::zeroed())
    }

    fn GetState(&self, items: Ref<IShellItemArray>, _: BOOL) -> Result<u32> {
        let hidden = self.verb.is_some_and(|v| v.archives_only)
            && !selected_paths(items).is_ok_and(|p| p.iter().all(is_archive));
        Ok(if hidden { ECS_HIDDEN } else { ECS_ENABLED }.0 as u32)
    }

    fn Invoke(&self, items: Ref<IShellItemArray>, _: Ref<IBindCtx>) -> Result<()> {
        let Some(verb) = self.verb else {
            return Ok(());
        };
        // Arguments go to CreateProcess directly: no shell, so no injection.
        std::process::Command::new(app_path()?)
            .arg(verb.argument)
            .args(selected_paths(items)?)
            .spawn()
            .map_err(|_| Error::from(E_FAIL))?;
        Ok(())
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(if self.verb.is_none() {
            ECF_HASSUBCOMMANDS
        } else {
            ECF_DEFAULT
        }
        .0 as u32)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        if self.verb.is_some() {
            return Err(Error::from(E_NOTIMPL));
        }
        Ok(Commands {
            next: AtomicUsize::new(0),
        }
        .into())
    }
}

#[implement(IEnumExplorerCommand)]
struct Commands {
    next: AtomicUsize,
}

impl IEnumExplorerCommand_Impl for Commands_Impl {
    fn Next(&self, count: u32, out: *mut Option<IExplorerCommand>, fetched: *mut u32) -> HRESULT {
        if out.is_null() {
            return E_POINTER;
        }
        let mut written = 0;
        while written < count {
            let Some(&verb) = VERBS.get(self.next.load(Ordering::Relaxed)) else {
                break;
            };
            // SAFETY: the caller provides room for `count` pointers.
            unsafe {
                out.add(written as usize)
                    .write(Some(Command { verb: Some(verb) }.into()))
            };
            self.next.fetch_add(1, Ordering::Relaxed);
            written += 1;
        }
        if !fetched.is_null() {
            // SAFETY: checked for null.
            unsafe { fetched.write(written) };
        }
        if written == count {
            S_OK
        } else {
            S_FALSE
        }
    }

    fn Skip(&self, count: u32) -> Result<()> {
        let at = self.next.load(Ordering::Relaxed);
        self.next.store(
            at.saturating_add(count as usize).min(VERBS.len()),
            Ordering::Relaxed,
        );
        Ok(())
    }

    fn Reset(&self) -> Result<()> {
        self.next.store(0, Ordering::Relaxed);
        Ok(())
    }

    fn Clone(&self) -> Result<IEnumExplorerCommand> {
        Ok(Commands {
            next: AtomicUsize::new(self.next.load(Ordering::Relaxed)),
        }
        .into())
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        if !outer.is_null() {
            return Err(Error::from(CLASS_E_NOAGGREGATION));
        }
        let command: IExplorerCommand = Command { verb: None }.into();
        // SAFETY: COM passes valid `iid` and `object` pointers.
        unsafe { command.query(iid, object).ok() }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// # Safety
/// Called by COM with valid pointers.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    object: *mut *mut c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || object.is_null() {
        return E_POINTER;
    }
    if *clsid != CLSID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = Factory.into();
    factory.query(iid, object)
}

#[no_mangle]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    // Stay loaded; Explorer unloads us when it exits.
    S_FALSE
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    /// Walks the same COM path Explorer does, without registering anything.
    #[test]
    fn class_factory_yields_the_submenu() {
        // SAFETY: valid pointers throughout; COM is initialised on this thread.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let mut raw = std::ptr::null_mut();
            DllGetClassObject(&CLSID, &IClassFactory::IID, &mut raw)
                .ok()
                .unwrap();
            let factory = IClassFactory::from_raw(raw);
            let root: IExplorerCommand = factory.CreateInstance(None).unwrap();
            assert_eq!(root.GetTitle(None).unwrap().to_string().unwrap(), "Strata");
            assert_eq!(root.GetFlags().unwrap(), ECF_HASSUBCOMMANDS.0 as u32);

            let commands = root.EnumSubCommands().unwrap();
            let mut items: [Option<IExplorerCommand>; 8] = Default::default();
            let mut fetched = 0;
            assert_eq!(commands.Next(&mut items, Some(&mut fetched)), S_FALSE);
            let titles: Vec<String> = items
                .iter()
                .flatten()
                .map(|c| c.GetTitle(None).unwrap().to_string().unwrap())
                .collect();
            assert_eq!(fetched, 4);
            assert_eq!(titles, VERBS.map(|v| v.title));
        }
    }

    #[test]
    fn extract_verbs_only_apply_to_archives() {
        assert!(is_archive(&"C:\\x\\a.TAR.ZST".into()));
        assert!(!is_archive(&"C:\\x\\a.txt".into()));
    }
}
