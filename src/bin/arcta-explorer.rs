//! Read-only explorer prototype. No shell integration, file execution or writes.
#![forbid(unsafe_code)]

use std::{
    env, fs, io::{self, BufRead, Write}, path::{Path, PathBuf}, process::ExitCode,
};

const MAX_ENTRIES: usize = 5_000;
const PAGE_SIZE: usize = 25;
const MAX_DEPTH: usize = 32;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind { Directory, File, Link, Other, Unavailable }

#[derive(Debug)]
struct Entry { path: PathBuf, kind: Kind, bytes: Option<u64> }

#[derive(Debug, Default)]
struct Listing { entries: Vec<Entry>, skipped: usize, limited: bool }

fn link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    { meta.file_type().is_symlink() }
}

fn ordinary_dir(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || link(&meta) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Not an ordinary directory"));
    }
    Ok(())
}

fn list(dir: &Path) -> io::Result<Listing> {
    ordinary_dir(dir)?;
    let mut result = Listing::default();
    for (i, item) in fs::read_dir(dir)?.enumerate() {
        if i >= MAX_ENTRIES { result.limited = true; break; }
        let item = match item {
            Ok(item) => item,
            Err(_) => { result.skipped += 1; continue; }
        };
        let path = item.path();
        let (kind, bytes) = match fs::symlink_metadata(&path) {
            Ok(m) if link(&m) => (Kind::Link, None),
            Ok(m) if m.is_dir() => (Kind::Directory, None),
            Ok(m) if m.is_file() => (Kind::File, Some(m.len())),
            Ok(_) => (Kind::Other, None),
            Err(_) => (Kind::Unavailable, None),
        };
        result.entries.push(Entry { path, kind, bytes });
    }
    result.entries.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.path.cmp(&b.path)));
    Ok(result)
}

struct Navigator { root: PathBuf, current: PathBuf }
impl Navigator {
    fn new(root: &Path) -> io::Result<Self> {
        ordinary_dir(root)?;
        let root = root.canonicalize()?;
        ordinary_dir(&root)?;
        Ok(Self { current: root.clone(), root })
    }

    fn validate(&self, path: &Path) -> io::Result<()> {
        let relative = path.strip_prefix(&self.root)
            .map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "Outside selected root"))?;
        ordinary_dir(&self.root)?;
        let mut checked = self.root.clone();
        for (i, part) in relative.components().enumerate() {
            if i >= MAX_DEPTH || !matches!(part, std::path::Component::Normal(_)) {
                return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid navigation path or depth limit"));
            }
            checked.push(part);
            ordinary_dir(&checked)?;
        }
        if path.canonicalize()? != path {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "Path changed"));
        }
        Ok(())
    }

    fn enter(&mut self, entry: &Entry) -> io::Result<()> {
        if entry.kind != Kind::Directory || entry.path.parent() != Some(self.current.as_path()) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Select an ordinary child folder"));
        }
        self.validate(&entry.path)?;
        self.current.clone_from(&entry.path);
        Ok(())
    }

    fn up(&mut self) -> io::Result<()> {
        if self.current != self.root {
            let parent = self.current.parent().ok_or_else(|| io::Error::other("No parent"))?.to_path_buf();
            self.validate(&parent)?;
            self.current = parent;
        }
        Ok(())
    }

    fn listing(&self) -> io::Result<Listing> {
        self.validate(&self.current)?;
        list(&self.current)
    }
}


fn json_string(value: &str) -> String {
    let mut s = String::from("\"");
    for c in value.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            c if c.is_control() => s.push_str(&format!("\\u{:04x}", c as u32)),
            c => s.push(c),
        }
    }
    s.push('"');
    s
}

// Snapshot protocol: fixed argument, root and relative directory on UTF-8 stdin.
fn snapshot() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut root = String::new();
    let mut relative = String::new();
    input.read_line(&mut root)?;
    input.read_line(&mut relative)?;
    let trim_line = |s: String| s.trim_end_matches(['\r', '\n']).to_owned();
    let root = trim_line(root);
    let relative = trim_line(relative);
    let mut nav = Navigator::new(Path::new(&root))?;
    for part in Path::new(&relative).components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Invalid relative folder"));
        }
        nav.current.push(part);
    }
    let listing = nav.listing()?;
    let mut rows = Vec::new();
    for e in &listing.entries {
        let name = e.path.file_name().unwrap_or_default();
        let valid_name = name.to_str();
        let kind = if valid_name.is_none() && e.kind == Kind::Directory {
            "Unavailable".to_owned()
        } else {
            format!("{:?}", e.kind)
        };
        rows.push(format!(
            "{{\"name\":{},\"kind\":{},\"bytes\":{}}}",
            json_string(&name.to_string_lossy()),
            json_string(&kind),
            e.bytes.map_or_else(|| "null".to_owned(), |n| n.to_string())
        ));
    }
    println!("{{\"limited\":{},\"skipped\":{},\"entries\":[{}]}}", listing.limited, listing.skipped, rows.join(","));
    Ok(())
}

