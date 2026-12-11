# ArctaRust — security-first prototype

An independent Rust prototype inspired by [WinRust](https://github.com/Lemxy/WinRust). This branch deliberately excludes the upstream installer, plugin binaries and system modification code. The upstream history and original licenses remain preserved.

## Phase 01
- Read-only file-name search and logical disk-size summary within a selected directory.
- Bounded traversal; best-effort skip of symbolic links and Windows reparse points.
- No runtime dependencies, network, registry edits, administrator requirement, scheduled tasks or automatic updates.

## Development
Use a normal user account in a clean development VM. Requires Rust 1.85+.
```
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo build --locked
```
This is an experimental CLI, not an installer or a shell replacement. Do not override antivirus warnings. No release is approved.

Limits: 50,000 entries, depth 32, 100 matches. Logical sizes can count hard links twice. Link checks are not a sandbox and cannot guarantee safety against concurrent path changes. See docs/AUDIT.md.

## Workspace preview (phase 08)

The settings window is the central launcher for Explorer, Monitor and Dock. Modules remain separate WPF preview windows. Shared saved theme and accent preferences are applied when windows reopen; no Windows theme changes. Explorer now supports recursive name search in the selected root with a fixed local Rust backend and JSON snapshots, cancellation, result caps, and a return to folder browsing via Refresh. Build all Rust binaries before testing. The advanced filters remain CLI-only.

See docs/EXPLORER.md, docs/SEARCH.md, docs/MONITOR.md, docs/DOCK.md and docs/SETTINGS.md. This remains an unreleased prototype; interactive Windows validation, dependency/security review and native GUI migration are still outstanding. Do not bypass security warnings or script policy.
