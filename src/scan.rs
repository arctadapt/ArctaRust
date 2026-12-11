use std::{fs, io, path::{Path, PathBuf}};
const MAX_ENTRIES: usize = 50_000;
const MAX_DEPTH: usize = 32;
const MAX_MATCHES: usize = 100;

#[derive(Debug, Default)]
pub struct Report {
    pub examined: usize,
    pub skipped: usize,
    pub files: usize,
    pub bytes: u64,
    pub matches: Vec<PathBuf>,
    pub partial: bool,
}
use arctarust::safety::{is_link, checked_root, checked_directory};
fn skip(r: &mut Report) { r.skipped += 1; r.partial = true; }

pub fn walk(root: &Path, query: Option<&str>) -> io::Result<Report> {
    let root = checked_root(root)?;
    let query = query.map(str::to_lowercase);
    let mut r = Report::default();
    let mut pending = vec![(root.clone(), 0usize)];
    'scan: while let Some((dir, depth)) = pending.pop() {
        if checked_directory(&root, &dir).is_err() { skip(&mut r); continue; }
        let entries = match fs::read_dir(&dir) {
            Ok(v) => v, Err(_) => { skip(&mut r); continue; }
        };
        for entry in entries {
            if r.examined == MAX_ENTRIES { r.partial = true; break 'scan; }
            r.examined += 1;
            let entry = match entry { Ok(v) => v, Err(_) => { skip(&mut r); continue; } };
            let path = entry.path();
            let m = match fs::symlink_metadata(&path) {
                Ok(v) => v, Err(_) => { skip(&mut r); continue; }
            };
            if is_link(&m) { skip(&mut r); continue; }
            if let Some(q) = &query {
                if entry.file_name().to_string_lossy().to_lowercase().contains(q) {
                    if r.matches.len() < MAX_MATCHES { r.matches.push(path.clone()); }
                    else { r.partial = true; }
                }
            }
            if m.is_dir() {
                if depth < MAX_DEPTH { pending.push((path, depth + 1)); }
                else { skip(&mut r); }
            } else if m.is_file() {
                r.files += 1;
                match r.bytes.checked_add(m.len()) {
                    Some(n) => r.bytes = n,
                    None => { r.bytes = u64::MAX; r.partial = true; }
                }
            }
        }
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    fn fixture() -> Temp {
        let p = std::env::temp_dir().join(format!("arctarust-test-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&p).unwrap();
        Temp(p)
    }
    #[test]
    fn search_and_size() {
        let t = fixture();
        fs::create_dir(t.0.join("sub")).unwrap();
        fs::write(t.0.join("Notes.TXT"), b"abc").unwrap();
        fs::write(t.0.join("sub").join("other"), b"12345").unwrap();
        let r = walk(&t.0, Some("notes")).unwrap();
        assert_eq!(r.matches.len(), 1);
        assert_eq!(r.files, 2);
        assert_eq!(r.bytes, 8);
        assert!(!r.partial);
    }
    #[test]
    fn rejects_file_root() {
        let t = fixture();
        let p = t.0.join("file");
        fs::write(&p, b"x").unwrap();
        assert!(walk(&p, None).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn skips_symlinks() {
        let t = fixture();
        std::os::unix::fs::symlink(&t.0, t.0.join("loop")).unwrap();
        let r = walk(&t.0, None).unwrap();
        assert_eq!(r.skipped, 1);
        assert!(r.partial);
    }
}
