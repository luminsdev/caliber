# Cache Cleaner v2 — Trusted 3-Layer Hygiene Engine Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Upgrade Caliber's `hygiene` Cache Cleaner into a dynamic, machine-agnostic 3-Layer Hygiene Engine with live system drive & Recycle Bin telemetry, tiered Safe/Review curated cleanup, 7-kind manifest-verified project artifact discovery, and a strictly read-only Space Radar.

**Architecture:** Extend `HygieneConfig` to schema v4 (`temp_min_age_hours`, `radar_threshold_mb`, `radar_extra_roots`), isolate all Win32 storage/shell calls (`GetDiskFreeSpaceExW`, `SHQueryRecycleBinW`, `GetCompressedFileSizeW`, STA Explorer reveal & Recycle Bin open) in `core/platform/hygiene.rs` behind `HygienePlatform`, decompose `modules/hygiene/` into `cache.rs` (multi-root Tier 1/2 scanner & cleaner), `artifacts.rs` (7-kind project artifact scanner & validator), and `radar.rs` (strictly read-only Space Radar with zero backend delete path), regenerate `tauri-specta` IPC bindings, and build a calm Swiss Precision Foundry 3-layer UI in `src/modules/hygiene/`.

**Tech Stack:** Rust 1.94 (Edition 2024, `windows 0.62`, `tauri 2.12.7`, `specta =2.0.0-rc.28`, `tauri-specta =2.0.0-rc.29`, `trash 5`, `tempfile 3`, `proptest 1`), React 19, TypeScript `~5.9.3`, Tailwind CSS v4, Vitest, `pnpm`.

**Spec:** [docs/superpowers/specs/2026-12-08-cache-cleaner-v2-design.md](../specs/2026-12-08-cache-cleaner-v2-design.md) & [docs/adr/0002-three-tier-hygiene-and-space-radar.md](../../adr/0002-three-tier-hygiene-and-space-radar.md)

## Global Constraints

- **Module isolation:** Stay strictly inside `modules/hygiene`, `core/platform/hygiene.rs`, `core/config.rs`, `ipc/`, and `src/app/palette/commandParser.ts`. Zero imports across sibling modules (`modules/processes`, `modules/power`, `modules/monitor`).
- **Zero-cost when disabled:** Zero background threads, timers, or OS handles; all storage queries and scans run strictly on demand.
- **Standard User & zero kernel drivers:** Use only Standard User Win32 APIs; never spawn third-party CLIs (`pnpm`, `docker`, `wsl`, `cargo`).
- **Isolated `unsafe`:** All `unsafe` FFI lives exclusively in `src-tauri/src/core/platform/hygiene.rs` with explicit `// SAFETY:` comments. Crate-wide `unsafe_code = "deny"`, `clippy::unwrap_used = "deny"`, `clippy::expect_used = "deny"`, `clippy::panic = "deny"` outside `#[cfg(test)]`.
- **Safe deletion & strict read-only boundary:** Recycle Bin default (`trash`); `pnpm_store` removed from deletable allowlist and rejected with `ErrorCode::PathNotAllowed`; Space Radar items have zero deletion code path in backend; never run destructive tests against real user directories (`TempDir` + mock `HygienePlatform` only).
- **Contract-first IPC:** All IPC structs must be serde-symmetric (`disable_serde_phases`) and use `f64` for byte counts (`BigIntExportBehavior::Fail`). Never hand-edit `src/shared/ipc/bindings.ts` and never call raw Tauri `invoke()` inside feature modules.
- **No silent bar-lowering:** Zero unjustified `#[allow(...)]`, `@ts-ignore`, `@ts-expect-error`, or `eslint-disable`.
- **UI & shell standards:** Follow `DESIGN.md` (*Swiss Precision Foundry* OKLCH tokens, no eyebrow labels, no nested bordered cards, `tabular-nums`, plain English free of Win32 jargon). Run commands with `pnpm` only and PowerShell 5.1 syntax (`;` + `$LASTEXITCODE`, never `&&`/`||`). Prefix Cargo with `$env:RUSTC_WRAPPER=''` if local `sccache` stalls.

## Review Focus

1. **Future-timestamp, unreadable `mtime`, or `PermissionDenied` dir in `%TEMP%` under `min_age_hours` guard:** Clock skew, future-dated files, or unreadable/inaccessible directories must fail closed (skipped as recent in both scan and clean without panicking) and cloud-placeholder attributes must be skipped symmetrically in both scan and clean so dry-run and clean totals always agree. *(Pinned in Task 4)*
2. **Overlapping roots between Tier 1/2 curated caches and Space Radar (e.g., IDE folder in `%APPDATA%` whose `CachedExtensionVSIXs` is Tier 1 while remaining app data is heavy):** Space Radar must canonicalize zone roots, build `excluded_paths` strictly from `spec.roots` (never `display_path`) plus Part A roots, skip covered canonical subpaths without dropping remaining non-cache sibling data, and merge radar warnings into `CacheScanReport.warnings` with zero double-counting. *(Pinned in Task 5 & Task 6)*
3. **Unmarked `bin`/`obj`/`.venv`/`node_modules`/`.pnpm-store` directories (missing regular-file sibling manifest) or `.pnpm-store` matching `%PNPM_HOME%\store` / `%LOCALAPPDATA%\pnpm\store`:** Must never be reported, never recursed into, and rejected with `ErrorCode::PathNotAllowed` by `clean_caches`; overlapping `project_scan_roots` must deduplicate discovered artifacts cleanly. *(Pinned in Task 3)*
4. **`reveal_hygiene_path` receiving an out-of-scope system path, denylisted AppData path (`Microsoft`/`Programs`), UNC path, drive-relative path, or path traversing an intermediate NTFS junction:** Must reject with `ErrorCode::PathNotAllowed` before calling Shell APIs; equal-root `display_path` directories must succeed; regular files inside scope must highlight via `SHOpenFolderAndSelectItems` without executing. *(Pinned in Task 3 & Task 6)*
5. **`Select All Safe`, `Stale >= Nd` ↔ `Show all` toggle, controlled-tab palette routing, and disable cleanup on frontend:** `Select All Safe` must replace selection with populated Tier 1 `safe` targets only (clearing artifacts and never selecting Tier 2 `review`); toggling back to `Stale >= Nd` must prune `!isStale` paths from `selectedArtifacts` so hidden active folders cannot be deleted; `clean:safe` / `clean:radar` must switch `tierFilter` even when `activeTab` is controlled by `AppShell`; disabling Hygiene must reset `storageOverview` and `scanReport`. *(Pinned in Task 8)*

---

## File Structure Map

| Area | File | Responsibility |
| :--- | :--- | :--- |
| Cargo | `src-tauri/Cargo.toml` | Add `"Win32_Storage_FileSystem"` feature to `windows 0.62`. |
| Config | `src-tauri/src/core/config.rs` | Bump `CONFIG_SCHEMA_VERSION = 4`, extend `HygieneConfig`, implement `v3 -> v4` migration & clamping. |
| Types | `src-tauri/src/modules/hygiene/types.rs` | IPC & domain structs for storage overview, 3 tiers, Top-5 preview, 7 artifact kinds, Space Radar, scan options. |
| Platform | `src-tauri/src/core/platform/hygiene.rs` | `KnownCacheSpec` multi-root catalog (no `pnpm_store`), `HygienePlatform` Win32 storage/Recycle Bin/physical-size/Explorer-reveal/radar-roots adapters. |
| Guard | `src-tauri/src/modules/hygiene/path_guard.rs` | Cloud-placeholder attribute detection, Hygiene-scope `validate_reveal_path_in_scope`, manifest/artifact-kind validators. |
| Artifacts | `src-tauri/src/modules/hygiene/artifacts.rs` | Discovery & pre-clean validation for all 7 manifest-verified project artifact kinds (`is_stale` + active visibility). |
| Cache | `src-tauri/src/modules/hygiene/cache.rs` | Multi-root Tier 1/2 scanner & cleaner, `min_age_hours` scan/clean parity, Top-5 `top_entries`, exact tier subtotals. |
| Radar | `src-tauri/src/modules/hygiene/radar.rs` | Strictly read-only Space Radar: Part A Tool-Managed stores (exempt from cap/threshold) + Part B Zones 1–5 with deduplication, denylist, `.config`/`.cache`/`.local` 1-level drill-down + residual accounting, and entry budget. |
| Module & IPC | `src-tauri/src/modules/hygiene/mod.rs`, `src-tauri/src/runtime/state.rs`, `src-tauri/src/ipc/commands.rs`, `src-tauri/src/ipc/mod.rs` | Expose `get_hygiene_storage_overview`, updated `scan_hygiene_caches(scan_options)` (never `options` due to `tauri-specta`), `reveal_hygiene_path`, `open_recycle_bin`; regenerate `src/shared/ipc/bindings.ts` and update `src/shared/ipc/index.ts`. |
| Palette & Hook | `src/app/palette/commandParser.ts`, `src/modules/hygiene/useHygieneState.ts`, `src/app/AppShell.test.tsx`, `src/app/windows/PaletteShell.test.tsx` | Add `clean safe` / `clean radar` / `clean uv`, route `clean pnpm` to `clean:radar` with custom description; manage `storageOverview`, `CacheScanOptions`, `revealPath`, `openRecycleBin`; update all frontend test fixtures. |
| Hygiene UI | `src/modules/hygiene/{StorageOverviewStrip,CacheTargetRow,SpaceRadarSection,ScannerSettingsPanel,CleanConfirmDialog,CacheCleanerTab,HygieneView}.tsx` | Swiss Precision Foundry 3-layer UI with Drive `C:` + Recycle Bin strip, `SegmentedControl` tier filters, *Select All Safe*, collapsed empty targets, expandable Top-5 preview, Stale/All toggle with active-selection pruning, read-only Space Radar, large-cleanup Recycle Bin notice. |

