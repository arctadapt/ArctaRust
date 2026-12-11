# Security hardening and release gates

Phase 09 review is partial and not a security certification. The security-first branch is an independent prototype; upstream main remains unchanged. No upstream executable is distributed.

## Implemented checks
- Rust library forbids unsafe code; all three filesystem tools use common root and ancestor checks, reject parent traversal and reparse points, and reject explicit UNC/device prefixes on Windows.
- Snapshot protocol uses bounded UTF-8 input (path 128 KiB; search query 1 KiB). Invalid or incomplete input is rejected.
- GUI starts fixed local binaries/scripts, not user-provided commands; only its own read-only worker may be cancelled. Preferences are typed JSON and scoped to the current user.
- Cargo manifest has no external runtime dependencies; CI uses a pinned checkout action and locked Rust build.
- CI regression checks include UTF-8 process protocol, path handling, preferences and local monitor snapshot. Results must be verified at the exact release commit.

## Residual risks / blockers
- Path checks are best effort, not a sandbox. Concurrent rename/reparse races, drive-letter network mappings, removable devices and resource exhaustion remain possible. Windows junction tests and filesystem race review are pending.
- WPF scripts use built-in Windows APIs; syntax checks are not equivalent to interactive behavior validation. Review module launch paths, preference replacement, Unicode names, cancellation and accessibility in a clean standard-user Windows VM.
- Verify no unexpected writes, network requests, services, registry changes or startup persistence; measure CPU/memory with representative datasets and real GPU hardware. Run Microsoft Defender with protection enabled and investigate every detection without exclusions or bypasses.
- Native GUI migration, single-window integration, signing/provenance, reproducible packaging and manual QA are incomplete. Do not publish installers or declare production-ready before these gates pass. No guarantee of zero vulnerabilities or antivirus false positives.
