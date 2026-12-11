# ArctaRust native desktop candidate

Experimental single-window Rust UI in a separate Cargo package. It uses the existing safe Rust Workspace directly; the current WPF QA package and Rust 1.85 core remain unchanged. Candidate versions are eframe 0.38.0 (glow renderer, default fonts only) and sysinfo 0.40.5 (system feature only), both requiring Rust 1.95. The UI has Explorer, Search, CPU/RAM/uptime monitoring, and in-memory preferences; Dock is a placeholder. No shell replacement, installer, process control or privilege changes. The telemetry provider does not collect process lists, GPU, disk or network metrics yet. Preference disk loading/saving, native dock and full design/accessibility work are pending.

CI resolves an experimental dependency graph and type-checks it on a hosted Windows runner without publishing an executable. The generated desktop lockfile is not yet committed. This is not an approved dependency set: review the resolved graph, advisories, licenses, build scripts and native dependencies, commit the lockfile, and require locked builds before distribution. The core's forbid(unsafe_code) does not apply to dependency internals. Do not run on a personal machine until the reviewed Windows QA and security gates pass. No security guarantee is implied by selecting recent crate versions.

References: https://docs.rs/eframe/0.38.0/eframe/ ; https://docs.rs/sysinfo/0.40.5/sysinfo/ .

## Phase 11D

The initial candidate CI resolved dependencies but failed with two sysinfo API type mismatches: System::new and System::uptime are fallible. The provider now initializes lazily, propagates initialization failures without panicking, and represents unavailable uptime as None. Process telemetry requests CPU and memory refreshes, normalizes CPU by logical CPU count, and displays at most 100 entries ranked by memory. CPU readings require a prior refresh; unavailable readings remain N/A. No process termination or priority controls, command-line display, or persistent telemetry is included. The process listing is a candidate implementation; compilation and Windows runtime results still require verification. The desktop lockfile, dependency audit, disk/network/GPU metrics, and preference persistence remain outstanding.

## Phase 11E

Native candidate CI passed at 1afba87. Disk and network throughput now use cumulative local counters divided by measured elapsed time. First samples, counter resets, changed device sets, and missing counters yield N/A. Disk aggregation deduplicates reported volume serials, excludes missing IDs and all-zero cumulative counters, and is not a physical disk benchmark. Network totals can include virtual interfaces and duplicated traffic. GPU remains unavailable. The new sysinfo disk/network features expand the candidate dependency graph; compile/runtime and dependency review remain pending. CI now includes native unit tests, not just cargo check. See https://docs.rs/sysinfo/latest/sysinfo/struct.Disks.html and https://docs.rs/sysinfo/latest/sysinfo/struct.Networks.html.

## Phase 11F

The candidate uses a pinned serde_json parser (1.0.157) to read at most 8 KiB of typed preferences from LocalApplicationData/ArctaRust/native-preferences.json. The file is deliberately separate from the WPF preferences. Save is explicit and stages a new file before replacement. Ancestor/reparse checks are best effort, not a filesystem sandbox; concurrent edits can race, last writer wins, and synchronous storage can block. Invalid or missing values use defaults; malformed JSON is reported and defaults are loaded. Tests use an isolated fixture for replacement and invalid input. The monitor renderer is separated from application state. GPU and floating dock remain pending. The candidate lockfile, dependency review, CI and runtime validation are required before any release.

## Phase 11G

Shared theme tokens now apply the chosen accent and spacing to the egui UI. The optional companion viewport opens only on explicit request, offers navigation to internal pages, and supports collapse, close, width and workspace-relative top/bottom placement. Dock opacity adjusts panel tint, not OS transparency. It remains an ordinary decorated window, not a system taskbar replacement, and does not register startup or launch external applications. Multi-viewport behavior and accessibility require Windows interactive testing. GPU integration, resolved lockfile review and production gates remain outstanding.

## Phase 11H

Explorer and Search rendering moved into file_views.rs and use egui virtual rows, reducing per-frame widget creation to the visible range. Listing and indexing limits remain unchanged; no benchmark result yet. Monitor draws up to 60 history samples, with gaps for unavailable readings. Candidate CI records the generated Cargo.lock and its checksum for dependency review and preserves a committed lockfile when available. The lockfile has not yet been committed. GPU telemetry, actual interactive Windows tests, signing and dependency audit remain pending.