---

### Task 1: Config Schema v4 (`HygieneConfig` + Migration + Proptests) & Win32 FileSystem Feature

**Files:**
- Modify: `src-tauri/Cargo.toml:42-63`
- Modify: `src-tauri/src/core/config.rs:15-128,374-430,600-646,817-1193` (unit tests + `prop_tests`)
- Modify (test struct literals & audit summary): `src-tauri/src/modules/hygiene/mod.rs`, `src-tauri/src/modules/hygiene/cache.rs`, `src-tauri/src/runtime/state.rs`

**Interfaces:**
- Produces in `src-tauri/src/core/config.rs`:
  - `pub const CONFIG_SCHEMA_VERSION: u32 = 4;`
  - `pub const DEFAULT_TEMP_MIN_AGE_HOURS: u32 = 24;`
  - `pub const DEFAULT_RADAR_THRESHOLD_MB: u32 = 250;`
  - `pub const MAX_RADAR_EXTRA_ROOTS: usize = 10;`
  - `HygieneConfig { project_scan_roots: Vec<String>, stale_days: u32, temp_min_age_hours: u32, radar_threshold_mb: u32, radar_extra_roots: Vec<String> }`

- [ ] **Step 1: Add `"Win32_Storage_FileSystem"` to `src-tauri/Cargo.toml`**

Add `"Win32_Storage_FileSystem",` in alphabetical order inside `[target.'cfg(windows)'.dependencies].windows.features` in `src-tauri/Cargo.toml`.

- [ ] **Step 2: Write failing config migration & sanitization tests in `src-tauri/src/core/config.rs`**

Add unit tests in `core::config::tests`:
```rust
#[test]
fn migrates_v3_config_to_v4_preserving_existing_hygiene_fields_and_adding_defaults() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("config.json");
    let v3_json = serde_json::json!({
        "schemaVersion": 3,
        "theme": "dark",
        "startMinimized": false,
        "paletteShortcut": "Alt+Space",
        "modules": { "monitor": true, "power": true, "processes": true, "hygiene": true },
        "power": {
            "keepDisplayOn": true,
            "smartIdle": { "enabled": false, "idleMinutes": 15, "maxCpuPercent": 10, "maxNetKbps": 50, "action": "display_off" }
        },
        "hygiene": { "projectScanRoots": ["C:\\Dev"], "staleDays": 21 }
    });
    fs::write(&path, serde_json::to_string_pretty(&v3_json).unwrap()).unwrap();

    let loaded = ConfigStore::new(path).load_or_init().unwrap();
    assert!(loaded.notice.is_none());
    assert_eq!(loaded.config.schema_version, 4);
    assert_eq!(loaded.config.hygiene.project_scan_roots, vec!["C:\\Dev"]);
    assert_eq!(loaded.config.hygiene.stale_days, 21);
    assert_eq!(loaded.config.hygiene.temp_min_age_hours, 24);
    assert_eq!(loaded.config.hygiene.radar_threshold_mb, 250);
    assert!(loaded.config.hygiene.radar_extra_roots.is_empty());
}

#[test]
fn hygiene_config_sanitized_clamps_v4_fields_and_deduplicates_radar_extra_roots() {
    let cfg = HygieneConfig {
        project_scan_roots: vec![" C:\\Dev\\ ".to_string(), "c:/dev".to_string()],
        stale_days: 0,
        temp_min_age_hours: 999,
        radar_threshold_mb: 10,
        radar_extra_roots: (0..15)
            .map(|i| if i == 1 { " c:/tmp/ ".to_string() } else if i == 0 { "C:\\tmp".to_string() } else { format!("C:\\extra{i}") })
            .collect(),
    }
    .sanitized();

    assert_eq!(cfg.stale_days, 1);
    assert_eq!(cfg.temp_min_age_hours, 168);
    assert_eq!(cfg.radar_threshold_mb, 50);
    assert_eq!(cfg.radar_extra_roots.len(), MAX_RADAR_EXTRA_ROOTS);
    assert_eq!(cfg.radar_extra_roots[0], "C:\\tmp");
}
```
Update existing v1/v2 migration tests and unit test literals (`config.rs:603,620,630`) in `config.rs` so they expect `schema_version == CONFIG_SCHEMA_VERSION` (`4`) and include the new default `HygieneConfig` fields. Also add a test verifying a v3 config with `"hygiene": null` or non-object triggers `ConfigCorrupt` backup recovery (does not silently overwrite corrupt data).

- [ ] **Step 3: Run config tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml core::config::tests`
Expected: FAIL (missing fields on `HygieneConfig`, `schema_version` is still `3`).

- [ ] **Step 4: Implement `HygieneConfig` v4, `v3 -> v4` migration, and v4 `prop_tests` in `src-tauri/src/core/config.rs`**

1. Set `CONFIG_SCHEMA_VERSION = 4`, add `DEFAULT_TEMP_MIN_AGE_HOURS = 24`, `DEFAULT_RADAR_THRESHOLD_MB = 250`, `MAX_RADAR_EXTRA_ROOTS = 10`.
2. Add `temp_min_age_hours: u32`, `radar_threshold_mb: u32`, `radar_extra_roots: Vec<String>` to `HygieneConfig` and its `Default` impl.
3. Extract a shared helper `sanitize_root_list(raw_roots: &[String], max_len: usize) -> Vec<String>` used for both `project_scan_roots` (cap `MAX_PROJECT_SCAN_ROOTS = 20`) and `radar_extra_roots` (cap `MAX_RADAR_EXTRA_ROOTS = 10`). Clamp `temp_min_age_hours` to `0..=168` and `radar_threshold_mb` to `50..=10_000`.
4. Add the `3 => { ... }` branch to `migrate_value`: ONLY when `obj.get_mut("hygiene").and_then(Value::as_object_mut)` is `Some(hygiene_obj)`, insert missing/null `tempMinAgeHours`, `radarThresholdMb`, `radarExtraRoots` with defaults and set `schemaVersion = 4`. Leave missing/null/non-object `hygiene` untouched on v3 files so normal `ConfigCorrupt` backup recovery preserves the file instead of erasing corrupt input.
5. Update `core::config::tests::prop_tests`:
   - `schema_version_value_strategy()`: include `3 => Just(json!(4))` and shift future versions to `(5_u32..=100)`.
   - `hygiene_strat`: generate both v3-shape (`projectScanRoots`, `staleDays`) and v4-shape (adding `tempMinAgeHours`, `radarThresholdMb`, `radarExtraRoots` with boundary/out-of-range values) plus `Null`/`None`.
   - `is_valid_hygiene_json(val, ver)`: for `ver <= 3`, require valid `projectScanRoots` + `staleDays` and allow missing/null/valid-typed v4 subfields; for `ver == 4`, require all 5 fields with valid JSON types.
   - `assert_config_sanitized`: assert `temp_min_age_hours <= 168`, `(50..=10_000).contains(&radar_threshold_mb)`, `radar_extra_roots.len() <= MAX_RADAR_EXTRA_ROOTS`, and every entry in `radar_extra_roots` is trimmed and case/slash-deduplicated.
6. Update existing `HygieneConfig { ... }` test struct literals in `src-tauri/src/modules/hygiene/mod.rs:492`, `src-tauri/src/modules/hygiene/cache.rs:922`, and `src-tauri/src/runtime/state.rs:681` to use `..HygieneConfig::default()`. Also enrich the `persist_hygiene_config` audit summary in `src-tauri/src/runtime/state.rs:344` to include `temp_age_h`, `radar_mb`, and `radar_roots`.

- [ ] **Step 5: Run Rust tests (excluding IPC drift until Task 6) & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml -- --skip ts_bindings_are_up_to_date; if ($LASTEXITCODE -eq 0) { cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings }`
Expected: PASS (all Rust unit/property tests pass with 0 warnings; `ts_bindings_are_up_to_date` is intentionally deferred until Task 6 regenerates `bindings.ts` once all IPC contracts are final).

- [ ] **Step 6: Commit Task 1**

```powershell
git add src-tauri/Cargo.toml src-tauri/src/core/config.rs src-tauri/src/modules/hygiene/mod.rs src-tauri/src/modules/hygiene/cache.rs src-tauri/src/runtime/state.rs
git commit -m "feat(config): bump schema to v4 with HygieneConfig age guard and Space Radar settings"
```

---

### Task 2: Hygiene v2 Types, Win32 Platform Adapters & Dynamic Curated Cache Catalog

**Files:**
- Modify: `src-tauri/src/modules/hygiene/types.rs`
- Modify: `src-tauri/src/core/platform/hygiene.rs` (both `#[cfg(windows)]` and `#[cfg(not(windows))]` `Win32HygienePlatform` impls)
- Modify (compile-alignment for updated `HygienePlatform` & struct fields): `src-tauri/src/modules/hygiene/cache.rs`, `src-tauri/src/modules/hygiene/mod.rs` (`MockHygienePlatform` + `BlockingDeletePlatform`), `src-tauri/src/modules/hygiene/startup.rs` (`MockStartupPlatform` + `InstrumentedPlatform` + `FaultMockPlatform`)

