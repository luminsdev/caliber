# Architecture Decision Records

This directory tracks significant architectural decisions for **Caliber**.

## Index

| ADR | Title | Status | Date |
| :--- | :--- | :--- | :--- |
| [0001](0001-modular-workbench-architecture.md) | Rebrand and Rebuild as a Modular Windows System Workbench | Accepted | 2026-12-07 |
| [0002](0002-three-tier-hygiene-and-space-radar.md) | Three-Tier Hygiene Trust Model & Read-Only Space Radar | Accepted | 2026-12-08 |
| [0003](0003-native-rust-monitor-and-fps-containment.md) | Native Rust Monitor & FPS Engine with Win32 Job Object Containment | Accepted | 2026-12-09 |
| [0004](0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md) | Post-v1.0 Causal Workbench Evolution, Zero-Write Flight Recorder & Non-Destructive Controls | Accepted | 2026-12-10 |
| [0005](0005-verified-in-app-update-installer.md) | Verified Manual In-App Update Installer over Native WinHTTP and Minisign | Accepted | 2026-12-20 |
| [0006](0006-read-only-space-explorer-and-cancellable-scans.md) | Read-Only Space Explorer and Cancellable Hygiene Scans | Accepted | 2026-12-30 |

## Creating a New ADR

1. Copy [template.md](template.md) to `NNNN-short-kebab-title.md`.
2. Fill in context, drivers, balanced options, decision, consequences, and security/reversibility notes.
3. Review before implementing irreversible structural changes.
4. Update the index table above when the status changes.

## Status Lifecycle

- **Proposed**: Under review before implementation.
- **Accepted**: Approved and active.
- **Deprecated**: No longer applicable without a direct replacement.
- **Superseded**: Replaced by a newer ADR (link the superseding ADR).
- **Rejected**: Considered and declined (kept as historical context).