fn run() -> io::Result<()> {
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--snapshot")) {
        return snapshot();
    }
    let mut args = env::args_os().skip(1);
    let root = args.next().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Usage: arcta-explorer <folder>"))?;
    if args.next().is_some() { return Err(io::Error::new(io::ErrorKind::InvalidInput, "Select exactly one root")); }
    let mut nav = Navigator::new(Path::new(&root))?;
    let mut listing = nav.listing()?;
    let mut page = 0usize;
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    loop {
        let pages = listing.entries.len().div_ceil(PAGE_SIZE).max(1);
        page = page.min(pages - 1);
        println!("\nFolder: {:?} | Page {}/{}", nav.current, page + 1, pages);
        if listing.limited || listing.skipped > 0 {
            println!("Partial listing: entry cap={}, unreadable entries={}", listing.limited, listing.skipped);
        }
        for (i, e) in listing.entries.iter().enumerate().skip(page * PAGE_SIZE).take(PAGE_SIZE) {
            println!("{:>4}  {:?}  {:?}  {:?} bytes", i + 1, e.kind, e.path.file_name().unwrap_or_default(), e.bytes);
        }
        print!("Folder number | n next | p previous | u up | r refresh | q quit > ");
        io::stdout().flush()?;
        let Some(line) = lines.next() else { break };
        let line = line?;
        let command = line.trim();
        match command {
            "q" => break,
            "n" => page = (page + 1).min(pages - 1),
            "p" => page = page.saturating_sub(1),
            "r" => match nav.listing() {
                Ok(v) => { listing = v; page = 0; },
                Err(e) => eprintln!("Refresh failed: {e}"),
            },
            _ => {
                let old = nav.current.clone();
                let change = if command == "u" {
                    nav.up()
                } else if let Some(entry) = command.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|n| listing.entries.get(n)) {
                    nav.enter(entry)
                } else {
                    Err(io::Error::new(io::ErrorKind::InvalidInput, "Unknown command or folder number"))
                };
                match change.and_then(|_| nav.listing()) {
                    Ok(v) => { listing = v; page = 0; },
                    Err(e) => { nav.current = old; eprintln!("Navigation failed: {e}"); }
                }
            }
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("Error: {e}"); ExitCode::FAILURE }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    fn fixture() -> Temp {
        let p = env::temp_dir().join(format!("arcta-explorer-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir(&p).unwrap();
        fs::create_dir(p.join("sub")).unwrap();
        fs::write(p.join("file.txt"), b"abc").unwrap();
        Temp(p)
    }
    #[test]
    fn json_escapes_names() {
        assert_eq!(json_string("a\"\\\n"), "\"a\\\"\\\\\\u000a\"");
    }
    #[test]
    fn navigation_and_metadata() {
        let t = fixture();
        let mut nav = Navigator::new(&t.0).unwrap();
        let listing = nav.listing().unwrap();
        assert_eq!(listing.entries.len(), 2);
        assert_eq!(listing.entries[0].kind, Kind::Directory);
        assert_eq!(listing.entries[1].bytes, Some(3));
        assert!(nav.enter(&listing.entries[1]).is_err());
        nav.enter(&listing.entries[0]).unwrap();
        assert!(nav.listing().unwrap().entries.is_empty());
        nav.up().unwrap();
        nav.up().unwrap();
        assert_eq!(nav.current, nav.root);
    }
    #[test]
    fn rejects_outside_root() {
        let t = fixture();
        let nav = Navigator::new(&t.0).unwrap();
        assert!(nav.validate(nav.root.parent().unwrap()).is_err());
    }
    #[cfg(unix)]
    #[test]
    fn link_is_not_navigable() {
        let t = fixture();
        std::os::unix::fs::symlink(t.0.join("sub"), t.0.join("link")).unwrap();
        let mut nav = Navigator::new(&t.0).unwrap();
        let listing = nav.listing().unwrap();
        let entry = listing.entries.iter().find(|e| e.kind == Kind::Link).unwrap();
        assert!(nav.enter(entry).is_err());
    }
}