**Interfaces:**
- Consumes: `HygieneConfig` v4 from Task 1 (`temp_min_age_hours`).
- Produces in `src-tauri/src/modules/hygiene/types.rs`:
  - `DriveStorageOverview`, `CacheSafetyTier`, `CacheCategory` (`System | Browser | Ide | Developer`), `CacheEntryPreview`, updated `CacheTargetSummary` (replaces `sample_paths` with `top_entries`, adds `impact`, `tier`, `min_age_hours`, `skipped_recent_count`), `ProjectArtifactKind` (all 7 variants), `ProjectArtifactSummary` (adds `is_stale: bool`), `RadarItemKind`, `SpaceRadarItem`, `CacheScanOptions`, updated `CacheScanReport`.
- Produces in `src-tauri/src/core/platform/hygiene.rs`:
  - `KnownCacheSpec { id, name, description, impact, tier, category, display_path: PathBuf, roots: Vec<PathBuf>, min_age_hours: Option<u32> }`
  - `RadarEnvRoots { local_appdata: Option<PathBuf>, appdata: Option<PathBuf>, user_profile: Option<PathBuf>, downloads: Option<PathBuf>, pnpm_store: Option<PathBuf>, local_pnpm_store_fallback: Option<PathBuf>, docker_wsl: Option<PathBuf>, packages_dir: Option<PathBuf>, onedrive_roots: Vec<PathBuf> }` *(exposing both resolved `%PNPM_HOME%\store` and `%LOCALAPPDATA%\pnpm\store` so `artifacts.rs` excludes both)*
  - `HygienePlatform` trait methods (provide sensible default impls on the 5 new optional methods so startup-only test mocks stay minimal, while explicitly implementing all of them on `Win32HygienePlatform`):
    - `fn resolve_known_cache_targets(&self, temp_min_age_hours: u32) -> Vec<KnownCacheSpec>;`
    - `fn storage_overview(&self) -> Result<DriveStorageOverview, AppError>` (default returns `Err(AppError::unavailable(...))`)
    - `fn physical_file_size(&self, path: &Path, file_attributes: u32, logical_len: u64) -> u64` (default returns `logical_len`; Win32 impl uses cached `file_attributes` — zero extra syscalls on normal files! — calling `SetLastError(NO_ERROR)` + `GetCompressedFileSizeW` only when `FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_COMPRESSED` or case-insensitive `.vhdx` extension, falling back to `logical_len` on error)
    - `fn resolve_radar_env_roots(&self) -> RadarEnvRoots` (default returns `RadarEnvRoots::default()`)
    - `fn reveal_path_in_explorer(&self, canonical_path: &Path) -> Result<(), AppError>` (default returns `Err(AppError::unavailable(...))`)
    - `fn open_recycle_bin(&self) -> Result<(), AppError>` (default returns `Err(AppError::unavailable(...))`)
  - Pure testable catalog builder `pub fn build_known_cache_targets_from_env(env: &KnownCacheEnv, temp_min_age_hours: u32) -> Vec<KnownCacheSpec>` so catalog discovery is unit-tested on `TempDir` sandboxes without reading live host `%APPDATA%`!

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/core/platform/hygiene.rs`**

Add pure sandbox tests using `TempDir` + `KnownCacheEnv`:
1. `curated_catalog_omits_global_pnpm_store_and_sets_temp_age_guard` — asserts no spec has `id == "pnpm_store"`, `windows_temp` has `tier == CacheSafetyTier::Safe` and `min_age_hours == Some(24)` (and `None` when `temp_min_age_hours == 0`).
2. `curated_catalog_discovers_ide_and_browser_pure_caches_without_touching_session_dirs` — creates fake `AppData\Roaming\Code\{CachedExtensionVSIXs,CachedData,User,globalStorage}`, `AppData\Roaming\Code - Insiders\CachedExtensionVSIXs`, `AppData\Roaming\Antigravity\CachedData`, and `AppData\Local\Google\Chrome\User Data\{Default,Profile 1}\{Cache\Cache_Data,Code Cache,Cookies,Login Data}`; asserts `ide_vsix_code`, `ide_cache_code`, `ide_vsix_code_insiders`, `ide_cache_antigravity`, and `browser_chrome` exist, are `CacheSafetyTier::Safe`, and **none** of their `roots` contain `User`, `globalStorage`, `Cookies`, or `Login Data`.
3. `curated_catalog_classifies_shaders_cargo_nuget_packages_playwright_and_ai_as_review` — asserts `directx_shaders`, `nvidia_shaders` (combining existing `DXCache` + `GLCache` + `NV_Cache`, with `display_path` set to first existing root), `cargo_cache`, `cargo_src`, `nuget_packages`, `playwright_browsers`, `gradle_caches`, `maven_repository`, and `ai_model_caches` (with `display_path` set to first existing root) all have `tier == CacheSafetyTier::Review`, while `nuget_cache` (`v3-cache`), `npm_cache`, `pip_cache`, `uv_cache`, `go_build_cache`, `sccache` have `tier == CacheSafetyTier::Safe`.
4. `curated_catalog_skips_reparse_parent_ide_and_browser_profile_dirs` (`#[cfg(windows)]`) — creates an NTFS junction `AppData\Roaming\Cursor -> outside_dir` AND an NTFS junction `Chrome\User Data\Profile 2 -> outside_dir`; asserts `ide_*_cursor` is NOT emitted and `browser_chrome.roots` does not include anything under `Profile 2`.

- [ ] **Step 2: Run platform hygiene tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml core::platform::hygiene::tests`
Expected: FAIL (missing new types & `build_known_cache_targets_from_env`).

- [ ] **Step 3: Implement Hygiene v2 types in `src-tauri/src/modules/hygiene/types.rs`**

Replace `types.rs` cache/artifact types with the exact contracts defined in the **Interfaces** block above and in Spec Sections 5.1–5.4 & 5.6.

- [ ] **Step 4: Implement dynamic catalog builder & Win32 adapters in `src-tauri/src/core/platform/hygiene.rs`**

Implement:
1. `KnownCacheEnv` and `build_known_cache_targets_from_env(env, temp_min_age_hours)` covering every Tier 1 (`Safe`) and Tier 2 (`Review`) target from Spec Section 5.2 (dynamically probing non-reparse IDE folders `Code`, `Code - Insiders`, `Cursor`, `Windsurf`, `Antigravity`, `Antigravity IDE` with deterministic lowercase `_`-slug normalization, and Chromium browsers `Google\Chrome`, `Microsoft\Edge`, `BraveSoftware\Brave-Browser`, `Vivaldi` + Firefox `Profiles\*\cache2`). Validate non-reparse `symlink_metadata` at **every** intermediate parent segment before emitting any root. Set `display_path` to the natural parent container (for IDEs/browsers) or first existing root (for `nvidia_shaders`, `amd_shaders`, `cargo_src`, `ai_model_caches`). Never emit `pnpm_store`.
2. Win32 `storage_overview()` using `GetDiskFreeSpaceExW` on normalized `%SystemDrive%\` (fallback `C:\`) and `SHQueryRecycleBinW(PCWSTR::null(), &mut info)` (all drives, matching `shell:RecycleBinFolder`; initializing `info.cbSize = size_of::<SHQUERYRBINFO>() as u32`, clamping `i64Size.max(0)` and `i64NumItems.max(0)`, degrading to `(0.0, 0)` on error) with `// SAFETY:` comments.
3. Win32 `physical_file_size(path, file_attributes, logical_len)`: checks `(file_attributes & (FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_COMPRESSED)) != 0` or case-insensitive `.vhdx` extension; calls `SetLastError(NO_ERROR)` BEFORE `GetCompressedFileSizeW` (handling `low == INVALID_FILE_SIZE && GetLastError() != NO_ERROR` cleanly, falling back to `logical_len`).
4. Win32 `resolve_radar_env_roots()` resolving `%LOCALAPPDATA%`, `%APPDATA%`, `%USERPROFILE%`, `FOLDERID_Downloads` (fallback `%USERPROFILE%\Downloads`), `%PNPM_HOME%\store` (fallback `%LOCALAPPDATA%\pnpm\store`), `local_pnpm_store_fallback` (`%LOCALAPPDATA%\pnpm\store`), `%LOCALAPPDATA%\Docker\wsl`, `%LOCALAPPDATA%\Packages`, and OneDrive env roots (`OneDrive`, `OneDriveConsumer`, `OneDriveCommercial`, `%USERPROFILE%\OneDrive`).
5. Win32 STA `reveal_path_in_explorer(canonical_path)`: strips verbatim prefix, spawns STA thread with RAII `ComGuard` (`COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE`, handling `RPC_E_CHANGED_MODE` safely); re-checks `fs::symlink_metadata(&canonical_path)` (rejecting reparse points to close TOCTOU); if directory, calls `ShellExecuteW` with `"explore"` and verifies `(ret.0 as isize) > 32`; if regular file, calls `ILCreateFromPathW` + `SHOpenFolderAndSelectItems` with RAII `PidlGuard`.
6. Win32 STA `open_recycle_bin()`: spawns STA thread with RAII `ComGuard`, calls `ShellExecuteW` with `"open"` and `"shell:RecycleBinFolder"`, and verifies `(ret.0 as isize) > 32`.
7. Update `#[cfg(not(windows))] impl HygienePlatform for Win32HygienePlatform`, plus minimal compile-alignment in `cache.rs`, `mod.rs` (`MockHygienePlatform`, `BlockingDeletePlatform`), and `startup.rs` (`MockStartupPlatform`, `InstrumentedPlatform`, `FaultMockPlatform`) so the entire crate compiles and passes tests.

