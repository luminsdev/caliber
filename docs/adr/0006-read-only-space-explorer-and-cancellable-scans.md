# ADR-0006: Read-Only Space Explorer and Cancellable Hygiene Scans

## Status

Accepted

## Date

2026-12-30

## Context

[ADR-0002](0002-three-tier-hygiene-and-space-radar.md) introduced Space Radar as a read-only list of large folders. An audit of `v1.1.2` found that the list answers *which* folders are large, but not *why*, and that the scan behind it has structural limits:

1. **No drill-down:** Users must leave Caliber to see what is inside a large folder.
2. **No progress or cancellation:** A scan is one blocking call that returns everything at the end. A cache-only scan took 17.6 s on a development laptop. Because the scan holds `op_gate` for reading, `HygieneModule::stop()` waits for it to finish.
3. **Understated sizes:** Radar stops counting a folder at 150,000 entries. A real pnpm folder contained about 243,000.
4. **Overstated reclaimable space:** The uv cache is in the `Safe` tier and pnpm-managed `node_modules` count in full, although both share file data through NTFS hard links. ADR-0002 already removed the pnpm store from cleaning for this reason.
5. **Silent gaps:** Skipped and access-denied locations are not reported.

Three separate directory walkers and two copies of the same parallel helper implement this behavior today, so each fix would otherwise be repeated.

## Decision Drivers

- **Zero accidental data loss:** Exploring disk usage must not widen what Caliber can delete.
- **Honest accounting:** Report what was measured, what was not, and what deletion would really free.
- **Responsive control:** Users and module shutdown can stop a scan promptly.
- **Bounded resources:** Stay Standard User, on demand, and within the 50 MB Rust working-set budget.
- **Accessibility:** Results work with a keyboard, a screen reader, and a `720px` window.

## Considered Options

### Option 1: Keep the Flat Radar List and Fix Its Defects

- **Pros:** Smallest change; no new IPC surface.
- **Cons:** Still cannot explain why a folder is large, which is the main reason to open the feature.

### Option 2: Scoped Read-Only Explorer on One Cancellable Walker (Selected)

- **Pros:** Answers *why* a folder is large, removes duplicated walkers, and gives every scan the same cancellation, progress, and accounting rules.
- **Cons:** Adds IPC commands, a progress event, and an in-memory directory summary that must stay bounded.

### Option 3: Full-Drive Analyzer With a Treemap

- **Pros:** Complete picture of a drive in a familiar visual form.
- **Cons:** Requires elevation or a slow walk full of access-denied results, which [ROADMAP](../ROADMAP.md) permanently rejects. Treemaps are hard to use by keyboard, by screen reader, and in narrow windows.

### Option 4: Explorer With Deletion

- **Pros:** Users could act without leaving Caliber.
- **Cons:** Breaks the allowlist-only deletion rule from ADR-0002 by exposing arbitrary folders to removal.

## Decision

Adopt **Option 2**. Hygiene is organized into three tabs:

- **Clean Up:** `Safe` and `Review` caches and project artifacts. The only tab that can delete.
- **Space:** Fixed-drive capacity, Space Radar, and a folder explorer. Strictly read-only.
- **Startup:** The existing Startup Manager.

The following rules apply:

1. **Read-only explorer:** Users can open a Radar result or explicitly pick a local folder, then navigate by size. Available actions are *Open in Explorer* and *Copy path*. No backend delete path accepts explorer results.
2. **Refused roots:** Drive roots, network paths, reparse points, Windows, and Program Files are refused. Automatic Radar scans still skip personal folders. An explicit pick may open them because the user chose that folder and nothing is modified.
3. **One walker:** Cache, artifact, Radar, and explorer measurement share one walker with bounded workers and the existing reparse and cloud-placeholder rules.
4. **Cancellation:** Every scan checks a cancellation token per directory. `stop()` cancels the active scan before it waits for `op_gate`. Canceled results are marked incomplete.
5. **Progress:** A throttled typed event reports progress and finished rows. The command result remains authoritative because a suspended WebView can miss events.
6. **Shared storage:** uv and Bun move from `Safe` to tool-managed guidance (`uv cache prune`, `bun pm cache rm`). pnpm-managed `node_modules` and project-local `.pnpm-store` folders are labeled as shared and excluded from reclaimable totals. Detection uses folder markers instead of opening every file.
7. **Visible gaps:** Reports list skipped, access-denied, and capped locations.
8. **Growth since the last scan:** One small local snapshot is written when a user-started scan completes. There is no background scanning.

This extends ADR-0002. Its three-tier trust model and deletion rules remain in force.

## Rationale

Option 2 solves the main usability gap without weakening the deletion boundary that makes Hygiene trustworthy. Ranked rows with proportional bars provide the comparison that matters while remaining accessible.

The shared walker is justified by consistent behavior, not by speed. With a warm file cache, a shared directory queue took 4.2–4.5 s and per-folder workers took 5.5 s over the same 725,000 entries. Cold-cache results were not compared. Early results and cancellation therefore matter more than further parallelism.

## Consequences

### Positive

- Users can find the cause of disk growth inside Caliber.
- Disabling Hygiene or quitting no longer waits for a long scan.
- Reclaimable totals exclude known hard-linked storage.

### Negative

- Users who cleaned the uv or Bun cache with one click must run `uv cache prune` or `bun pm cache rm` instead.
- Reported reclaimable totals drop for uv, Bun, and pnpm users.
- New IPC commands and events increase the contract surface.

### Risks & Mitigations

- **Risk:** Large directory trees exceed the memory budget.
  - **Mitigation:** Keep directory totals and only the largest files per folder, cap the number of retained directories, and release the data when the explorer closes or the module stops. If measurement still exceeds the budget, measure one level at a time.
- **Risk:** Removing the 150,000-entry limit makes scans unbounded.
  - **Mitigation:** Keep a higher safety cap, report when it is reached, and allow cancellation at any time.
- **Risk:** Consolidating walkers changes existing totals or safety behavior.
  - **Mitigation:** Compare old and new results on shared fixtures before removing the old walkers. Clean validators stay separate and unchanged.

## Security, Privilege & Reversibility

- **Privilege impact:** Standard User only. No elevation, kernel driver, raw MFT access, or external process.
- **Data/system mutation impact:** Space is read-only except for Caliber's own scan snapshot under `%APPDATA%\Caliber\`. Clean Up keeps its preview, path validation, Recycle Bin default, and `AuditLog` entry.
- **Reversibility:** High. The explorer and snapshot can be removed without affecting user files or cleanup behavior.

## Implementation Notes

- Explorer and reveal requests use a dedicated read-only path validator. Do not relax `path_guard` clean validators.
- Test cancellation, module stop during a scan, access-denied folders, reparse points, refused roots, and capped results with `tempfile::TempDir`.
- Verify that a scan completes correctly when the main window is minimized and restored.
- Bun's install cache also uses hard links by default on Windows (confirmed in its documentation and by sampling link counts).

## Related Decisions

- [ADR-0002: Three-Tier Hygiene Trust Model & Read-Only Space Radar](0002-three-tier-hygiene-and-space-radar.md)
- [ADR-0004: Post-v1.0 Causal Workbench Evolution](0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md)
- [docs/ROADMAP.md](../ROADMAP.md)
