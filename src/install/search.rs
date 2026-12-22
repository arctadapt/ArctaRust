//! rust-search: NTFS search service + Alt+Space launcher; disables Windows Search (reversibly).
use crate::*;

/// Where launchers before the change journal kept the originals; turned into the journal's first lines, then deleted.
pub(crate) const STATE: &str = r"HKLM\SOFTWARE\plugin-launcher\rust-search";
pub(crate) const SB_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Search";

pub(crate) const SH_KEY: &str = r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\SearchHost.exe";

pub(crate) fn prog_dir() -> PathBuf {
    program_files().join("rs-search")
}

/// What this plugin changed in the system (journal.rs). An install by an older launcher is read from STATE: the Windows
/// defaults where it saved nothing.
pub(crate) fn journal() -> Result<Journal, String> {
    let j = Journal::open("rust-search", || {
        if run("reg", &["query", STATE]).is_err() && !prog_dir().join("rs.exe").is_file() {
            return vec![]; // never installed
        }
        let ws = svc_mode(reg_dword(STATE, "WSearchStart"), reg_dword(STATE, "WSearchDelayed")).unwrap_or("delayed-auto");
        let sb = reg_dword(STATE, "SearchboxMode").unwrap_or(2);
        vec![
            Entry::Svc { name: "WSearch".into(), mode: ws.into() },
            Entry::Reg { key: SH_KEY.into(), name: "Debugger".into(), old: None },
            Entry::Reg { key: SB_KEY.into(), name: "SearchboxTaskbarMode".into(), old: Some(("REG_DWORD".into(), sb.to_string())) },
        ]
    })?;
    let _ = run("reg", &["delete", STATE, "/f"]);
    Ok(j)
}

/// Stripped Windows builds (LTSC ISOs run through a debloater) have no WSearch service: nothing to switch off, not an error.
pub(crate) fn has_wsearch() -> bool {
    run("sc.exe", &["query", "WSearch"]).is_ok()
}

pub(crate) fn install() -> Result<(), String> {
    // Fail before writing a journal, registering tasks, or changing Windows Search.
    // The inherited privileged index does not enforce per-file access rights.
    Err("Rust Search installation is temporarily disabled pending file-access authorization review.".into())
}

pub(crate) fn uninstall() -> Result<(), String> {
    // Restore Windows Search before removing the launcher. An error leaves the plugin available for a retry.
    journal()?.undo()?;
    let _ = run("taskkill", &["/f", "/im", "rs-launcher.exe"]);
    let _ = run("reg", &["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "rs-launcher", "/f"]);
    let _ = run("schtasks", &["/delete", "/tn", "rs-launcher", "/f"]);
    let k = svc_key("WSearch");
    if svc_mode(reg_dword(&k, "Start"), reg_dword(&k, "DelayedAutostart")).is_some_and(|m| m.ends_with("auto")) {
        let _ = run("sc.exe", &["start", "WSearch"]);
    }
    // run the unpacked copy: an exe cannot delete itself, so the installed one would leave its folder behind
    // Never remove installed files if the service/task uninstaller reports failure.
    with_payload(&["rs.exe"], |src| run(src.join("rs.exe").to_str().unwrap(), &["--uninstall"]))?;
    match fs::remove_dir_all(prog_dir()) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", prog_dir().display())),
    }
}
