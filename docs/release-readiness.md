# ArctaRust next-gen UI — release readiness

**Status: NOT approved for distribution.** This branch is a development candidate. A successful Windows build or unit test run is not a security assessment, hardware compatibility test, or release approval.

## Scope and current decisions

- Native Rust/Win32 GDI remains the default Dock renderer. The optional live GPU presenter is experimental; it is restricted to an explicitly selected opaque horizontal Dock and is intended to recover to GDI on errors. Runtime recovery is not yet verified.
- The native glass material and desktop-independent refraction reference are separate from live desktop refraction. GPU displacement and full-window Genie deformation are not production-qualified.
- Keep the existing shell restoration and security-patch behavior. Do not run an unverified installer on a personal or production machine.
- Both inherited publishing entry points (`scripts/release.ps1` and `scripts/publish.ps1`, including automatic invocations) are intentionally fail-closed stubs. Do not re-enable them or use them to publish ArctaRust. The QA workflow checks their PowerShell syntax and verifies that their only executable statement is the expected unconditional failure. The fork must have its own release identity, destination, version policy and update trust configuration. The upstream automatic update entry points are disabled in the current security patch; this is not a substitute for a secure, maintained fork-specific update path.
- No antivirus scan, code signing verification or interactive Windows hardware validation is implied by the GitHub Actions QA workflow. A separate RustSec job checks the two lockfiles used by the shipped build; its result and advisory warnings require review.

## Private Alpha — feedback-first development

The immediate milestone is a limited, isolated Windows evaluation, not a public release or a daily-driver installation. Pause speculative performance tuning and new visual features until the tester reports actual problems. The production gates below remain in force.

### Minimum entry gates

