//! Native JSON preference persistence, scoped to a separate per-user preview file.
use arctarust::{preferences::Preferences, safety::{check_ancestors, is_link}};
use serde_json::Value;
use std::{fs::{self, File, OpenOptions}, io::{self, Read, Write}, path::{Path, PathBuf}, time::{SystemTime, UNIX_EPOCH}};

const LIMIT: u64 = 8192;
pub fn path() -> io::Result<PathBuf> {
    let base = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or_else(|| io::Error::other("Local app data unavailable"))?);
    if !base.is_absolute() { return Err(io::Error::other("Invalid local app data path")); }
    check_ancestors(&base)?;
    Ok(base.join("ArctaRust").join("native-preferences.json"))
}
fn ordinary_file(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() && !is_link(&m) => Ok(true),
        Ok(_) => Err(io::Error::other("Unexpected preference path")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}
fn decode(bytes: &[u8]) -> io::Result<Preferences> {
    if bytes.len() as u64 > LIMIT { return Err(io::Error::other("Preferences exceed size limit")); }
    let v: Value = serde_json::from_slice(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData,e))?;
    if !v.is_object() { return Err(io::Error::other("Expected preferences object")); }
    let mut p = Preferences::default();
    if let Some(x) = v["Theme"].as_str().and_then(|s| s.parse().ok()) { p.theme = x; }
    if let Some(x) = v["Accent"].as_str().and_then(|s| s.parse().ok()) { p.accent = x; }
    if let Some(x) = v["DockPosition"].as_str().and_then(|s| s.parse().ok()) { p.dock_position = x; }
    if let Some(x) = v["DockOpacity"].as_u64().and_then(|x| u8::try_from(x).ok()) { let _ = p.set_dock_opacity(x); }
    if let Some(x) = v["DockWidth"].as_u64().and_then(|x| u16::try_from(x).ok()) { let _ = p.set_dock_width(x); }
    if let Some(x) = v["DockCompact"].as_bool() { p.dock_compact = x; }
    Ok(p)
}
pub fn load(path: &Path) -> io::Result<Preferences> {
    let dir = path.parent().ok_or_else(|| io::Error::other("Missing preferences directory"))?;
    if !dir.try_exists()? { return Ok(Preferences::default()); }
    check_ancestors(dir)?;
    if !ordinary_file(path)? { return Ok(Preferences::default()); }
    let mut bytes = Vec::new();
    File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    decode(&bytes)
}
pub fn save(path: &Path, p: Preferences) -> io::Result<()> {
    let dir = path.parent().ok_or_else(|| io::Error::other("Missing preferences directory"))?;
    let base = dir.parent().ok_or_else(|| io::Error::other("Missing parent directory"))?;
    check_ancestors(base)?;
    match fs::create_dir(dir) {
        Ok(()) => {},
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {},
        Err(e) => return Err(e),
    }
    check_ancestors(dir)?;
    ordinary_file(path)?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(io::Error::other)?.as_nanos();
    let temp = dir.join(format!("native-prefs-{}-{stamp}.tmp", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
    let result = (|| {
        file.write_all(p.to_json().as_bytes())?;
        file.sync_all()?;
        drop(file);
        check_ancestors(dir)?;
        ordinary_file(path)?;
        fs::rename(&temp,path)
    })();
    if result.is_err() { let _ = fs::remove_file(&temp); }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use arctarust::preferences::Theme;
    #[test]
    fn parse_validation() {
        let p = decode(br#"{"Theme":"Light","DockWidth":999,"DockOpacity":true,"Command":"ignored"}"#).unwrap();
        assert_eq!(p.theme, Theme::Light);
        assert_eq!(p.dock_width(),510);
        assert_eq!(p.dock_opacity(),93);
        assert!(decode(b"broken").is_err());
        assert!(decode(&vec![b'x';8193]).is_err());
    }
    #[test]
    fn roundtrip_and_replace() {
        let base = std::env::temp_dir().join(format!("arcta-native-test-{}-{}",std::process::id(),SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&base).unwrap();
        struct Fixture(PathBuf);
        impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
        let fixture = Fixture(base);
        let path = fixture.0.join("ArctaRust").join("native-preferences.json");
        assert_eq!(load(&path).unwrap(),Preferences::default());
        let mut p = Preferences::default();
        p.set_dock_width(620).unwrap();
        save(&path,p).unwrap();
        assert_eq!(load(&path).unwrap(),p);
        save(&path,Preferences::default()).unwrap();
        assert_eq!(load(&path).unwrap(),Preferences::default());
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(),1);
    }
}
