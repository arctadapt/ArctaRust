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
