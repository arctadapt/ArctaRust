//! Best-effort filesystem and IPC validation. Not a sandbox.
use std::{fs, io::{self, BufRead, Read}, path::{Component, Path, PathBuf}};

pub fn is_link(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_type().is_symlink() || m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    { m.file_type().is_symlink() }
}
pub fn ordinary_dir(path: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_dir() || is_link(&m) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Not an ordinary directory"));
    }
    Ok(())
}
fn validate_drive(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Choose a drive-letter directory"));
        }
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}
pub fn check_ancestors(path: &Path) -> io::Result<()> {
    validate_drive(path)?;
    let mut current = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => return Err(io::Error::new(io::ErrorKind::InvalidInput, "Parent traversal is not supported")),
            Component::Prefix(_) => current.push(part),
            Component::RootDir | Component::CurDir | Component::Normal(_) => {
                current.push(part);
                ordinary_dir(&current)?;
            }
        }
    }
    ordinary_dir(path)
}
pub fn checked_root(path: &Path) -> io::Result<PathBuf> {
    if path.as_os_str().is_empty() { return Err(io::Error::new(io::ErrorKind::InvalidInput, "Choose a directory")); }
    if path.components().any(|p| p == Component::ParentDir) { return Err(io::Error::new(io::ErrorKind::InvalidInput, "Parent traversal is not supported")); }
    let absolute = std::path::absolute(path).map_err(|e| io::Error::new(e.kind(), format!("Absolute path: {e}")))?;
    check_ancestors(&absolute).map_err(|e| io::Error::new(e.kind(), format!("Input ancestors: {e}")))?;
    let canonical = absolute.canonicalize().map_err(|e| io::Error::new(e.kind(), format!("Canonical root: {e}")))?;
    check_ancestors(&canonical).map_err(|e| io::Error::new(e.kind(), format!("Canonical ancestors: {e}")))?;
    Ok(canonical)
}
pub fn checked_directory(root: &Path, dir: &Path) -> io::Result<()> {
    if !dir.starts_with(root) { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Outside root")); }
    check_ancestors(dir)?;
    if dir.canonicalize()? != dir { return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Directory changed")); }
    Ok(())
}
pub fn read_line_bounded(input: &mut impl BufRead, limit: usize) -> io::Result<String> {
    let mut line = String::new();
    let count = input.take((limit + 2) as u64).read_line(&mut line)?;
    if count == 0 || !line.ends_with('\n') {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Incomplete or oversized protocol line"));
    }
    let line = line.trim_end_matches(['\r','\n']);
    if line.len() > limit || line.contains(['\0','\r','\n']) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Invalid protocol line"));
    }
    Ok(line.to_owned())
}
// Some Windows text writers emit a UTF-8 BOM at the beginning of the stream.
pub fn read_root_line(input: &mut impl BufRead) -> io::Result<String> {
    let raw = read_line_bounded(input, 131075)?;
    let value = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    if value.len() > 131072 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Root line too long"));
    }
    Ok(value.to_owned())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn root_line_accepts_optional_utf8_bom() {
        assert_eq!(read_root_line(&mut &b"\xef\xbb\xbfC:\\test\r\n"[..]).unwrap(), r"C:\test");
        assert_eq!(read_root_line(&mut &b"C:\\test\n"[..]).unwrap(), r"C:\test");
    }
    #[test]
    fn protocol_bounds() {
        assert_eq!(read_line_bounded(&mut &b"abc\r\n"[..], 3).unwrap(), "abc");
        assert!(read_line_bounded(&mut &b"abcd\n"[..], 3).is_err());
        assert!(read_line_bounded(&mut &b"abc"[..], 3).is_err());
        assert!(read_line_bounded(&mut &b"a\0\n"[..], 3).is_err());
        assert_eq!(read_line_bounded(&mut &b"\n"[..], 3).unwrap(), "");
    }
    #[cfg(windows)]
    #[test]
    fn rejects_unc_and_device_prefixes() {
        assert!(validate_drive(Path::new(r"\\server\share")).is_err());
        assert!(validate_drive(Path::new(r"\\.\PhysicalDrive0")).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn rejects_linked_ancestor() {
        let base = std::env::temp_dir().join(format!("arcta-safety-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        let actual = base.join("actual");
        fs::create_dir_all(actual.join("child")).unwrap();
        std::os::unix::fs::symlink(&actual, base.join("alias")).unwrap();
        let rejected = checked_root(&base.join("alias").join("child")).is_err();
        fs::remove_dir_all(&base).unwrap();
        assert!(rejected);
    }
    #[test]
    fn rejects_parent_component() {
        let path = std::env::current_dir().unwrap().join("..");
        assert!(checked_root(&path).is_err());
    }
}
