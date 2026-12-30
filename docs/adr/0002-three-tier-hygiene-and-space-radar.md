# ADR-0002: Three-Tier Hygiene Trust Model & Read-Only Space Radar

## Status

Accepted

## Date

2026-12-08

## Context

Caliber's initial Milestone 2 Cache Cleaner shipped a hardened deletion safety engine (`path_guard`, symlink/junction blocking, Recycle Bin default, `AuditLog`) covering 9 hardcoded cache folders and 2 stale project artifact types (`node_modules`, `target`).

Daily Windows developer usage revealed four structural gaps that cannot be fixed by simply appending more folders to a flat deletion list:

1. **Hard-linked stores behave differently from ordinary caches:** Deleting `%LOCALAPPDATA%\pnpm\store` directly via the Recycle Bin does not free NTFS blocks still hard-linked into active `node_modules`, inflates reported reclaimable bytes, destroys offline deduplication, and pushes tens of thousands of small files through the Windows Shell.
2. **Flat lists hide rebuild cost:** Users need a clear boundary between zero-cost instant cleanup (old `%TEMP%`, `.vsix` installers, HTTP caches) and system-safe items that carry meaningful rebuild/redownload cost (GPU shaders, `.nuget\packages`, Playwright browsers, AI model caches, project `target/`).
3. **Static allowlists miss unexpected disk bloat:** Real machines accumulate gigabytes in unpredictable user-owned directories (old tool backups in `.config`, unfamiliar apps in `AppData`, large installers in `Downloads`, Docker/WSL `.vhdx` disks). However, exposing arbitrary discovered directories to automated deletion would violate Caliber's allowlist-only safety invariant.
4. **Recycle Bin opacity:** Cleaning multi-gigabyte build folders into the Recycle Bin leaves system drive free space unchanged until the Recycle Bin is emptied, which looks broken unless Recycle Bin occupancy is visible alongside drive capacity.

## Decision Drivers

- **Zero accidental data loss:** Preserve strict allowlist-only deletion, canonical path validation, reparse-point rejection, and Recycle Bin default.
- **Honest disk accounting:** Never inflate reclaimable totals with read-only discoveries, hard-linked stores, or sparse/cloud placeholder logical sizes.
- **Standard User & zero subprocess fragility:** Keep 100% Standard User execution without bundling kernel drivers or executing fragile third-party shell CLIs (`pnpm`, `docker`, `wsl`) inside the desktop host.
- **Bounded performance & zero-cost idle:** All scans remain strictly on-demand, parallelized with hard depth/entry caps, and zero background threads when idle or disabled.

## Considered Options

### Option 1: Expand Curated Allowlist Only (2-Tier Safe / Review)

Keep a strictly curated list of ~25 allowlisted targets separated into `Safe` and `Review`, plus expanded project artifacts.

- **Pros:** Minimal scope, fast scans (~1s), 100% allowlist-bound.
- **Cons:** Blind to unexpected heavy folders, old backups, large downloads, and Docker/WSL disks; users still need ad-hoc scripts to investigate why drive `C:` is full.

### Option 2: Three-Tier Trust Model with Strictly Read-Only Space Radar (Selected)

Adopt a three-layer architecture inside `modules/hygiene`:
1. **Tier 1 (`Safe`):** Zero-risk, fast-rebuilding allowlisted caches (with `%TEMP%` 24h age guard and pure-cache-only IDE/browser paths) eligible for one-click selection.
2. **Tier 2 (`Review`):** Allowlisted heavy rebuildable caches and manifest-verified project artifacts under user-configured roots; never auto-selected.
3. **Tier 3 (`Space Radar` — Strictly Read-Only):** Tool-managed stores (`pnpm` global store, Docker/WSL `.vhdx`) and bounded, denylist-filtered discovery of heavy user-owned folders/installers deduplicated against Tiers 1–2. Exposes *Open in Explorer* and *Copy recommended CLI command* only, with **zero deletion code path in the backend**.
4. **Drive & Recycle Bin Telemetry:** Lightweight `GetDiskFreeSpaceExW` + `SHQueryRecycleBinW` overview strip loaded on demand.

- **Pros:** Delivers both safe 1-click daily maintenance and full unexpected-bloat discovery while strengthening deletion safety (removing raw `pnpm\store` deletion). Zero subprocess execution surface.
- **Cons:** Introduces `AppConfig` schema `v3 -> v4` migration and a bounded read-only radar walker requiring careful denylist and deduplication tests.

### Option 3: Full-Drive `C:\` Disk Tree Analyzer

