# Controlled renderer benchmark (developer diagnostic)

This opt-in diagnostic exercises the isolated presenter harness with its Performance, Balanced, and Aesthetic profiles. It does **not** start the shell, replace the taskbar, or exercise the full live translucent Dock. The restricted alpha-preview executable continues to reject unsupported arguments. Only use an independently reviewed, locally built normal topbar executable; CI artifacts remain security-unverified.

From PowerShell, using a reviewed normal build and a new output directory:

```powershell
$report = New-Item -ItemType Directory -Path ("benchmark-" + (Get-Date -Format "yyyyMMdd-HHmmss"))
foreach ($profile in "Performance","Balanced","Aesthetic") {
    $csv = Join-Path $report.FullName "$profile.csv"
    $p = Start-Process -FilePath ".\topbar.exe" -ArgumentList "--gpu-benchmark $profile `"$csv`"" -Wait -PassThru
    if ($p.ExitCode -ne 0) { throw "Benchmark failed: $profile (exit $($p.ExitCode))" }
}
Get-ChildItem $report.FullName -Filter *.csv | ForEach-Object { Import-Csv $_.FullName } | Format-Table profile,scenario,backend,mean_update_us,p95_update_us,process_cpu_us,sampled_peak_working_set_bytes,upload_bytes
```

Each profile runs in a fresh process to avoid carrying a previous device or working set into the comparison. The diagnostic creates one private 900 x 220 pixel window, warms it up for 30 calls, then submits two sequences of 120 update calls at a nominal 60 Hz. The first holds the scene unchanged (forced steady checks, not natural idle activity); the second moves a synthetic hover target between six tiles. Each run takes approximately 4.5 seconds; slower machines may take longer. Use the same Windows settings, adapter, power mode, and background workload; run multiple rounds and compare medians. Output files are never overwritten. An empty or partial file means the run did not successfully finish; check the exit code.

- `backend`: GDI, hardware GPU, or GDI-fallback. Do not compare a fallback row as GPU.
- Update timing is CPU-side duration including animation, renderer work and submission, not GPU execution or actual display latency. The count above the nominal update budget is not a dropped-frame count.
- Process CPU time (kernel + user) is in microseconds, not a CPU percentage. Divide by elapsed microseconds for utilization relative to one logical core. This includes diagnostic overhead; DWM's process CPU is excluded.
- RAM is sampled process working-set bytes (not total system commit). GPU memory is sampled DXGI per-process local/nonlocal usage on adapter node 0, not GPU utilization or DWM-wide memory. Blank means unavailable; on a fallback row previously sampled memory may still be present.
- Upload bytes, full/partial/skipped uploads, raster rebuilds and cache hits are harness counters. GDI rows have no GPU upload accounting.

These synthetic results do not substitute for a live-shell benchmark, ETW/GPU execution profiling, or a security review. No telemetry is sent.