- [ ] **Step 5: Run Rust unit tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml -- --skip ts_bindings_are_up_to_date; if ($LASTEXITCODE -eq 0) { cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings }`
Expected: PASS with 0 warnings (`ts_bindings_are_up_to_date` is regenerated and verified in Task 6 once final IPC commands are wired).

- [ ] **Step 6: Commit Task 2**

```powershell
git add src-tauri/src/modules/hygiene/types.rs src-tauri/src/core/platform/hygiene.rs src-tauri/src/modules/hygiene/cache.rs src-tauri/src/modules/hygiene/mod.rs src-tauri/src/modules/hygiene/startup.rs
git commit -m "feat(hygiene): add v2 types, Win32 storage/shell adapters, and tiered curated cache catalog"
```

---

### Task 3: Path Guard Extensions (`reveal_hygiene_path` Scope, Cloud Attributes) & 7-Kind Project Artifacts Module

**Files:**
- Modify: `src-tauri/src/modules/hygiene/path_guard.rs`
- Create: `src-tauri/src/modules/hygiene/artifacts.rs`
- Modify: `src-tauri/src/modules/hygiene/mod.rs` (declare `pub mod artifacts;`)

**Interfaces:**
- Consumes: `ProjectArtifactKind`, `ProjectArtifactSummary`, `KnownCacheSpec`, `RadarEnvRoots` from Task 2.
- Produces in `src-tauri/src/modules/hygiene/path_guard.rs`:
  - `pub fn metadata_is_cloud_or_reparse(meta: &fs::Metadata) -> bool` (returns `true` for symlink, `FILE_ATTRIBUTE_REPARSE_POINT` `0x0400`, `FILE_ATTRIBUTE_OFFLINE` `0x1000`, `FILE_ATTRIBUTE_RECALL_ON_OPEN` `0x0004_0000`, `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` `0x0040_0000`).
  - `pub fn is_unc_path(path: &Path) -> bool` (detects `Prefix::UNC`, `Prefix::VerbatimUNC`, `Prefix::DeviceNS`, and raw `\\`/`//` non-verbatim-disk prefixes).
  - `pub fn validate_reveal_path_in_scope(candidate: &Path, allowed_roots: &[PathBuf], denied_subtrees: &[PathBuf]) -> Result<PathBuf, AppError>` — rejects empty, drive-relative, UNC, `..`, broken/live symlink or NTFS junction on `candidate` or any intermediate ancestor up to the matching canonical root (short-circuiting the ancestor walk when `paths_equal_comparable(&canon_candidate, &canon_root)` so revealing a target `display_path` itself succeeds!), rejects any path matching `denied_subtrees` (unless matched by an explicit `KnownCacheSpec` root), and rejects paths not equal to or under any canonicalized non-reparse entry in `allowed_roots` with `ErrorCode::PathNotAllowed`.
  - `pub(crate) fn path_is_same_or_under_comparable(candidate: &Path, root: &Path) -> bool` and `pub(crate) fn normalize_comparable(path: &Path) -> String` (promote visibility to `pub(crate)` for reuse in `radar.rs` & `artifacts.rs`).
- Produces in `src-tauri/src/modules/hygiene/artifacts.rs`:
  - `pub fn match_project_artifact_kind(dir_name_lower: &str, parent_dir: &Path) -> Option<ProjectArtifactKind>` (every manifest check uses `!metadata_is_cloud_or_reparse(&meta) && meta.is_file()`, including requiring sibling `package.json` for `.pnpm-store` so shared volume/workspace stores are never flagged!).
  - `pub fn is_recognized_artifact_dirname(dir_name_lower: &str) -> bool`
  - `pub fn discover_project_artifacts(scan_roots: &[String], stale_days: u32, global_pnpm_stores: &[PathBuf], now: SystemTime) -> (Vec<ProjectArtifactSummary>, Vec<String>)`
  - `pub fn validate_artifact_for_clean(raw_artifact: &str, valid_project_roots: &[PathBuf], global_pnpm_stores: &[PathBuf]) -> Result<(PathBuf, PathBuf, ProjectArtifactKind), AppError>` (returns `(matched_root, canon_artifact, kind)`).
  - `pub fn revalidate_artifact_for_clean(matched_root: &Path, artifact: &Path, kind: ProjectArtifactKind, global_pnpm_stores: &[PathBuf]) -> Result<PathBuf, AppError>`

- [ ] **Step 1: Write failing tests in `path_guard.rs` and `artifacts.rs`**

