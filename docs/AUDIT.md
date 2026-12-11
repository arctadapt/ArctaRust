# Initial audit — upstream v0.8.1

Scope: selected installer sources, manifest and build/release scripts, not a complete audit. No claim of malware or guaranteed safety.

| Component | Decision |
|---|---|
| Legacy installer and payload | Excluded |
| Search service modifications | Excluded |
| Task Manager interception | Excluded |
| Explorer replacement | Excluded |
| Topbar startup/profile changes | Excluded |
| Debloat/purge | Excluded |
| SYSTEM updater | Excluded |

Release gates: review every imported component and license, pin CI actions, run tests and dependency audit, test in clean Windows VM with Defender enabled, verify no unexpected writes/network/persistence, review build provenance. Original source and licenses remain in fork history. New CLI has no upstream code imported.
