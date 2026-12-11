#![forbid(unsafe_code)]
mod scan;
use std::{env, path::Path, process::ExitCode};

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let query = match args.first().and_then(|a| a.to_str()) {
        Some("search") if args.len() == 3 => {
            let q = args[2].to_str().ok_or("Query must be Unicode")?;
            if q.trim().is_empty() { return Err("Query must not be empty".into()); }
            Some(q)
        }
        Some("disk") if args.len() == 2 => None,
        _ => return Err("Usage: arctarust search <folder> <name> | arctarust disk <folder>".into()),
    };
    let r = scan::walk(Path::new(&args[1]), query).map_err(|e| e.to_string())?;
    for p in &r.matches { println!("{:?}", p); }
    println!("Files: {}; logical bytes: {}; entries examined: {}; skipped: {}; matches shown: {}; partial: {}", r.files, r.bytes, r.examined, r.skipped, r.matches.len(), r.partial);
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => { eprintln!("Error: {e}"); ExitCode::FAILURE }
    }
}
