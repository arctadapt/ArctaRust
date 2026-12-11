# Explorer prototype

Phase 03 begins with an independent CLI executable, not a replacement for Windows Explorer. From the security-first branch in a development VM:

```powershell
cargo test --locked
cargo run --locked --bin arcta-explorer -- "$HOME\Documents"
```

Select a directory number, `n` / `p` to page, `u` to move up within the selected root, `r` to refresh, or `q` to quit. Existing search and disk commands now require `--bin arctarust` with cargo run.

The explorer reads names, file types and logical sizes, sorts directories first and caps each listing at 5,000 entries, 25 per page. It skips navigation into symbolic links and Windows reparse points and limits depth to 32. It does not open or execute files, write data, change Windows settings, or integrate with the shell. Tests cover metadata, parent navigation and link handling (Unix only for link fixture).

Path checks are best effort, not a security sandbox: concurrent filesystem changes and network paths can still affect behavior. Do not select untrusted or sensitive locations for tests. Native GUI, Windows junction tests, asynchronous I/O, dependency review and Windows VM testing remain pending. No production release or installer is authorized.