Walk the entire `C:\` drive recursively to render a WizTree-style drive breakdown.

- **Pros:** Covers non-profile directories (`C:\Games`, `C:\Program Files`, `C:\Windows`).
- **Cons:** Slow under Standard User (no privileged MFT access), flooded by `Access Denied` errors in system roots, and duplicates the dedicated v1.2 disk tree analyzer roadmap item in `PRODUCT.md`.

## Decision

Adopt **Option 2: Three-Tier Trust Model with Strictly Read-Only Space Radar**, remove `%LOCALAPPDATA%\pnpm\store` from the direct-deletion allowlist in favor of Tier 3 Tool-Managed guidance (`pnpm store prune`), and bump `AppConfig` to schema version `4`.

## Rationale

Option 2 achieves the highest real-world reliability without compromising Caliber's safety contract:

1. **Safety is enforced structurally, not just in UI copy:** `clean_hygiene_caches` physically cannot accept Space Radar paths or `"pnpm_store"`. Even a buggy frontend call is rejected with `ErrorCode::PathNotAllowed`.
2. **Honest numbers build trust:** Physical size-on-disk (`GetCompressedFileSizeW`) for sparse/VHDX files, deduplication against Tiers 1–2, `%TEMP%` age-guard parity between scan and clean, and live Recycle Bin visibility eliminate phantom or misleading gigabyte counts.
3. **Zero external CLI coupling:** Copying canonical commands (`pnpm store prune`, `docker system prune`, `wsl --shutdown`) respects each tool's native invariants without introducing `PATH`/shell-injection/hanging-subprocess risks into Caliber.

## Consequences

### Positive

- Users can safely run one-click *Select All Safe* maintenance while keeping high-rebuild caches and project artifacts under deliberate review.
- Unexpected disk hogs in `AppData`, dotfiles (`.config`, `.cache`), `Downloads`, and Docker/WSL surface immediately without custom scripts.
- Existing `v1`–`v3` `config.json` files migrate forward automatically and atomically to `v4`.

### Negative

- `clean pnpm` in the Command Palette changes from targeting a deletable cache ID to opening Hygiene Space Radar inspection.
- Adds `Win32_Storage_FileSystem` to the `windows` crate feature list in `src-tauri/Cargo.toml` (same crate, zero new external dependencies).

### Risks & Mitigations

- **Risk:** Space Radar scans slow down on massive user directories or report OneDrive cloud placeholders as local disk usage.
  - **Mitigation:** Space Radar enforces its own scoped denylist (skipping `Programs`, `Packages`, and `Microsoft` in AppData, and subtree-blocking `OneDrive`, `Pictures`, `Videos`, and `Music` — plus exact `Documents`/`Desktop` — in custom radar roots without restricting `project_scan_roots`), skips reparse/offline/cloud-recall attributes, measures physical size on disk (`GetCompressedFileSizeW`) for sparse/compressed/`.vhdx` files, bounds depth (`16`) and entry budgets (`150,000` per candidate / `300,000` per container with `truncated` indicator), and provides an inline toggle to disable Space Radar for instant curated-only scans.
- **Risk:** Browser or IDE cache cleanup collides with open applications.
  - **Mitigation:** Allowlist strictly pure cache subdirs (`CachedExtensionVSIXs`, `CachedData`, `Cache\Cache_Data`, `Code Cache`, `GPUCache`) completely separate from session/settings stores, and skip locked files gracefully.

## Security, Privilege & Reversibility

- **Privilege impact:** Standard User only (`GetDiskFreeSpaceExW`, `SHQueryRecycleBinW`, `GetCompressedFileSizeW`, `SHOpenFolderAndSelectItems`, `ShellExecuteW`). Zero UAC prompts and zero kernel drivers.
- **Data/system mutation impact:** Tiers 1–2 remain previewed, path-guarded, Recycle-Bin-first, and logged in `AuditLog`. Tier 3 Space Radar and Drive/Recycle Bin telemetry are strictly read-only.
- **Reversibility:** High — all changes are isolated inside `modules/hygiene`, `core/platform/hygiene.rs`, and `HygieneConfig` (`v4` additive fields).

## Implementation Notes

- Implementation lives in `src-tauri/src/modules/hygiene/`, `src-tauri/src/core/platform/hygiene.rs`, and `src/modules/hygiene/` (transient working design spec retired from the repository per `docs/ENGINEERING_RULES.md`).
- Update `docs/adr/README.md` index when accepted.
- Regenerate `src/shared/ipc/bindings.ts` via `tauri-specta` and verify all 9 local quality gates before completion.

## Related Decisions

- [ADR-0001: Rebrand and Rebuild as a Modular Windows System Workbench](0001-modular-workbench-architecture.md)
- Extended by [ADR-0006: Read-Only Space Explorer and Cancellable Hygiene Scans](0006-read-only-space-explorer-and-cancellable-scans.md)
- [PRODUCT.md](../../PRODUCT.md)
- [docs/ARCHITECTURE.md](../ARCHITECTURE.md)
- [docs/ENGINEERING_RULES.md](../ENGINEERING_RULES.md)
