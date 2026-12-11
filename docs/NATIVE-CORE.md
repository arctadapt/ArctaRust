# Native desktop migration — core foundation

Explorer and Search now expose reusable Rust library modules, with the existing CLI and JSON protocol acting as adapters. Workspace owns the selected root, directory listing, page selection and one cancellable search worker. Search results are bounded to 200; a root cannot be changed while the worker is active. Polling only joins completed work. Directory listing is still synchronous; cancellation is cooperative and dropping a workspace does not wait for blocked filesystem I/O. No GUI framework has been introduced, and existing WPF previews remain the actual user interface. Monitor, Dock and preferences still use Windows PowerShell.

Next: choose and audit a native Rust GUI dependency set, pin versions and commit the resolved Cargo.lock; separate Windows telemetry and preferences from the UI; make directory navigation asynchronous; implement and test one window. Do not introduce unsafe code or privileged operations into the core. Validate CI and Windows interactive QA before packaging any new frontend. No production approval.

## Phase 11B

Workspace adds asynchronous root selection and folder navigation with one worker at a time. Cancellation discards pending navigation results; a blocked OS filesystem call cannot be interrupted and still occupies the worker. Synchronous methods remain for existing adapters. Preferences now have a typed Rust model, validated ranges, reset, and JSON output compatible with the WPF schema. Loading/saving JSON in Rust, native telemetry, native GUI and WPF migration are pending; no new dependency was introduced.
