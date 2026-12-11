# System Monitor — Windows preview

Run only from a reviewed checkout in a Windows development VM as a standard user. No installation, persistence, network transmission, process control or elevation. If execution policy blocks a script, leave it unchanged.

```powershell
powershell.exe -NoProfile -File .\scripts\monitor-snapshot.ps1
powershell.exe -NoProfile -STA -File .\scripts\monitor-gui.ps1
```

The preview uses local CIM performance counters, not a Rust native monitoring backend. It samples CPU, physical memory, uptime, disk and network throughput, the busiest reported GPU engine (not total GPU utilization), and up to 100 processes ranked by working set. Process CPU is normalized by logical processor count, and working set is not unique/private RAM. Network sums may include virtual adapters and duplicate traffic. Unavailable counters are shown as N/A. No process command lines or file contents collected. No metrics stored to disk. The GUI keeps at most 60 CPU/memory samples in RAM, uses one asynchronous snapshot at a time, and waits three seconds after each completion. Pause prevents new samples but an active sample may finish. CIM timeouts are best effort and shutdown may block while a query is stopping. No Windows interactive test has been completed. The WPF frontend is temporary; native Rust backend and UI, real-hardware GPU validation, and security QA are release gates.