| Gate | Required evidence | Current evidence |
| --- | --- | --- |
| Exact candidate CI | Windows build, unit tests and both RustSec audits pass | Code revision `7179cd3` passed [run 50252741891](https://github.com/arctadapt/ArctaRust/actions/runs/50252741891); later source changes require a new run |
| Binary review | Candidate archive and executable digests match; independent security scan and alert review | Not recorded |
| Safe test scope | Reviewed non-elevated UI preview with no installation, persistence, service changes, shell replacement or taskbar hiding; alternatively a separately reviewed isolated-system test protocol | Not established |
| Recovery | Disposable Windows environment with restorable snapshot, no personal data, and verified exit/restoration | Not recorded |

Do not describe the inherited installer trial as a non-invasive preview: it uses the elevated launcher, extracts a payload under Program Files, runs topbar and attempts to restore the taskbar afterward. Its crash and restoration behavior is not verified. Existing developer-mode scripts also require source review before use. No installer or preview artifact is approved by this section.

### Preview-only build scope

The topbar alpha-preview-only feature selects a separate entry point into the existing resizable presenter harness. It accepts no arguments (synthetic glass scene) or the plain-rendering option; other arguments fail closed. It does not dispatch normal shell startup, screenshot, restore or flyout modes. The harness draws synthetic tiles, supports hover and GPU-to-GDI fallback, and closes with its own window. This is a narrow rendering diagnostic, not the full interactive Dock, actual desktop refraction, live app launching or system settings. The normal topbar build remains unchanged. CI compile-checks the feature; binary review and isolated runtime verification remain necessary before any preview artifact is approved. Do not overwrite the normal installer payload with a feature-enabled topbar build.

### Evaluation scope after entry gates

- Evaluate the Dock, menus, settings, visual profiles, hover interactions, animations and DPI behavior first. Keep Rust Search installation blocked, upstream updates disabled and Explorer replacement outside the initial evaluation scope.
- Record baseline and preview CPU, RAM, GPU utilization and subjective responsiveness under comparable conditions; include the commit, hardware, visual profile and observed symptoms. Virtual GPU results are not evidence of physical GPU performance.
- Prioritize actual crashes, restoration failures and unresponsive controls, then sustained resource use and animation smoothness. Defer new effects, broad refactors, hardware-wide benchmarks and public packaging unless evidence requires them.
- Stop evaluation if the shell becomes unstable, resource use is excessive, or a security alert occurs. Restore the disposable environment rather than improvising changes on a personal system.

## Release gates (all required for production)

| Gate | Evidence |
| --- | --- |
| Build and unit tests | Successful Windows QA run for the exact candidate commit; workspace and rust-search tests, artifact digest and executable SHA-256 |
| Source review | Independent review of the candidate diff, inherited privileged installer behavior, input hooks, IPC/message validation, update trust, dependency licenses and known vulnerabilities |
| Artifact review | Independent security scan and verification of the exact candidate binary and archive; investigate all alerts before distribution |
| Windows recovery | Controlled disposable Windows 10/11 environment: normal exit, crash recovery, uninstall, Explorer restart, failed initialization, GPU failure, taskbar/work area restoration |
| UI regression | Dock, settings, menu bar, search, Finder, Control Center, Mission Control; keyboard and mouse, DPI, resizing, multiple monitors, fullscreen, light/dark and reduced motion |
| Performance | Equal-duration idle and interactive samples for Performance/Balanced/Aesthetic; compare RAM/private bytes, CPU and handle growth. Physical GPU testing must include GPU usage and frame timing separately. |
| Release identity | Explicit fork destination and reviewed signed release/update policy; no inherited upstream publishing or trust assumptions |
| Approval | Review and approval of the exact commit and artifact before publishing |

## Verification notes

The current QA workflow intentionally labels candidates SECURITY UNVERIFIED, uses locked dependencies for the build and tests, records digests, and retains artifacts only for review. Digests establish byte identity, not authenticity or safety. Hardware smoke tests marked ignored are not executed by the normal unit-test job. The passive sampler in scripts/bench-shell.ps1 does not measure GPU utilization, frame rate, or presentation latency.

## Batch 3B — preliminary source review

- Elevated shortcut creation uses a fixed PowerShell command and passes shortcut path, target and arguments as child-process environment data, rather than interpolating them into script source. Validate literal paths and arguments in a disposable Windows test environment.
- Dependency audit uses pinned cargo-audit 0.23.0 on the workspace and separately built Rust Search lockfiles. The excluded chrome-rs project is not built by the current payload script. Audit findings, licenses, non-Rust payload provenance and dependency trust remain subject to review.
- External payload overrides and upstream update entry points remain disabled. The inherited installer requires administrator privileges; registry changes, service/task ownership, IPC, path permissions and rollback must still receive independent review. Do not infer binary safety from source review or a clean advisory scan.

## Batch 3B — recovery and session review

- A failed full rollback now retains the registered recovery installer rather than running final updater/installer cleanup. A failed journal-file removal now returns an error rather than reporting successful cleanup.
- The fallback shell lookup only considers the current Windows session and prefers the highest-priority recognized shell name. Failure to identify the installer's session stops detection.
- Remaining release blockers: verify session identity and inherited SID handling (including alternate administrator credentials and multiple sessions), journal ACLs and reparse-point protection, distinction between absent registry/service entries and query errors, scheduled-task ownership and privilege, IPC permissions, and reliable retries after a partially removed plugin. The new changes do not prove those gates are satisfied.
- Validate recovery and session behavior in an isolated Windows test environment, including interrupted uninstall, access-denied journal cleanup, and restart after partial rollback. Do not use the unverified installer on a personal or production machine.

## Batch 3B — IPC and service review

- Rust Search named pipes explicitly deny remote clients and use an explicit SYSTEM/Administrators ACL with an optional validated local user SID. This does not establish per-file authorization: the privileged index can contain names from other accounts. Treat confidentiality, client identity, request bounds and stalled-client handling as unresolved release blockers.
- Rust Search uninstall now preserves installed files when the bundled uninstaller returns an error and reports directory cleanup failures. The bundled uninstaller's own error reporting and task/service removal still need verification.
- The inherited topbar highest-privilege logon task and Rust Search SYSTEM boot tasks require a separate least-privilege and task ownership review. Do not expand their privileges or enable the upstream updater. Test task cleanup and restoration in isolated Windows, not on a personal machine.
- New IPC and recovery changes require CI plus local authorized/unauthorized connection tests in a disposable Windows environment. No release approval is implied.

## Batch 3B — dependency findings and privileged search containment

- RustSec run 50115464107 reported RUSTSEC-2026-0620 for curve25519-dalek 4.1.3 in both shipped lockfiles (patched range >=5.1.0), plus yanked-version warnings for pin-project-lite 0.2.18, serde, serde_core and serde_derive 1.0.229. See https://github.com/arctadapt/ArctaRust/actions/runs/50115464107 and https://rustsec.org/advisories/RUSTSEC-2026-0620. These remain release blockers. Review backend applicability, migrate dependent cryptographic crates and regenerate both lockfiles with Cargo; review the resulting diff, build, test signature compatibility and rerun RustSec. Do not suppress the advisory or manually invent lockfile checksums.
- New Rust Search installs and updates are temporarily blocked before installer side effects; fresh default selections omit Rust Search. Direct privileged service startup and installation commands in the new search binary also fail closed. Uninstall remains available; existing installed binaries and tasks are not automatically changed by this source patch.
- This containment is not a functional per-file authorization fix. Restore search functionality only after a reviewed least-privilege architecture and tests proving that results do not expose inaccessible filenames. Validate default selection, rejection without registry/task changes, and uninstall in an isolated Windows environment. The new commit's CI is required before marking implementation verified.

## Batch 3B — dependency migration integration

- Candidate run 50170421062 successfully resolved both lockfiles, built Windows binaries, passed workspace and Rust Search unit tests and passed both RustSec candidate audits. The original lockfile audit in that run failed; it is not evidence against the separately resolved candidate.
- The reviewed migration upgrades ed25519-dalek to 3.0.0 and curve25519-dalek to 5.1.0, updates withdrawn dependencies and retains the Cargo-generated lockfile changes. A separate fixed-signature regression fixture is present in the development branch.
- Integrating the candidate does not certify the installer or approve distribution. Require a fresh build, unit tests and RustSec results for the integrated commit, plus the outstanding security and hardware gates. Remove the temporary migration job after integration; normal locked QA and RustSec checks remain mandatory.

## Batch 3B — installer identity containment

- The elevated launcher clears an inherited target SID before startup. Install, uninstall and rollback now require successful session detection; a failed probe must not redirect per-user removal to the elevated administrator account.
- This deliberately blocks recovery through the ordinary uninstall path when the signed-in session cannot be resolved. A separately reviewed machine-only recovery path is still needed. Shell process identity fallback, multiple-session handling and child-process identity propagation require Windows runtime tests.
- The shortcut builder explicitly converts empty arguments to a string. Test empty arguments, Unicode paths and non-empty literal arguments in isolated Windows.
- Privileged filesystem paths still require trusted Windows folder resolution, ACL and reparse-point validation. No privilege expansion, release or automatic updater activation is authorized by these changes.

## Batch 3B — trusted machine folder resolution

- Resolve Program Files and ProgramData once at startup with the Windows Known Folder API; reject missing, non-local or reparse-point root paths instead of falling back to caller-controlled environment values.
- Normalize those two inherited variables for legacy child code before spawning threads. Windows path-shape tests are included as a non-elevated test target.
- This intentionally rejects redirected roots through junctions or network locations. Existing descendant directories, ACLs, race-resistant file handles and separate plugin processes still require review. Do not interpret root validation as complete filesystem containment.

## December 18 — UI stabilization candidate

Freeze UI feature development at code revision `7179cd366a1d3a55f9a322fa570760c349f3413f` pending [QA run 50252741891](https://github.com/arctadapt/ArctaRust/actions/runs/50252741891). This documentation-only update does not qualify a different artifact or promote the branch. Earlier run 50249165881 failed on the squircle test's comparison syntax; commit 898483f corrected that syntax. The exact code revision passed build, unit tests and both RustSec audits in run 50252741891. Do not substitute earlier passing builds for this candidate.

### UI acceptance matrix

All rows are unverified on interactive Windows. Execute only after the private-alpha entry gates have been met, in an independently reviewed, isolated environment. The synthetic preview cannot validate live shell behavior.

| Area | Acceptance criteria |
| --- | --- |
| Genie restore | The original window does not appear ahead of the final thumbnail frame; one click performs one restore. Cancellation, unsupported thumbnails and disabled motion leave the ordinary restore available. |
| Genie minimize | Native minimize remains functional. Supported DWM content follows the Dock animation; unavailable or protected content is not captured through an alternative route. No lingering overlay after completion. |
| Fullscreen | Menu strip and Dock yield to fullscreen apps, including borderless windows; returning to the desktop restores the intended layout without obscuring input. |
| Dock | Hover magnification and launch movement remain inside visual bounds, hit targets are stable, and moving away clears the animation. |
| Glass | Inspect light/dark palettes, reduced motion, all three visual profiles, text contrast and GPU/GDI fallback. The squircle preview and static glass simulation are not evidence of live desktop refraction. |
| Control Center | Volume and brightness slider positions match their values; tiles, drag reorder, media controls and long labels remain usable. |
| Menu strip | Hover and click regions agree, media island stays inside its own zone, and the active app title remains legible. |
| Display | Check resizing, 100/125/150/200 percent DPI, narrow layouts, monitor changes and top/bottom/side placement. |
| Recovery | No unresponsive overlay, orphaned window, leaked handles or lost native taskbar/work area. Use the separate reviewed recovery protocol; stop on instability. |

### Benchmark acceptance

- Compare the same code revision, hardware, workload, display settings and renderer configuration. Record actual GPU/GDI backend, not just the selected profile. Repeat equal-duration idle and interaction samples; report variation, not a single best run.
- The synthetic presenter benchmark includes CPU time, sampled working set, sampled DXGI memory, update-time percentiles, scheduling lateness, backend update counts and texture upload totals. The scheduling metric is not presentation latency; sampled video memory is not GPU utilization. No measured results are recorded yet.
- The existing passive shell sampler measures process CPU, private memory, working set, handles and threads. Do not sum working sets as unique memory. Compare with a separately reviewed baseline and record any rendering fallback.
- Keep live shell resource measurements separate from synthetic diagnostic results. No performance superiority claim against WacOS is supported until comparable measurements exist.

### Exit decision

The next action after candidate CI is an independent binary/security review and an approved isolated visual test, not a new feature batch. Any new source fix needs its own exact-revision QA run. No production release, installer approval, updater activation or merge to the default branch is implied.


### December 21 — candidate CI evidence

- Exact code revision: `7179cd366a1d3a55f9a322fa570760c349f3413f`; [QA run 50252741891](https://github.com/arctadapt/ArctaRust/actions/runs/50252741891) completed successfully. Windows build, workspace and Rust Search tests, restricted preview compile/build and unsupported-argument rejection all passed.
- The test logs report 422 passed, zero failed and 18 ignored across 23 test-result groups (including 145 passed and 7 ignored in topbar). The restore handoff, fullscreen policy and benchmark scheduling-lateness unit tests passed. Ignored runtime tests remain unexecuted; these results do not establish animation appearance or timing on physical hardware.
- Both shipped lockfile advisory scans passed (124 workspace and 94 Rust Search dependencies). The audit tool bootstrap itself emitted yanked-version warnings for its locked serde family and pin-project-lite. This is distinct from the two shipped lockfile scan results; the audit tool's own dependency trust still requires review.
- The isolated preview artifact metadata identifies artifact ID 17208185907, the exact candidate head SHA and archive SHA-256 `fceb7ef1f5f0c8313ccd8d853f8789a6e71a9855763d63eaa76885cebcad8e1c`. The build log records preview executable SHA-256 `0b273df820fa3e68d1654fb610b0dcf44b7787112ddb835081ba9b6927fb3c62`.
- The build log records installer executable SHA-256 `57e92f085ab3c8381ad88b8660639f0c0cc045b5859b8926a4f2a2465536302e` and installer archive SHA-256 `6aff1dbf64d745f2937327445e326abc35c0af6dabf442571ff0cce1a896b98b`. The installer upload was recorded in CI but was not present in the returned artifact listing at review time. No archive bytes or executable bytes were independently downloaded, hashed, scanned or executed.
- Earlier runs 50252193554 and 50252455248 also completed successfully, but are not substitutes for the exact-revision evidence.
- **Decision:** CI gate satisfied for this code revision only. Binary/security review, environment/recovery approval, live UI tests and measured performance remain open. Do not promote, publish or install this candidate on a personal system. No new feature work is authorized by this evidence update.

## December 21 — restricted preview static artifact review

Scope: preliminary local static inspection (not an independent security certification) of artifact 17208185907 from run 50252741891, code revision `7179cd366a1d3a55f9a322fa570760c349f3413f`. The installer was not downloaded, and neither executable was launched.

| Check | Result |
| --- | --- |
| ZIP download and SHA-256 | Matched CI and artifact metadata: `fceb7ef1f5f0c8313ccd8d853f8789a6e71a9855763d63eaa76885cebcad8e1c` |
| ZIP structure and CRC | Exactly three expected regular entries: 303,616-byte preview executable, checksum sidecar, REVIEW.txt; CRC check returned no errors |
| Executable SHA-256 | Matched CI and sidecar: `0b273df820fa3e68d1654fb610b0dcf44b7787112ddb835081ba9b6927fb3c62` |
| PE format and sections | x86-64 Windows GUI PE32+, seven sections, no writable-executable section and no trailing bytes after section data |
| PE flags | Dynamic base, high-entropy VA and NX compatibility indicated; these flags alone do not establish runtime exploit resistance |
| Signing / elevation manifest | Empty PE certificate directory and no embedded RT_MANIFEST resource (icon and group-icon resources only). No signed publisher identity or explicit asInvoker manifest established; do not treat ordinary startup as verified non-elevated behavior |
| Imported APIs | Windows GUI, graphics/composition and general runtime imports; no direct imports identified for service creation, registry modification, process injection, process launching, shell hooks or network clients. Dynamic library loading, symbol lookup and file APIs are present, so the import table cannot prove absence of behavior |
| Preview entry point | Source review at exact revision: feature-gated entry accepts only default scene or --plain and calls the private presenter harness; normal shell startup and diagnostic benchmark CLI are separate. The harness creates its own window, renders synthetic tiles, contains GPU fallback and closes its own window and timers. This is a source-level reading, not proof of actual runtime behavior |

Hash equality establishes artifact integrity against recorded CI metadata only. The local static inspection did not scan for malware (no antivirus CLI was available), validate signatures with a trusted publisher certificate, exercise dynamic loading, or observe Windows file/registry/network/child-process behavior. No Windows VM was available in this review environment. No installer, preview or release approval follows.

### Required next review evidence

- An independent qualified reviewer must verify exact archive and executable digests, source/build provenance, publisher identity and dependencies, and perform an approved security scan without disclosing the binary to an unapproved third party.
- Establish a non-elevated disposable Windows evaluation environment with a clean snapshot, no personal data or credentials, and reviewed monitoring for file, registry, network and child-process activity. Record exit status and restoration. Do not use a personal system for this candidate.
- Once the applicable review and environment gates are met, document observed synthetic preview rendering, profile changes, resizing, hover animation, GPU-to-GDI fallback and normal window exit. The restricted preview cannot validate live Genie restore, fullscreen shell integration, or actual physical-GPU performance.
- Keep the installer outside this evaluation. An explicit non-elevated manifest and signing policy should be reviewed before distribution; any source/build change creates a new candidate requiring its own CI, hashes and review.

## December 21 — preview-only manifest hardening

The static inspection found no explicit execution-level resource in the earlier preview. A new source candidate adds an isolated preview resource script and manifest declaring `asInvoker` and `uiAccess=false`, while retaining the ordinary topbar resource path and leaving the installer unchanged. CI now extracts resource #1 using the Windows SDK Manifest Tool and checks the exact namespaced execution-level element and attributes before the unsupported-argument smoke test or artifact upload. The manifest does not prevent the preview from inheriting an elevated parent token; only a non-elevated isolated runtime test can establish the observed execution context.

The earlier CI and artifact hashes apply to revision `7179cd3` only. This change requires a fresh exact-revision Windows build, embedded-manifest verification, test and dependency audit, new hashes and separate binary/security review. No signing, distribution, installer approval, feature expansion or runtime approval is implied.

## December 21 — manifest-hardened candidate verification

Exact revision `9361e0944a056b1ef378ad074212af1b7b4db69c` passed [QA run 50784586206](https://github.com/arctadapt/ArctaRust/actions/runs/50784586206). Both jobs completed successfully, including the manifest extraction check before the unsupported-argument smoke test. Logs report 422 tests passed, zero failed, 18 ignored (23 result groups); topbar reports 145 passed and seven ignored. Both shipped dependency lockfile advisory scans passed (124 workspace and 94 separate Rust Search dependencies); warnings about yanked crate versions occurred during the audit-tool bootstrap, not the shipped lockfile scan results.

| Artifact | Archive SHA-256 | Executable SHA-256 |
| --- | --- | --- |
| Restricted preview ID 17431421063 | `41c11b1baf67600f432bea38e50560cc2071e6e63425ea5147d6de031ae04f6f` | `aa499309dc72572e19911cc2c9942add77250078fdf0903d5941be77c043dcb9` |
| Unverified installer ID 17431605791 | `a535a035d51dfc9b457cb84816463daaa737a4da6eed83f1f8b81fc2aab5d916` | `3766d52dd3e956c1224a3ae5e3b523f518a15a80098c9d5a5a33b003abf6a64c` |

Local static inspection downloaded both exact artifacts, matched archive and executable hashes with CI and checksum sidecars, and verified ZIP contents and CRCs. The preview contains the three expected files (304,128-byte executable, checksum sidecar, review note identifying the exact revision); the installer contains the two expected files (12,833,792-byte executable and checksum sidecar). Both binaries are x86-64 PE32+, have no writable-executable PE sections, and have empty PE certificate directories (no embedded signing certificate). The preview has no unmapped trailing bytes. 

The preview resource directory now contains exactly one manifest (RT_MANIFEST type 24, ID 1, language 1033). XML inspection independently confirmed `asInvoker` and `uiAccess=false`. The installer still declares `requireAdministrator` and `uiAccess=false`; it is not a non-elevated test vehicle. The manifest and artifact verification do not establish process-token behavior, binary authenticity, malware absence or safe runtime behavior.

**Decision:** exact-revision CI and static hash/manifest verification passed. No executable was launched in this local inspection; no antivirus results, independent security assessment, approved disposable Windows environment or physical GPU testing have been recorded. The installer remains blocked from distribution. The remaining next gate is independent security review and an approved isolated Windows runtime evaluation of the restricted preview, not another visual feature batch. Any further build-related source change requires new exact-revision results.

## Known open items

- The legacy publishing stubs are isolated; the new CI guard must pass on the exact candidate commit. A separate fork-specific pipeline, installer identity and trust policy still need review. No publishing or updater activation is authorized.

- Physical Windows GPU compatibility, transparency and device-loss recovery.
- Verify watchdog restoration after the restart budget is exhausted, and that failed uninstall restoration retains recovery files. These source changes are not a substitute for interactive recovery tests.
- Live desktop refraction and real-window Genie deformation are not finalized.
- The inherited installer and privileged shell integration require independent audit. The presence of signed-manifest code does not certify this fork.
- A fork-specific release workflow and signed update policy have not been approved.

Do not mark any gate complete without recorded evidence for the exact candidate revision. No release or default branch promotion is performed by this document.