In `path_guard.rs`:
1. `validate_reveal_path_rejects_unc_drive_relative_outside_scope_denied_and_junction_ancestors` *(Review Focus #4)* — verifies a directory **equal to** an allowed root AND a nested file strictly inside an allowed root both succeed, while `\\server\share\x`, `\\?\UNC\server\share\x`, `C:rel`, `C:\Windows\System32` (outside allowed roots), a path under `denied_subtrees` (e.g. `%LOCALAPPDATA%\Microsoft\...`), and an NTFS junction inside an allowed root pointing outside all fail with `ErrorCode::PathNotAllowed`.

In `artifacts.rs`:
1. `discovers_all_seven_manifest_verified_kinds_with_stale_and_active_flags_and_deduplicates_nested_roots` — in a `TempDir` workspace creates:
   - `web/package.json` + `web/node_modules/a.js` + `web/.next/b.js` + `web/.nuxt/c.js`
   - `rustapp/Cargo.toml` + `rustapp/target/d.rlib`
   - `pyapp/pyproject.toml` + `pyapp/.venv/e.py`
   - `netapp/App.csproj` + `netapp/bin/f.dll` + `netapp/obj/g.cache`
   - `wt/package.json` + `wt/.pnpm-store/h.bin`
   Passes overlapping roots `[workspace, workspace/web]` and asserts all 7 `ProjectArtifactKind` variants are discovered **exactly once** (zero duplicates), `is_stale` reflects `days_since_modified >= stale_days`, and empty artifact dirs (`total_bytes == 0`) are omitted.
2. `ignores_and_refuses_unmarked_artifacts_shared_pnpm_store_and_global_pnpm_store` *(Review Focus #3)* — creates unmarked `bin/`, `obj/`, `.venv/`, `node_modules/`, `target/`, and a shared workspace `.pnpm-store/` (no sibling `package.json`) with nested marked projects inside them, plus a fake `global_pnpm_store` path; asserts discovery finds 0 items (never recurses into unmarked artifact dirs) and `validate_artifact_for_clean` rejects every unmarked path, the manifest-less `.pnpm-store`, and any path matching `global_pnpm_stores` with `ErrorCode::PathNotAllowed`.

- [ ] **Step 2: Run new tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene::artifacts`
Expected: FAIL (`artifacts` module not created yet).

- [ ] **Step 3: Implement `path_guard.rs` extensions and `artifacts.rs`**

1. In `path_guard.rs`: add `metadata_is_cloud_or_reparse`, `is_unc_path`, and `validate_reveal_path_in_scope` (with explicit equal-root short-circuit and `denied_subtrees` check). Keep `is_forbidden_root` **unchanged** (per ADR-0002 / Builder Check #3).
2. In `artifacts.rs`: implement the 7-kind table from Spec Section 5.3 (requiring regular non-reparse manifest files, including `package.json` for `.pnpm-store`), prune redundant nested `project_scan_roots` before walking, deduplicate discovered artifacts by `normalize_comparable(&path)`, remove `.venv` and `.next` from `SKIP_PROJECT_SUBDIRS` (keep `.git`, `.hg`, `.svn`, `dist`, `build`, `vendor`, `__pycache__`, `.gradle`, `.vs`), skip `metadata_is_cloud_or_reparse` during walks, include `pyproject.toml`, `requirements.txt`, `Pipfile`, `*.csproj`/`*.fsproj`/`*.vbproj`, `uv.lock`, `poetry.lock`, `bun.lock`, `bun.lockb` in `project_activity_days`, and implement double-validation helpers for `clean_caches`. Never recurse into recognized artifact directories or VCS dirs.

- [ ] **Step 4: Run `path_guard` and `artifacts` tests + clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene::path_guard; if ($LASTEXITCODE -eq 0) { cargo test --manifest-path src-tauri/Cargo.toml hygiene::artifacts }; if ($LASTEXITCODE -eq 0) { cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings }`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit Task 3**

```powershell
git add src-tauri/src/modules/hygiene/path_guard.rs src-tauri/src/modules/hygiene/artifacts.rs src-tauri/src/modules/hygiene/mod.rs
git commit -m "feat(hygiene): add scoped reveal path guard and 7-kind manifest-verified project artifact scanner"
```

---

### Task 4: Multi-Root Tiered Cache Scanner & Cleaner (`min_age_hours` Parity + Top-5 Preview)

**Files:**
- Modify: `src-tauri/src/modules/hygiene/cache.rs`

**Interfaces:**
- Consumes: `KnownCacheSpec`, `HygienePlatform` from Task 2; `discover_project_artifacts`, `validate_artifact_for_clean`, `revalidate_artifact_for_clean`, `metadata_is_cloud_or_reparse` from Task 3.
- Produces in `src-tauri/src/modules/hygiene/cache.rs`:
  - `pub(crate) fn map_bounded_parallel<T: Sync, R: Send, F: Fn(&T) -> R + Sync>(items: &[T], work: F) -> Vec<R>` (reused by `artifacts.rs` and `radar.rs`).
  - `pub fn scan_caches(platform: &dyn HygienePlatform, config: &HygieneConfig, all_specs: &[KnownCacheSpec], options: &CacheScanOptions, space_radar: Vec<SpaceRadarItem>, radar_warnings: Vec<String>, storage_overview: Option<DriveStorageOverview>) -> CacheScanReport`
  - `pub fn clean_caches(platform: &dyn HygienePlatform, config: &HygieneConfig, target_ids: &[String], artifact_paths: &[String], permanent: bool) -> Result<CleanCachesResult, AppError>`

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/modules/hygiene/cache.rs`**

Add deterministic `TempDir` + `MockCachePlatform` tests:
1. `temp_age_guard_skips_recent_and_future_files_consistently_across_scan_and_clean` *(Review Focus #1)* — creates 3 files in sandbox `%TEMP%`: `old.tmp` (modified 48h ago via `File::set_modified`), `fresh.tmp` (modified 1h ago), and `future.tmp` (modified +2h in the future), plus `fresh_dir/sub/inner.tmp` (where `fresh_dir` is 48h old but nested `inner.tmp` at depth 2 is 1h old). With `temp_min_age_hours = 24`:
   - `scan_caches` reports `file_count == 1`, `total_bytes == old.tmp.len()`, `skipped_recent_count == 3` (`fresh.tmp`, `future.tmp`, `fresh_dir`).
   - `clean_caches` deletes ONLY `old.tmp` and leaves `fresh.tmp`, `future.tmp`, and `fresh_dir/sub/inner.tmp` intact on disk.
   - With `temp_min_age_hours = 0`: `scan_caches` includes all eligible files (`skipped_recent_count == 0`).
2. `multi_root_target_aggregates_top_five_entries_with_relative_names_and_cleans_all_roots` — creates a single `KnownCacheSpec` with 2 roots (`Profile 1/Cache` and `Default/Cache`) containing 7 files of distinct sizes (including duplicate basenames `data_0` across both roots and a 0-byte file); asserts `top_entries.len() == 5`, sorted descending by `bytes`, excludes the 0-byte file, preserves distinguishable relative names across roots, and `clean_caches` removes eligible children across both roots (and deduplicates duplicate `target_ids` cleanly).
3. `clean_caches_rejects_pnpm_store_merges_radar_warnings_and_excludes_active_artifacts_from_reclaimable` — asserts `clean_caches(["pnpm_store"], [], false)` fails with `ErrorCode::PathNotAllowed`; asserts `CacheScanReport.warnings` includes passed `radar_warnings`; asserts `total_safe_bytes`, `total_review_bytes` (Tier 2 curated + `is_stale` artifacts only), `total_active_artifact_bytes` (`!is_stale` artifacts only), and `total_reclaimable_bytes == total_safe_bytes + total_review_bytes` (excluding Space Radar bytes and active artifact bytes).

- [ ] **Step 2: Run cache tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene::cache::tests`
Expected: FAIL.

- [ ] **Step 3: Implement multi-root scan/clean, `min_age_hours` guard, Top-5 preview, and exact subtotals in `src-tauri/src/modules/hygiene/cache.rs`**

1. Implement `is_entry_recent(path: &Path, meta: &fs::Metadata, min_age_hours: u32, now: SystemTime) -> bool`:
   - Returns `false` if `min_age_hours == 0`.
   - Reads `meta.modified()`; if `Err`, or `now.duration_since(modified)` returns `Err` (future timestamp), return `true` (fail closed!).
   - If elapsed `< Duration::from_secs(u64::from(min_age_hours) * 3600)`, return `true`.
   - For directories: check children up to depth 2 (`is_dir_tree_recent(path, cutoff, depth <= 2)`); if `fs::read_dir` returns `Err` (`PermissionDenied`) or any child's `metadata()`/`modified()` is unreadable/future-dated or within `min_age_hours`, return `true` (fail closed!).
2. In `scan_known_target(spec, now)`:
   - Iterates every root in `spec.roots`, skips `NotFound`, validates non-reparse via `validate_allowlisted_root` (counting skipped reparse roots without aborting valid sibling roots), enumerates immediate children, skips `metadata_is_cloud_or_reparse`, enforces `is_entry_recent` when `spec.min_age_hours.is_some_and(|h| h > 0)` (incrementing `skipped_recent_count`), measures each eligible immediate child's bytes & file count via `walk_dir_safe` (skipping `metadata_is_cloud_or_reparse`), and collects non-empty (`bytes > 0`) `top_entries` sorted descending by `bytes` truncated to `5` (formatting `name` relative to `spec.display_path` when `spec.roots.len() > 1`).
3. In `clean_caches(...)`:
   - Pre-validates ALL requested `target_ids` against `known_specs` and deduplicates `target_ids` (case-insensitively) and `artifact_paths` (canonically) BEFORE any deletion begins.
   - Iterates all `roots` of each allowlisted `KnownCacheSpec`, skips `NotFound`, handles per-root `validate_allowlisted_root` failure by recording a failure in `CleanAccumulator` (never short-circuiting with `?` mid-run after earlier roots were deleted!), skips `metadata_is_cloud_or_reparse` (maintaining scan/clean parity so cloud placeholders are never hydrated or deleted!), re-applies `is_entry_recent` when `spec.min_age_hours.is_some_and(|h| h > 0)`, double-validates every child via `validate_candidate_under_canonical_root`, and dispatches Recycle Bin batch (default) or permanent deletion.
   - Delegates artifact validation & re-validation to `artifacts::validate_artifact_for_clean` and `artifacts::revalidate_artifact_for_clean` (passing both `%PNPM_HOME%\store` and `%LOCALAPPDATA%\pnpm\store` from `platform.resolve_radar_env_roots()`).
4. Merge `radar_warnings` into `CacheScanReport.warnings`, and compute `total_safe_bytes`, `total_review_bytes`, `total_active_artifact_bytes`, and `total_reclaimable_bytes = total_safe_bytes + total_review_bytes` exactly per Spec Section 5.3 & 5.6.

- [ ] **Step 4: Run `cache` tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene::cache::tests; if ($LASTEXITCODE -eq 0) { cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings }`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit Task 4**

```powershell
git add src-tauri/src/modules/hygiene/cache.rs
git commit -m "feat(hygiene): add multi-root cache scanning, temp age guard parity, and top-5 entry previews"
```

---

### Task 5: Strictly Read-Only Space Radar Engine (Tool-Managed Stores + Zones 1–5)

**Files:**
- Create: `src-tauri/src/modules/hygiene/radar.rs`
- Modify: `src-tauri/src/modules/hygiene/mod.rs` (declare `pub mod radar;`)

**Interfaces:**
- Consumes: `HygienePlatform`, `KnownCacheSpec`, `RadarEnvRoots` from Task 2; `metadata_is_cloud_or_reparse`, `validate_allowlisted_root`, `path_is_same_or_under_comparable` from Task 3; `map_bounded_parallel` from Task 4.
- Produces in `src-tauri/src/modules/hygiene/radar.rs`:
  - `pub const MAX_RADAR_DEPTH: usize = 16;`
  - `pub const MAX_RADAR_ENTRIES_PER_ITEM: usize = 150_000;`
  - `pub const MAX_RADAR_CONTAINER_ENTRIES: usize = 300_000;`
  - `pub const MAX_RADAR_PART_B_ITEMS: usize = 30;`
  - `pub const LARGE_INSTALLER_THRESHOLD_BYTES: u64 = 100 * 1024 * 1024;`
  - `pub fn scan_space_radar(platform: &dyn HygienePlatform, config: &HygieneConfig, covered_specs: &[KnownCacheSpec]) -> (Vec<SpaceRadarItem>, Vec<String>)`

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/modules/hygiene/radar.rs`**

Add deterministic `TempDir` + mock `HygienePlatform` tests (using small custom thresholds or configurable `scan_space_radar_with_limits` helper so tests run in milliseconds without writing 250 MB files!):
1. `tool_managed_stores_are_exempt_from_threshold_and_top_30_cap` — creates a tiny `pnpm\store` (4 KB) and `Docker\wsl\disk\docker_data.vhdx` (mock `physical_file_size` returns 12 KB while logical len is 999 MB) alongside 35 larger Part B folders; asserts `pnpm` (`recommended_command == Some("pnpm store prune")`) and `Docker` (`bytes == 12_000.0`, `recommended_command == Some("docker system prune")`) are BOTH present even though `radar_threshold_mb` is larger than them and Part B exceeds 30 items, while Part B is capped at `30`.
2. `deduplicates_tier_1_2_roots_without_hiding_remaining_sibling_data` *(Review Focus #2)* — creates `AppData\Roaming\Code\CachedExtensionVSIXs` (500 KB, listed in `covered_specs.roots` with `display_path = AppData\Roaming\Code`) and `AppData\Roaming\Code\CustomHeavyData` (300 KB, NOT in `covered_specs.roots`); asserts Space Radar reports `Code` with `bytes == 300 KB` (excluding the 500 KB already counted in Tier 1, zero double-counting, and NOT hiding `Code` due to `display_path`). If `CustomHeavyData` is removed, `Code` is not emitted at all.
3. `zone_3_drills_container_dotfiles_one_level_and_emits_residual_other_without_double_counting` — under fake `%USERPROFILE%`:
   - `.config/old-app.backup-2026` (above threshold) → emitted as `.config/old-app.backup-2026` with `kind == RadarItemKind::BackupFolder`.
   - `.config/small_a` + `.config/small_b` + `.config/loose.bin` (each below threshold, combined above threshold) → emitted as `.config (other)` with exact residual bytes (not including `old-app.backup-2026` or any `excluded_paths` subdirs), propagating `truncated` if any sub-threshold child truncated.
   - `.rustup/toolchains/stable` (above threshold, NOT in container list `[".config", ".cache", ".local"]`) → emitted as single root item `.rustup` (`kind == RadarItemKind::DotfileData`), not split into `toolchains`.
4. `denylist_skips_programs_packages_and_subtree_blocks_personal_extra_roots_while_finding_wsl_vhdx` — creates heavy dirs inside `Local\Programs`, `Local\Packages\RandomApp\Stuff`, and `Local\Packages\Ubuntu\LocalState\ext4.vhdx`; sets `radar_extra_roots` containing a subfolder inside fake `OneDrive\Sync` and `Pictures\2026`, plus a valid custom root `C:\tmp` with both a heavy subdir and a heavy single file (`dump.bak`); asserts `Programs` & `Packages\RandomApp` are skipped, `Ubuntu\LocalState\ext4.vhdx` IS detected as `VirtualDisk` (`recommended_command == Some("wsl --shutdown")`), `OneDrive\Sync` and `Pictures\2026` produce warnings without being scanned, and both the heavy subdir and heavy file in `C:\tmp` are emitted as `CustomRootItem`.
5. `downloads_detects_large_installers_only_and_entry_budget_sets_truncated` — verifies `.iso`/`.exe` in `Downloads` above `min(folder_threshold, 100 MB)` are emitted as `LargeInstaller` while `.pdf`/`.mp4` are ignored; verifies hitting a low test entry budget stops traversal cleanly and sets `truncated == true`.

- [ ] **Step 2: Run radar tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene::radar`
Expected: FAIL (`radar` module does not exist).

- [ ] **Step 3: Implement `src-tauri/src/modules/hygiene/radar.rs`**

Implement Spec Section 5.4 completely:
1. Build canonical normalized `excluded_paths: HashSet<String>` from **strictly `spec.roots`** of `covered_specs` (NEVER `spec.display_path`) plus Part A Tool-Managed roots (`pnpm_store`, `local_pnpm_store_fallback`, `docker_wsl`). Canonicalize every Zone 1–5 root once (verifying non-reparse) before walking so 8.3 short paths (`ALICE~1`) always match `excluded_paths` cleanly.
2. **Part A:** Inspect `pnpm_store`, `docker_wsl` (walking up to depth 4 for `*.vhdx` via `platform.physical_file_size`), and shallow `packages_dir\*\LocalState\*.vhdx` (never deep-walking `Packages`). Emit any with `bytes > 0` sorted descending with deterministic unique IDs (`tool:pnpm_store`, `tool:docker_wsl`, `wsl:<norm_path>`), exempt from `radar_threshold_mb` and `MAX_RADAR_PART_B_ITEMS`.
3. **Part B Zones 1–5:**
   - Zone 1 (`%LOCALAPPDATA%`): skip `Programs`, `Packages`, `Microsoft`, `Temp`, `ElevatedDiagnostics`, `PlaceholderTileLogoFolder`, `ConnectedDevicesPlatform`, `Comms`, `Publishers`, plus `excluded_paths`.
   - Zone 2 (`%APPDATA%`): skip `Microsoft`, plus `excluded_paths`.
   - Zone 3 (`%USERPROFILE%\.*`): explicit container list `[".config", ".cache", ".local"]` drills 1 level deeper (with per-child `MAX_RADAR_ENTRIES_PER_ITEM` and container cap `MAX_RADAR_CONTAINER_ENTRIES = 300_000`) + emits `<container> (other)` if non-excluded residual `>= threshold` (propagating `truncated`); all other `.*` dirs evaluated at root level; classify names containing `backup`, `.bak`, `.old`, `-old` (case-insensitive) as `BackupFolder`.
   - Zone 4 (`Downloads`): depth `<= 2`, bounded by `MAX_RADAR_ENTRIES_PER_ITEM`, regular non-cloud files `>= folder_threshold.min(LARGE_INSTALLER_THRESHOLD_BYTES)` with extensions `exe | msi | msix | iso | img | zip | 7z | rar`.
   - Zone 5 (`config.radar_extra_roots`): `validate_allowlisted_root` + Space Radar personal-root denylist (subtree-block `onedrive_roots` and `%USERPROFILE%\{Pictures,Videos,Music}`; exact-block `Documents`/`Desktop` via `validate_allowlisted_root`); prune redundant nested extra roots, skip roots overlapping Zones 1–4, evaluate both immediate child directories and immediate child regular files, and collect warnings for invalid/blocked roots.
4. Flatten all Part B candidate work items into a single slice walked via a single `map_bounded_parallel` call (zero nested thread pools). All walks skip `metadata_is_cloud_or_reparse`, check `excluded_paths` via `normalize_comparable`, pass cached `file_attributes` to `platform.physical_file_size`, and enforce `MAX_RADAR_DEPTH = 16` + `MAX_RADAR_ENTRIES_PER_ITEM = 150_000` (`truncated = true`).
5. Deduplicate Part B items by `normalize_comparable(&item.path)`, sort descending by `bytes`, truncate to `MAX_RADAR_PART_B_ITEMS = 30`, merge `[Part A..., Part B...]`.

- [ ] **Step 4: Run `radar` tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene::radar; if ($LASTEXITCODE -eq 0) { cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings }`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit Task 5**

```powershell
git add src-tauri/src/modules/hygiene/radar.rs src-tauri/src/modules/hygiene/mod.rs
git commit -m "feat(hygiene): implement strictly read-only Space Radar with deduplication and Tool-Managed stores"
```

---

### Task 6: HygieneModule Wiring, Thin IPC Commands & Generated TypeScript Bindings

**Files:**
- Modify: `src-tauri/src/modules/hygiene/mod.rs`
- Modify: `src-tauri/src/runtime/state.rs` (update `scan_caches` test calls at lines 695 & 730)
- Modify: `src-tauri/src/ipc/commands.rs`
- Modify: `src-tauri/src/ipc/mod.rs`
- Regenerate: `src/shared/ipc/bindings.ts` (via `CALIBER_UPDATE_BINDINGS=1 cargo test ts_bindings_are_up_to_date` — never hand-edit!)
- Modify: `src/shared/ipc/index.ts`

**Interfaces:**
- Consumes: `storage_overview`, `reveal_path_in_explorer`, `open_recycle_bin`, `resolve_radar_env_roots` from Task 2; `validate_reveal_path_in_scope` from Task 3; `cache::scan_caches` / `cache::clean_caches` from Task 4; `radar::scan_space_radar` from Task 5.
- Produces IPC commands in `src-tauri/src/ipc/commands.rs` & `src/shared/ipc/bindings.ts`:
  - `get_hygiene_storage_overview() -> Result<DriveStorageOverview, AppError>`
  - `scan_hygiene_caches(scan_options: CacheScanOptions) -> Result<CacheScanReport, AppError>` *(CRITICAL: parameter MUST be named `scan_options`, never `options`, because `tauri-specta =2.0.0-rc.29` appends `, options?: InvokeOptions` to every generated TS command wrapper!)*
  - `clean_hygiene_caches(target_ids: Vec<String>, artifact_paths: Vec<String>, permanent: bool) -> Result<CleanCachesResult, AppError>` (unchanged signature)
  - `reveal_hygiene_path(path: String) -> Result<(), AppError>`
  - `open_recycle_bin() -> Result<(), AppError>`
- Re-exports all new types from `src/shared/ipc/index.ts`:
  - `CacheEntryPreview`, `CacheSafetyTier`, `CacheScanOptions`, `DriveStorageOverview`, `RadarItemKind`, `SpaceRadarItem`.

- [ ] **Step 1: Write failing module-level tests in `src-tauri/src/modules/hygiene/mod.rs`**

Add tests on `HygieneModule` with `MockHygienePlatform`:
1. `disabled_module_rejects_storage_overview_reveal_path_and_open_recycle_bin` — verifies all 3 new methods return `ErrorCode::ModuleDisabled` when Hygiene is stopped.
2. `reveal_path_enforces_hygiene_scope_and_blocks_outside_and_denylisted_paths` *(Review Focus #4)* — verifies `reveal_path` accepts a target `display_path` itself, a file/dir inside an allowlisted cache target, valid `project_scan_roots`/`radar_extra_roots`, or non-denylisted radar zones (calling `platform.reveal_path_in_explorer` once), and rejects a sibling directory outside Hygiene scope, a denylisted AppData subdir (`%LOCALAPPDATA%\Microsoft\...`), or a forbidden system path smuggled into `config.project_scan_roots` with `ErrorCode::PathNotAllowed` without invoking the platform.
3. `scan_caches_resolves_specs_once_merges_radar_warnings_and_respects_include_space_radar` — verifies `CacheScanOptions { target_ids: None, include_project_artifacts: true, include_space_radar: true }` populates `storage_overview`, `space_radar`, and merges radar warnings into `warnings`, while `include_space_radar: false` returns empty `space_radar`.

- [ ] **Step 2: Run module tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene::tests`
Expected: FAIL.

- [ ] **Step 3: Wire `HygieneModule`, thin IPC commands, and `tauri-specta` registry**

1. In `src-tauri/src/modules/hygiene/mod.rs`:
   - Add `pub fn storage_overview(&self) -> Result<DriveStorageOverview, AppError>` (`ensure_active`, delegates to `self.platform.storage_overview()`).
   - Update `pub fn scan_caches(&self, options: CacheScanOptions) -> Result<CacheScanReport, AppError>`: reads config clone, resolves `all_specs = self.platform.resolve_known_cache_targets(cfg.temp_min_age_hours)` **once**, optionally runs `radar::scan_space_radar(self.platform.as_ref(), &cfg, &all_specs)` when `options.include_space_radar` is true (capturing both `space_radar` and `radar_warnings`), fetches `self.platform.storage_overview().ok()`, calls `cache::scan_caches(self.platform.as_ref(), &cfg, &all_specs, &options, space_radar, radar_warnings, storage_overview)`.
   - Add `pub fn reveal_path(&self, raw_path: &str) -> Result<(), AppError>`: validates `ensure_active`; checks candidate against explicit Hygiene roots (`KnownCacheSpec` `display_path` + `roots`, plus `validate_allowlisted_root`-filtered `config.project_scan_roots` and `config.radar_extra_roots`) and lazily-matched non-denylisted radar zones (without enumerating all 100+ UWP `Packages` folders per click: check `%LOCALAPPDATA%` with Zone 1 denylist, `%APPDATA%` with `Microsoft` denylist, `downloads`, `pnpm_store`, `local_pnpm_store_fallback`, `docker_wsl`, `%USERPROFILE%\.<dotfile>` if the candidate starts with `%USERPROFILE%\.`, and `%LOCALAPPDATA%\Packages\<pkg>\LocalState` if the candidate is under `packages_dir`), validates via `path_guard::validate_reveal_path_in_scope`, and calls `self.platform.reveal_path_in_explorer(&canonical)`.
   - Add `pub fn open_recycle_bin(&self) -> Result<(), AppError>` (`ensure_active`, calls `self.platform.open_recycle_bin()`).
2. In `src-tauri/src/runtime/state.rs`: update the two test calls at lines 695 & 730 to pass `CacheScanOptions`.
3. In `src-tauri/src/ipc/commands.rs`: add `get_hygiene_storage_overview`, update `scan_hygiene_caches(scan_options: CacheScanOptions, ...)`, add `reveal_hygiene_path`, `open_recycle_bin` (each thin + `run_blocking`).
4. In `src-tauri/src/ipc/mod.rs`: register `get_hygiene_storage_overview`, `reveal_hygiene_path`, `open_recycle_bin` in `collect_commands!`.

- [ ] **Step 4: Regenerate TypeScript IPC bindings and update `src/shared/ipc/index.ts`**

Run (PowerShell):
```powershell
$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS
```
Verify generated `scanHygieneCaches` signature in `src/shared/ipc/bindings.ts` has `(scanOptions: CacheScanOptions, options?: InvokeOptions)` with zero duplicate identifier errors. Then add the new type re-exports (`CacheEntryPreview`, `CacheSafetyTier`, `CacheScanOptions`, `DriveStorageOverview`, `RadarItemKind`, `SpaceRadarItem`) to `src/shared/ipc/index.ts`.

- [ ] **Step 5: Run full Rust test suite, `cargo fmt --check`, and `cargo clippy`**

Run:
```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml --check; if ($LASTEXITCODE -eq 0) { cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings }; if ($LASTEXITCODE -eq 0) { cargo test --manifest-path src-tauri/Cargo.toml }
```
Expected: ALL Rust tests pass (including `ts_bindings_are_up_to_date` and all `proptest` suites), 0 clippy warnings.

- [ ] **Step 6: Commit Task 6**

```powershell
git add src-tauri/src/modules/hygiene/mod.rs src-tauri/src/runtime/state.rs src-tauri/src/ipc/commands.rs src-tauri/src/ipc/mod.rs src/shared/ipc/bindings.ts src/shared/ipc/index.ts
git commit -m "feat(ipc): expose Hygiene v2 storage overview, Space Radar scan options, and scoped Explorer reveal"
```

---

### Task 7: Command Palette Routing, Frontend Hygiene State Hook & Test Fixture Alignment

**Files:**
- Modify: `src/app/palette/commandParser.ts`
- Modify: `src/app/palette/commandParser.test.ts` (unit tests + `KNOWN_CLEAN_TARGETS` in `fast-check` property suite)
- Modify: `src/modules/hygiene/useHygieneState.ts`
- Modify: `src/modules/hygiene/HygieneView.tsx` (minimal `runDryRunScan` option adapter until Task 8)
- Modify: `src/app/AppShell.test.tsx` (update v4 `HygieneConfig`, v2 `CacheScanReport`, and mock `getHygieneStorageOverview` / `revealHygienePath` / `openRecycleBin`)
- Modify: `src/app/windows/PaletteShell.test.tsx` (update v4 `HygieneConfig` & `schemaVersion: 4` in `sampleBootstrap`)
- Modify: `src/modules/hygiene/HygieneView.test.tsx` (update `mockCommands` & v4/v2 fixtures so `pnpm typecheck` and `pnpm test` remain 100% green after Task 7!)

**Interfaces:**
- Consumes: regenerated `commands.{getHygieneStorageOverview, scanHygieneCaches, cleanHygieneCaches, revealHygienePath, openRecycleBin}` and v2 types from Task 6.
- Produces in `src/app/palette/commandParser.ts`:
  - `CLEAN_TARGET_ALIASES` supporting optional per-alias `description` override, with `safe` (`targetId: "safe"`), `radar` (`targetId: "radar"`), `pnpm` (`targetId: "radar"`, custom description `"Inspect pnpm store in Hygiene Space Radar (\`pnpm store prune\`)"`), `cargo`, `npm`, `pip`, `nuget`, `uv` (`uv_cache`), `temp`, `shaders`, `dx`, `all` (`null`).
- Produces in `src/modules/hygiene/useHygieneState.ts`:
  - `HygieneCacheState { storageOverview: DriveStorageOverview | null, scanReport: CacheScanReport | null, lastCleanResult: CleanCachesResult | null, lastIncludeProjects: boolean, lastIncludeSpaceRadar: boolean }`
  - `UseHygieneStateResult` adding `storageOverview`, `loadingOverview`, `overviewError`, `lastIncludeSpaceRadar`, `refreshStorageOverview()`, `runDryRunScan(options: CacheScanOptions)`, `revealPath(path: string)`, `openRecycleBin()`.

- [ ] **Step 1: Update & add failing tests in `src/app/palette/commandParser.test.ts`**

Add/update assertions (both unit tests and `KNOWN_CLEAN_TARGETS` in the `fast-check` property suite):
- `parseDynamicCleanQuery("clean safe")?.targetId === "safe"`
- `parseDynamicCleanQuery("clean radar")?.targetId === "radar"`
- `parseDynamicCleanQuery("clean pnpm")?.targetId === "radar"` and `description` contains `pnpm store prune` & `Space Radar`
- `parseDynamicCleanQuery("clean uv")?.targetId === "uv_cache"`
- `buildPaletteCommands("clean safe", allEnabledCtx)[0]?.action` equals `{ type: "clean_preview", targetId: "safe", label: "clean safe" }`
- `buildPaletteCommands("clean pnpm", allEnabledCtx)[0]?.action` routes to `{ type: "clean_preview", targetId: "radar", label: "clean pnpm" }`.

- [ ] **Step 2: Run palette parser tests to verify they fail**

Run: `pnpm test src/app/palette/commandParser.test.ts`
Expected: FAIL (`clean safe`/`clean radar`/`clean uv` return `null`, `clean pnpm` returns `"pnpm_store"`).

- [ ] **Step 3: Implement `commandParser.ts`, `useHygieneState.ts`, and fixture updates**

1. In `src/app/palette/commandParser.ts`: add optional `description?: string` to `CLEAN_TARGET_ALIASES` entries and update `cleanPresets` (`clean safe`, `clean cargo`, `clean pnpm` -> `radar`, `clean temp`).
2. In `src/modules/hygiene/useHygieneState.ts`:
   - Fetch `commands.getHygieneStorageOverview()` automatically when `active && !startupTabActive` (with session/sequence staleness guard; store errors in `overviewError` without blocking the tab; avoid flashing loading state when `storageOverview` is already hydrated from `persistedCacheState`).
   - Update `runDryRunScan(options: CacheScanOptions)` to call `commands.scanHygieneCaches(options)` and update `storageOverview` from `res.data.storageOverview` when present.
   - After `cleanSelected` succeeds, re-scan with `{ targetIds: null, includeProjectArtifacts: ..., includeSpaceRadar: cacheStateRef.current.lastIncludeSpaceRadar }` and refresh `storageOverview` from the response.
   - Update `updateHygieneConfig` toast notice copy from `"Saved project scan settings."` to `"Saved scanner settings."`.
   - Add `revealPath(path: string)` and `openRecycleBin()` calling the generated IPC wrappers and surfacing any `AppError` via `actionError`.
   - Ensure render-time inactive reset clears `storageOverview`, `overviewError`, and all scan state cleanly.
3. Update `src/app/AppShell.test.tsx`, `src/app/windows/PaletteShell.test.tsx`, and `src/modules/hygiene/HygieneView.test.tsx` mocks/fixtures (`HygieneConfig` v4, `CacheScanReport` v2, `getHygieneStorageOverview`, `revealHygienePath`, `openRecycleBin`) and keep `HygieneView.tsx` compiling via minimal `runDryRunScan` option adapter until Task 8.

- [ ] **Step 4: Run `pnpm typecheck` and frontend tests**

Run: `pnpm typecheck; if ($LASTEXITCODE -eq 0) { pnpm test }`
Expected: PASS (0 type errors, all frontend test suites pass).

- [ ] **Step 5: Commit Task 7**

```powershell
git add src/app/palette/commandParser.ts src/app/palette/commandParser.test.ts src/modules/hygiene/useHygieneState.ts src/modules/hygiene/HygieneView.tsx src/app/AppShell.test.tsx src/app/windows/PaletteShell.test.tsx src/modules/hygiene/HygieneView.test.tsx
git commit -m "feat(hygiene): update Command Palette clean routes and Hygiene v2 state hook"
```

---

### Task 8: Swiss Precision Foundry 3-Layer Cache Cleaner UI & Full 9-Gate Verification

**Files:**
- Create: `src/modules/hygiene/StorageOverviewStrip.tsx`
- Create: `src/modules/hygiene/CacheTargetRow.tsx`
- Create: `src/modules/hygiene/SpaceRadarSection.tsx`
- Create: `src/modules/hygiene/ScannerSettingsPanel.tsx`
- Modify: `src/modules/hygiene/CleanConfirmDialog.tsx`
- Modify: `src/modules/hygiene/CacheCleanerTab.tsx`
- Modify: `src/modules/hygiene/HygieneView.tsx`
- Modify: `src/modules/hygiene/HygieneView.test.tsx`

**Interfaces:**
- Consumes: `UseHygieneStateResult` from Task 7; `SegmentedControl` from `src/shared/ui/SegmentedControl.tsx`; `DESIGN.md` tokens (`--surface`, `--surface-raised`, `--well`, `--border-subtle`, `--accent-solid`, `--signal-ok`, `--signal-warn`, `--signal-danger`, `--signal-info`, `tabular-nums`, no nested bordered cards, no eyebrow labels, no `rounded-full` filter pills).
- Produces: Complete 3-layer Cache Cleaner UI:
  - `StorageOverviewStrip`: Drive `C:\` bar (guarding `totalBytes > 0` to prevent `NaN%`) + `Used / Total / Free` + Recycle Bin size/count + *Open Recycle Bin* button (dual-encoded amber `"Getting full"` `<15%` free, crimson `"Low space"` `<8%` free), plus calm inline unavailable/degraded fallback when `overviewError` is set and layout-matching shimmer while `loadingOverview`.
  - `CacheTargetRow`: Checkbox, name, badges (`>24h guard`, `N recent kept`, `N link(s) skipped`), impact description, *Open Folder* icon button (disabled when `!target.exists`), and expandable `--well` panel separated by hairline `border-t` (no nested bordered card!) listing `topEntries` keyed by `entry.path` (relative name, age, size).
  - `SpaceRadarSection`: Strictly read-only section (zero checkboxes) split into **Tool-Managed** (with *Copy command* button + unmount-safe copied confirmation + *Open Folder*) and **Heavy Folders (`>= {radarThresholdMb} MB`) & Installers (`>= {Math.min(radarThresholdMb, 100)} MB`)** (kind badge, age, `truncated` indicator if true, *Copy path* + *Open Folder*). Clipboard copy feature-detects `navigator.clipboard?.writeText` inside `try/catch` and reports failure cleanly via callback instead of assuming clipboard succeeds.
  - `ScannerSettingsPanel`: Grouped settings for `projectScanRoots`, `staleDays`, `tempMinAgeHours`, `radarThresholdMb`, `radarExtraRoots` — every save handler spreads `...config` and resolves all active numeric drafts so partial edits never overwrite sibling settings; supports backspacing numeric inputs cleanly with clamp-on-blur.
  - `CleanConfirmDialog`: Keeps Recycle Bin unchecked default, uses accurate `"project folder(s)"` copy (explicitly noting active folders when any `!isStale` artifact is selected), and renders informational disk-space notice when `estimatedBytes >= 1_073_741_824` (`1 GiB`) or `artifactPaths.length > 0` while `!permanent`.
  - `CacheCleanerTab` & `HygieneView`: Keeps `"Scan Caches (Dry Run)"` button accessible name (preserving `AppShell.test.tsx`), uses `SegmentedControl` for tier views (`All`, `Safe`, `Review`, `Space Radar`), *Select All Safe* button (replaces `selectedTargetIds` with populated Tier 1 `safe` IDs only and clears `selectedArtifacts`), collapsed empty/not-installed targets disclosure row per tier, Project Artifacts `Stale >= Nd` ↔ `Show all` toggle (pruning `!isStale` paths from `selectedArtifacts` when switching back to Stale-only, and computing `validSelectedArtifacts` strictly from visible rows!), and unconditional render-time `prevNav` `tierFilter` sync in `HygieneView` (outside `!isControlledTab` so `clean:safe` / `clean:radar` work both standalone and inside `AppShell` while staying `react-hooks/set-state-in-effect` compliant!).

- [ ] **Step 1: Write failing component tests in `src/modules/hygiene/HygieneView.test.tsx`**

Add focused tests pinning Spec Section 5.7 & Review Focus #5:
1. `renders_drive_overview_and_recycle_bin_strip_and_opens_recycle_bin` — verifies Drive `C:\` Used/Total/Free and Recycle Bin bytes render immediately on tab load and clicking *Open Recycle Bin* calls `commands.openRecycleBin()`.
2. `select_all_safe_replaces_selection_with_tier_1_only_and_hides_empty_targets_behind_disclosure` *(Review Focus #5)* — with 2 populated Safe targets, 1 empty Safe target (`totalBytes: 0`), 2 populated Review targets, and 1 selected artifact: asserts the empty target is hidden until clicking the disclosure toggle, and clicking *Select All Safe* selects ONLY the 2 populated Safe targets (clearing Review targets and artifacts).
3. `expands_top_five_entries_and_reveals_folder_in_explorer` — clicks disclosure on a populated target, verifies `topEntries` rows render with sizes, and clicking *Open folder* calls `commands.revealHygienePath(target.rootPath)`.
4. `project_artifacts_stale_vs_all_toggle_updates_subtotals_and_prunes_hidden_active_selection` *(Review Focus #5)* — with 1 stale artifact (`isStale: true`, 200 MB) and 1 active artifact (`isStale: false`, 5 GB): default view hides the active artifact and displays stale subtotal only; clicking *Show all* reveals the active artifact with an `Active` badge, updates the displayed subtotal, allows selecting it, and toggling back to *Stale* prunes the hidden active artifact from selection so Clean cannot delete it.
5. `space_radar_is_strictly_read_only_with_copy_command_and_open_folder` — verifies Tool-Managed (`pnpm store prune`) and Heavy Folder items render zero checkboxes, clicking *Copy command* calls `navigator.clipboard.writeText("pnpm store prune")`, and clicking *Open folder* calls `commands.revealHygienePath(item.path)`.
6. `clean_confirm_dialog_shows_recycle_bin_space_note_for_large_cleanups_while_keeping_safe_default` — triggers Clean with `>= 1 GiB` or project artifacts; asserts `Bypass Recycle Bin` checkbox starts unchecked and the Recycle Bin disk-space notice is visible.
7. `palette_clean_safe_and_clean_radar_work_even_with_controlled_active_tab` *(Review Focus #5)* — renders `HygieneView` with controlled `activeTab="caches"` and `onTabChange={vi.fn()}` (matching `AppShell`!) and passes `initialQuery="clean:safe"` then `initialQuery="clean:radar"`, verifying `scanHygieneCaches` receives the exact `CacheScanOptions` and switches the `SegmentedControl` tier filter cleanly.

- [ ] **Step 2: Run HygieneView tests to verify they fail**

Run: `pnpm test src/modules/hygiene/HygieneView.test.tsx`
Expected: FAIL.

- [ ] **Step 3: Implement the 4 new subcomponents and update `CleanConfirmDialog`, `CacheCleanerTab`, and `HygieneView`**

Implement each component cleanly following `DESIGN.md`:
- `StorageOverviewStrip.tsx`
- `CacheTargetRow.tsx`
- `SpaceRadarSection.tsx`
- `ScannerSettingsPanel.tsx`
- `CleanConfirmDialog.tsx`
- `CacheCleanerTab.tsx` (wires `SegmentedControl` tier views, `Select All Safe`, collapsed empty disclosure per tier, `Stale >= Nd` / `Show all` artifact toggle with active-selection pruning and live visible subtotals, Space Radar toggle, and `ScannerSettingsPanel`)
- `HygieneView.tsx` (wires unconditional render-time `prevNav` `tierFilter` sync for `clean:safe` / `clean:radar` / `clean:all` / `clean:<id>`, exact per-query `CacheScanOptions`, `storageOverview`, `revealPath`, `openRecycleBin`, and `onSelectSafeTargets`).

- [ ] **Step 4: Run all 9 sequential verification gates**

Run Frontend gates sequentially first, then Rust gates sequentially (avoiding NTFS/Defender contention):
```powershell
pnpm typecheck
if ($LASTEXITCODE -eq 0) { pnpm lint }
if ($LASTEXITCODE -eq 0) { pnpm test }
if ($LASTEXITCODE -eq 0) { pnpm build }
if ($LASTEXITCODE -eq 0) { pnpm verify:safe-bundle }
```
Then Rust gates:
```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml --check
if ($LASTEXITCODE -eq 0) { cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings }
if ($LASTEXITCODE -eq 0) { cargo test --manifest-path src-tauri/Cargo.toml }
if ($LASTEXITCODE -eq 0) { cargo build --manifest-path src-tauri/Cargo.toml }
```
Expected: ALL 9 gates green with 0 warnings, 0 stderr warnings in Vitest, 0 `proptest-regressions/` files.

- [ ] **Step 5: Commit Task 8**

```powershell
git add src/modules/hygiene/
git commit -m "feat(hygiene): build Swiss Precision Foundry 3-layer Cache Cleaner UI and Space Radar"
```

---

## Post-Implementation Verification Checklist
- [ ] All 9 automated gates pass cleanly on final HEAD.
- [ ] `git status --short` is clean (zero scratch files or `proptest-regressions/`).
- [ ] Manual smoke check via `pnpm tauri dev`: verify live `C:\` & Recycle Bin readout, fast Curated + Space Radar scan on live Windows machine, expandable Top-5 preview, *Open Folder* in Explorer, *Copy command* on `pnpm store prune`, *Select All Safe* selects Tier 1 only, and clean dry-run → Recycle Bin cleanup + `AuditLog` entry.
