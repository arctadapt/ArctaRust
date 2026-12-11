# Internal portable QA package

Not a production release. The package script builds three Rust executables from a clean committed checkout using Rust 1.85.0 and the Windows x64 MSVC target, runs locked unit tests, and copies an explicit allowlist of local WPF preview scripts, documentation, and licenses into a fresh temporary directory. It generates manifest.json with commit, target, byte sizes and per-file SHA-256, plus a ZIP checksum. It does not install, publish, sign, register startup or modify system security. A checksum verifies file integrity against a trusted manifest, not safety or publisher identity. The package is unsigned.

## Internal QA procedure

Use a disposable Windows x64 development VM, with Microsoft Defender and existing script policies enabled. Review the exact source commit and CI first. Do not proceed if CI fails, a security alert appears, or a script is blocked. Build and package only after review. The package is intended for developer testing, not end-user installation.

Record the following against the exact commit: all Rust tests and Clippy, Windows protocol smoke tests, WPF interactive tests (Explorer, Search, Monitor, Dock, Settings), preferences save/reset, Unicode filenames, junctions, resource usage and unexpected filesystem/network/registry activity. Verify the manifest and ZIP hash via a trusted channel. Scan the resulting files with Defender without exclusions. Investigate any detections. No production approval until all gates are passed, code provenance and signing are established, and the remaining security findings are resolved.

No executable or ZIP has been published by adding this script. Native Rust UI and single-window integration are still incomplete.

## Automated regression checks

CI now builds the internal archive and verifies its checksum, expected commit, metadata, allowed file list and each entry's SHA-256 without extracting or executing entries. It also tests preference creation/replacement and malformed/oversize JSON fallback inside a disposable fixture. The WPF markup check loads bundled XAML and checks named controls for both theme palettes without displaying windows or launching modules. These tests do not exercise UI event handlers, accessibility, real GPU telemetry, or user interaction. The internal archive is not uploaded to Releases. Interactive standard-user Windows VM testing and Defender validation remain mandatory.
