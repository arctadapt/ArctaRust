//! Shared bounded metadata indexing and filters.
use std::{fs, io, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering}, time::{Duration, Instant, UNIX_EPOCH}};
const MAX_ENTRIES: usize = 50_000;
const MAX_DEPTH: usize = 32;
pub const MAX_RESULTS: usize = 200;
const DEADLINE: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub struct Record { pub relative: PathBuf, pub bytes: u64, pub modified: Option<u64> }
#[derive(Default)]
pub struct Filter { pub name: String, pub ext: Option<String>, pub min: Option<u64>, pub max: Option<u64>, pub since: Option<u64>, pub before: Option<u64> }
impl Filter {
    pub fn matches(&self, r: &Record) -> bool {
        let name = r.relative.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        name.contains(&self.name)
            && self.ext.as_ref().is_none_or(|e| r.relative.extension().is_some_and(|x| x.to_string_lossy().to_lowercase() == *e))
            && self.min.is_none_or(|n| r.bytes >= n)
            && self.max.is_none_or(|n| r.bytes <= n)
            && self.since.is_none_or(|n| r.modified.is_some_and(|m| m >= n))
            && self.before.is_none_or(|n| r.modified.is_some_and(|m| m <= n))
    }
}
#[derive(Default)]
pub struct Index { pub records: Vec<Record>, pub examined: usize, pub skipped: usize, pub limited: bool, pub cancelled: bool, pub timed_out: bool }
use crate::safety::{is_link as link, checked_root, checked_directory as check_dir};
fn stop(index: &mut Index, cancelled: &AtomicBool, start: Instant) -> bool {
    index.cancelled = cancelled.load(Ordering::Relaxed);
    index.timed_out = start.elapsed() >= DEADLINE;
    index.cancelled || index.timed_out
}
pub fn index(root: &Path, cancelled: &AtomicBool) -> io::Result<Index> {
    let root = checked_root(root)?;
    let mut result = Index::default();
    let mut pending = vec![(root.clone(), 0usize)];
    let start = Instant::now();
    'scan: while let Some((dir, depth)) = pending.pop() {
        if stop(&mut result, cancelled, start) { break; }
        if check_dir(&root, &dir).is_err() { result.skipped += 1; continue; }
        let entries = match fs::read_dir(&dir) {
            Ok(v) => v, Err(_) => { result.skipped += 1; continue; }
        };
        for item in entries {
            if stop(&mut result, cancelled, start) { break 'scan; }
            if result.examined >= MAX_ENTRIES { result.limited = true; break 'scan; }
            result.examined += 1;
            let item = match item { Ok(v) => v, Err(_) => { result.skipped += 1; continue; } };
            let path = item.path();
            let m = match fs::symlink_metadata(&path) {
                Ok(v) => v, Err(_) => { result.skipped += 1; continue; }
            };
            if link(&m) { result.skipped += 1; continue; }
            if m.is_dir() {
                if depth < MAX_DEPTH { pending.push((path, depth + 1)); }
                else { result.skipped += 1; }
            } else if m.is_file() {
                let relative = path.strip_prefix(&root).map_err(|_| io::Error::other("Outside root"))?.to_path_buf();
                let modified = m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs());
                result.records.push(Record { relative, bytes: m.len(), modified });
            }
        }
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    struct Temp(PathBuf);
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    fn fixture() -> Temp {
        let p = env::temp_dir().join(format!("arcta-index-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&p).unwrap();
        fs::write(p.join("Report.TXT"), b"12345").unwrap();
        fs::write(p.join("photo.png"), b"1").unwrap();
        Temp(p)
    }
    #[test]
    fn combined_filters() {
        let t = fixture();
        let r = index(&t.0, &AtomicBool::new(false)).unwrap();
        let f = Filter { name: "report".into(), ext: Some("txt".into()), min: Some(4), max: Some(6), ..Default::default() };
        assert_eq!(r.records.iter().filter(|x| f.matches(x)).count(), 1);
    }
    #[test]
    fn time_filter() {
        let r = Record { relative: "a.txt".into(), bytes: 1, modified: Some(100) };
        assert!(Filter { since: Some(90), before: Some(100), ..Default::default() }.matches(&r));
        assert!(!Filter { since: Some(101), ..Default::default() }.matches(&r));
    }
    #[test]
    fn cancellation() {
        let t = fixture();
        let r = index(&t.0, &AtomicBool::new(true)).unwrap();
        assert!(r.cancelled);
        assert!(r.records.is_empty());
    }
    #[cfg(unix)]
    #[test]
    fn skips_links() {
        let t = fixture();
        std::os::unix::fs::symlink(&t.0, t.0.join("loop")).unwrap();
        let r = index(&t.0, &AtomicBool::new(false)).unwrap();
        assert_eq!(r.skipped, 1);
        assert_eq!(r.records.len(), 2);
    }
}
