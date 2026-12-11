# ArctaRust Search Engine — prototype

On-demand metadata-only indexing runs in a worker thread. The index exists only in RAM until the process exits. No Windows Search changes, service, scheduled task, network client, file-content reading or persistent cache.

## CLI (development VM)

```powershell
cargo run --locked --bin arcta-search -- "$HOME\Documents" --name report --ext pdf --min-bytes 1024 --max-bytes 10485760
```

Optional `--modified-after` and `--modified-before` take inclusive Unix timestamps in seconds. The output includes relative paths, logical byte sizes, modification timestamps and completion flags. Type `cancel` and Enter to request cancellation; partial results are returned. Caps: 50,000 entries, depth 32, 200 displayed results, cooperative 15-second scan deadline. A blocking filesystem call can exceed the deadline. No hard memory ceiling; path lengths affect memory usage. Link/reparse-point checks are best effort and do not provide a filesystem sandbox against concurrent mutations. Indexing can be stale by the time results are displayed. Use a local, non-sensitive test directory.

Tests cover combined filters, time ranges, invalid ranges, cancellation and Unix symlinks. Windows junction tests and GUI integration are pending. No release or installer is approved.
