//! Resolve machine-wide installer roots from Windows, not inherited environment variables.
use std::{ffi::OsString, os::windows::{ffi::OsStringExt, fs::MetadataExt}, path::{Component, Path, PathBuf, Prefix}, sync::OnceLock};
use windows_sys::{core::GUID, Win32::{System::Com::CoTaskMemFree, UI::Shell::{FOLDERID_ProgramData, FOLDERID_ProgramFiles, SHGetKnownFolderPath}}};

struct SystemPaths {
    files: PathBuf,
    data: PathBuf,
}

static PATHS: OnceLock<Result<SystemPaths, String>> = OnceLock::new();

fn local_absolute(path: &Path) -> bool {
    let mut parts = path.components();
    matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        && matches!(parts.next(), Some(Component::RootDir))
        && matches!(parts.next(), Some(Component::Normal(_)))
        && parts.all(|part| matches!(part, Component::Normal(_)))
}

fn validate_root(path: &Path) -> Result<(), String> {
    if !local_absolute(path) {
        return Err(format!("Unsupported system folder path: {}", path.display()));
    }
    // Reject reparse points in the existing root chain. This is a startup check,
    // not a substitute for ACL or handle-based validation of individual writes.
    for ancestor in path.ancestors() {
        if ancestor.as_os_str().is_empty() {
            continue;
        }
        let metadata = std::fs::symlink_metadata(ancestor)
            .map_err(|e| format!("System folder {}: {e}", ancestor.display()))?;
        if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 {
            return Err(format!("Unsafe system folder: {}", ancestor.display()));
        }
    }
    Ok(())
}

fn known_folder(id: &GUID, name: &str) -> Result<PathBuf, String> {
    let mut raw = std::ptr::null_mut();
    let status = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut raw) };
    let result = if status != 0 || raw.is_null() {
        Err(format!("Could not resolve {name}: HRESULT {status:#x}"))
    } else {
        // Windows returns an allocated NUL-terminated UTF-16 string.
        let mut len = 0;
        unsafe {
            while *raw.add(len) != 0 {
                len += 1;
            }
            Ok(PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len))))
        }
    };
    unsafe { CoTaskMemFree(raw.cast()) };
    let path = result?;
    validate_root(&path)?;
    Ok(path)
}

fn paths() -> Result<&'static SystemPaths, String> {
    PATHS.get_or_init(|| Ok(SystemPaths {
        files: known_folder(&FOLDERID_ProgramFiles, "Program Files")?,
        data: known_folder(&FOLDERID_ProgramData, "ProgramData")?,
    })).as_ref().map_err(Clone::clone)
}

pub(crate) fn init_system_paths() -> Result<(), String> {
    let resolved = paths()?;
    // Called at process startup, before spawning any threads. Normalize the
    // inherited values for legacy helper code and child processes as well.
    unsafe {
        std::env::set_var("ProgramFiles", &resolved.files);
        std::env::set_var("ProgramData", &resolved.data);
    }
    Ok(())
}

pub(crate) fn program_files() -> PathBuf {
    paths().expect("system folders must be validated at startup").files.clone()
}

pub(crate) fn program_data() -> PathBuf {
    paths().expect("system folders must be validated at startup").data.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_absolute_drive_folder_paths() {
        assert!(local_absolute(Path::new(r"C:\Program Files")));
        assert!(local_absolute(Path::new(r"D:\System Data")));
        for bad in [r"C:", r"C:\", r"C:relative", r"\relative", r"\\server\share\dir",
            r"\\?\C:\Program Files", r"C:\folder\..\other", "relative"] {
            assert!(!local_absolute(Path::new(bad)), "{bad}");
        }
    }
}
