//! On-demand, metadata-only search. No persistent index or system service.
#![forbid(unsafe_code)]
use std::{
    env, fs, io::{self, BufRead}, path::{Path, PathBuf}, process::ExitCode,
    sync::{Arc, atomic::{AtomicBool, Ordering}},
    thread, time::{Duration, Instant, UNIX_EPOCH},
};
const MAX_ENTRIES: usize = 50_000;
const MAX_DEPTH: usize = 32;
const MAX_RESULTS: usize = 200;
const DEADLINE: Duration = Duration::from_secs(15);

#[derive(Debug)]
struct Record { relative: PathBuf, bytes: u64, modified: Option<u64> }
#[derive(Default)]
struct Filter { name: String, ext: Option<String>, min: Option<u64>, max: Option<u64>, since: Option<u64>, before: Option<u64> }
impl Filter {
    fn matches(&self, r: &Record) -> bool {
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
struct Index { records: Vec<Record>, examined: usize, skipped: usize, limited: bool, cancelled: bool, timed_out: bool }
fn link(m: &fs::Metadata) -> bool {
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        m.file_type().is_symlink() || m.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))] { m.file_type().is_symlink() }
}
fn ordinary(path: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_dir() || link(&m) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Choose an ordinary directory"));
    }
    Ok(())
}
fn check_dir(root: &Path, dir: &Path) -> io::Result<()> {
    let relative = dir.strip_prefix(root).map_err(|_| io::Error::other("Outside root"))?;
    ordinary(root)?;
    let mut path = root.to_path_buf();
    for part in relative.components() {
        if !matches!(part, std::path::Component::Normal(_)) { return Err(io::Error::other("Invalid relative path")); }
        path.push(part);
        ordinary(&path)?;
    }
    if dir.canonicalize()? != dir { return Err(io::Error::other("Directory changed")); }
    Ok(())
}
fn stop(index: &mut Index, cancelled: &AtomicBool, start: Instant) -> bool {
    index.cancelled = cancelled.load(Ordering::Relaxed);
    index.timed_out = start.elapsed() >= DEADLINE;
    index.cancelled || index.timed_out
}
fn index(root: &Path, cancelled: &AtomicBool) -> io::Result<Index> {
    ordinary(root)?;
    let root = root.canonicalize()?;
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
fn parse(args: Vec<std::ffi::OsString>) -> Result<(PathBuf, Filter), String> {
    let mut it = args.into_iter();
    let root = PathBuf::from(it.next().ok_or("Usage: arcta-search <folder> [--name text] [--ext txt] [--min-bytes N] [--max-bytes N] [--modified-after UNIX_SECONDS] [--modified-before UNIX_SECONDS]")?);
    let mut f = Filter::default();
    while let Some(flag) = it.next() {
        let value = it.next().ok_or("Missing filter value")?.into_string().map_err(|_| "Filter must be Unicode")?;
        let number = || value.parse::<u64>().map_err(|_| "Expected a nonnegative integer");
        match flag.to_str() {
            Some("--name") => f.name = value.to_lowercase(),
            Some("--ext") => {
                let e = value.trim_start_matches('.').to_lowercase();
                if e.is_empty() || e.contains(['/', '\\']) { return Err("Invalid extension".into()); }
                f.ext = Some(e);
            }
            Some("--min-bytes") => f.min = Some(number()?),
            Some("--max-bytes") => f.max = Some(number()?),
            Some("--modified-after") => f.since = Some(number()?),
            Some("--modified-before") => f.before = Some(number()?),
            _ => return Err("Unknown filter".into()),
        }
    }
    if matches!((f.min, f.max), (Some(a), Some(b)) if a > b)
        || matches!((f.since, f.before), (Some(a), Some(b)) if a > b) {
        return Err("Invalid filter range".into());
    }
    Ok((root, f))
}

fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn snapshot() -> Result<(), String> {
    let mut input = io::stdin().lock();
    let mut root = String::new();
    let mut query = String::new();
    input.read_line(&mut root).map_err(|e| e.to_string())?;
    input.read_line(&mut query).map_err(|e| e.to_string())?;
    let root = root.trim_end_matches(['\r','\n']);
    let query = query.trim_end_matches(['\r','\n']).trim();
    if root.is_empty() || query.is_empty() || query.len() > 1024 {
        return Err("Choose a folder and enter a search query (up to 1024 UTF-8 bytes)".into());
    }
    let filter = Filter { name: query.to_lowercase(), ..Default::default() };
    let mut result = index(Path::new(root), &AtomicBool::new(false)).map_err(|e| e.to_string())?;
    result.records.sort_by(|a,b| a.relative.cmp(&b.relative));
    let total = result.records.iter().filter(|r| filter.matches(r)).count();
    let entries: Vec<String> = result.records.iter().filter(|r| filter.matches(r)).take(MAX_RESULTS).map(|r|
        format!("{{\"name\":{},\"kind\":\"File\",\"bytes\":{}}}", json_string(&r.relative.to_string_lossy()), r.bytes)
    ).collect();
    println!("{{\"entries\":[{}],\"limited\":{},\"skipped\":{},\"total\":{},\"examined\":{}}}", entries.join(","), result.limited || result.timed_out || total > MAX_RESULTS, result.skipped,total,result.examined);
    Ok(())
}

fn run() -> Result<(), String> {
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--snapshot")) { return snapshot(); }
    let (root, filter) = parse(env::args_os().skip(1).collect())?;
    let cancelled = Arc::new(AtomicBool::new(false));
    let signal = Arc::clone(&cancelled);
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            match line {
                Ok(s) if s.trim().eq_ignore_ascii_case("cancel") => { signal.store(true, Ordering::Relaxed); break; }
                Ok(_) => {},
                Err(_) => break,
            }
        }
    });
    eprintln!("Indexing selected folder; type cancel and Enter to stop.");
    let worker = thread::spawn(move || index(&root, &cancelled));
    let mut report = worker.join().map_err(|_| "Search worker failed")?.map_err(|e| e.to_string())?;
    report.records.sort_by(|a, b| a.relative.cmp(&b.relative));
    let mut total = 0;
    for record in report.records.iter().filter(|r| filter.matches(r)) {
        total += 1;
        if total <= MAX_RESULTS {
            println!("{:?}\t{}\t{:?}", record.relative, record.bytes, record.modified);
        }
    }
    println!("indexed={} examined={} skipped={} matches={} shown={} cancelled={} timeout={} entry_limit={} partial={}",
        report.records.len(), report.examined, report.skipped, total, total.min(MAX_RESULTS),
        report.cancelled, report.timed_out, report.limited,
        report.cancelled || report.timed_out || report.limited || report.skipped > 0 || total > MAX_RESULTS);
    Ok(())
}
fn main() -> ExitCode {
    match run() { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("Error: {e}"); ExitCode::FAILURE } }
}
#[cfg(test)]
mod tests {
    use super::*;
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
    fn json_escapes_names() {
        assert_eq!(json_string("a\"\\\n"), "\"a\\\"\\\\\\u000a\"");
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
    #[test]
    fn invalid_range() {
        assert!(parse([".", "--min-bytes", "10", "--max-bytes", "1"].into_iter().map(Into::into).collect()).is_err());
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
