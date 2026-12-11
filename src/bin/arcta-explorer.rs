//! CLI and snapshot adapter for the shared read-only Explorer.
#![forbid(unsafe_code)]
use std::{env, io::{self, BufRead, Write}, path::Path, process::ExitCode};
use arctarust::{explorer::{Kind, Navigator}, safety::{read_line_bounded, read_root_line}};
const PAGE_SIZE: usize = 25;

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
    let root = read_root_line(&mut input)?;
    let relative = read_line_bounded(&mut input, 131072)?;
    let mut nav = Navigator::new(Path::new(&root))?;
    nav.navigate_relative(Path::new(&relative))?;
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
        println!("\nFolder: {:?} | Page {}/{}", nav.current(), page + 1, pages);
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
                let old = nav.clone();
                let change = if command == "u" {
                    nav.up()
                } else if let Some(entry) = command.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).and_then(|n| listing.entries.get(n)) {
                    nav.enter(entry)
                } else {
                    Err(io::Error::new(io::ErrorKind::InvalidInput, "Unknown command or folder number"))
                };
                match change.and_then(|_| nav.listing()) {
                    Ok(v) => { listing = v; page = 0; },
                    Err(e) => { nav = old; eprintln!("Navigation failed: {e}"); }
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
    #[test]
    fn json_escapes_names() {
        assert_eq!(json_string("a\"\\\n"), "\"a\\\"\\\\\\u000a\"");
    }
}
