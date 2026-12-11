//! CLI and snapshot adapter for the shared search domain.
#![forbid(unsafe_code)]
use std::{env, io::{self, BufRead}, path::{Path, PathBuf}, process::ExitCode, sync::{Arc, atomic::{AtomicBool, Ordering}}, thread};
use arctarust::{search::{Filter, index, MAX_RESULTS}, safety::{read_line_bounded, read_root_line}};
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
    let root = read_root_line(&mut input).map_err(|e| e.to_string())?;
    let query = read_line_bounded(&mut input, 1024).map_err(|e| e.to_string())?;
    let query = query.trim();
    if root.is_empty() || query.is_empty() || query.len() > 1024 {
        return Err("Choose a folder and enter a search query (up to 1024 UTF-8 bytes)".into());
    }
    let filter = Filter { name: query.to_lowercase(), ..Default::default() };
    let mut result = index(Path::new(&root), &AtomicBool::new(false)).map_err(|e| e.to_string())?;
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
    #[test]
    fn json_escapes_names() {
        assert_eq!(json_string("a\"\\\n"), "\"a\\\"\\\\\\u000a\"");
    }
    #[test]
    fn invalid_range() {
        assert!(parse([".", "--min-bytes", "10", "--max-bytes", "1"].into_iter().map(Into::into).collect()).is_err());
    }
}
