# Cache Cleaner v2 — Trusted 3-Layer Hygiene Engine

- **Date:** 2026-12-08
- **Status:** Approved
- **Module Scope:** `hygiene` (`src-tauri/src/modules/hygiene/`, `src-tauri/src/core/platform/hygiene.rs`, `src-tauri/src/core/config.rs`, `src-tauri/src/ipc/commands.rs`, `src/modules/hygiene/`, `src/app/palette/commandParser.ts`)
- **Related ADR:** [ADR-0002](../../adr/0002-three-tier-hygiene-and-space-radar.md)

---

## 1. Intent & Why

Cache Cleaner is expected to be one of the most frequently used daily tools in Caliber. Currently (Milestone 2.5), it has a hardened filesystem safety engine (`path_guard`, symlink/junction blocking, Recycle Bin default, `AuditLog`), but its practical coverage and decision transparency are still minimal:

1. It only scans 9 hardcoded cache targets and 2 project artifact types (`node_modules`, `target`), missing major real-world Windows developer space consumers (IDE `.vsix` caches, browser caches, `uv`, `go-build`, `sccache`, `ms-playwright`, `.nuget\packages`, `.venv`, `.next`, `.NET bin/obj`, `.pnpm-store` inside stale worktrees).
2. It places `%LOCALAPPDATA%\pnpm\store` in the direct Recycle Bin deletion list even though `pnpm` relies on NTFS hard links — naive deletion reports inflated reclaimable bytes (hard-linked inodes are not freed on disk), destroys offline deduplication, and pushes tens of thousands of tiny files into the Recycle Bin.
3. It lacks a trust hierarchy separating zero-risk instant cleanup from high-rebuild-cost caches and read-only space discovery, forcing users to fall back to ad-hoc PowerShell scripts or AI agents to discover unexpected multi-gigabyte folders on drive `C:`.
4. It does not surface system drive free space or current Recycle Bin occupancy, creating confusion when cleaning multi-gigabyte build folders into the Recycle Bin does not immediately increase drive `C:` free space.
5. Backend `samplePaths` are collected but unused on the UI, empty/not-installed targets clutter the list, and users cannot open a folder in File Explorer directly from Cache Cleaner to inspect it before deleting.

This design upgrades `hygiene`'s Cache Cleaner into a **Trusted 3-Layer Hygiene Engine** that is completely dynamic, machine-agnostic (zero hardcoded personal paths or machine-specific app names), fast, and safe by construction.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- **3-Tier Trust Model:** Separate disk hygiene into:
  - **Tier 1 (`safe`):** Zero-risk, fast-rebuilding caches eligible for one-click *"Select All Safe"*.
  - **Tier 2 (`review`):** System-safe caches and manifest-verified project artifacts with meaningful rebuild/redownload cost; never auto-selected.
  - **Tier 3 (`Space Radar` — Read-Only):** Tool-managed stores (`pnpm` global store, Docker/WSL `.vhdx`) and unexpected heavy folders/installers discovered dynamically across user-owned areas; strictly inspect-only with zero backend deletion path.
- **Immediate Storage Context:** Show system drive capacity (`Used / Total / Free`) and live Recycle Bin size/count via lightweight Win32 APIs before any scan runs.
- **Radical Pre-Delete Transparency:** Every populated item supports expandable Top-5 heaviest child preview, plain-English deletion impact, and one-click *Open in File Explorer*.
- **Accurate & Safe Cleaning Mechanics:** Protect fresh `%TEMP%` files with a configurable age guard (default 24h), measure sparse/VHDX files using physical size on disk (`GetCompressedFileSizeW`), avoid double-counting between tiers, and eliminate unsafe raw deletion of global `pnpm\store`.
- **Calm, High-Signal UX:** Follow `DESIGN.md` (*Swiss Precision Foundry*) — hide empty/not-installed targets behind a compact disclosure row, keep typography tabular, and preserve all 5 UI states (`loading`, `ready`, `empty`, `degraded`, `error`).

### Non-Goals
- Full-drive `C:\` tree analyzer / NTFS MFT raw scanner (intentionally deferred to v1.2 in `PRODUCT.md`).
- Executing third-party CLIs (`pnpm`, `docker`, `cargo`, `wsl`) as subprocesses from Caliber; Caliber copies canonical commands for the user instead.
- Registry cleaning, browser cookie/history/password wiping, or UAC-elevated system folder cleaning (`WinSxS`, `SoftwareDistribution`, `C:\Windows\Temp`).
- Automatic scheduled background cleanup.

### Anti-Goals (Failure Conditions)
- Deleting or corrupting user settings, browser sessions/cookies, IDE extensions/workspace storage, or active project source files.
- Hardcoding any machine-local usernames, personal folders, or niche personal app names.
- Hanging or exhausting I/O on huge directory trees (`Packages`, `Programs`, `OneDrive`, `Documents`, deep symlink cycles).
- Silently bypassing the Recycle Bin without explicit user opt-in in the confirmation dialog.

---

## 3. Hard Constraints & Architectural Invariants

All changes must uphold Caliber's non-negotiable invariants (`AGENTS.md`, `docs/ARCHITECTURE.md`, `docs/ENGINEERING_RULES.md`, `DESIGN.md`):

- **Module isolation:** Stay strictly inside `modules/hygiene`, `core/platform/hygiene.rs`, `core/config.rs`, `ipc/`, and `src/app/palette/commandParser.ts`. Zero imports from `modules/processes` or other sibling modules.
- **Zero-cost when disabled:** All scans and storage queries are strictly on-demand; zero background threads, timers, or OS handles when Hygiene is disabled or idle.
- **Standard User & zero kernel drivers:** Only Standard User Win32 APIs (`GetDiskFreeSpaceExW`, `SHQueryRecycleBinW`, `GetCompressedFileSizeW`, `SHOpenFolderAndSelectItems`, `ShellExecuteW`).
- **Isolated `unsafe`:** All Win32 FFI lives exclusively in `src-tauri/src/core/platform/hygiene.rs` (or a small shared shell helper in `core/platform/`) with `// SAFETY:` comments, behind the `HygienePlatform` trait so unit/failure-mode/property tests run deterministically on `TempDir` sandboxes.
- **Contract-first IPC:** All IPC structs must remain serde-symmetric for `tauri-specta` (`disable_serde_phases`) and use `f64` for byte counts (`BigIntExportBehavior::Fail`). Never hand-edit `src/shared/ipc/bindings.ts`.
- **Safe deletion:** Canonical path validation + reparse-point rejection before scan and immediately before delete; Recycle Bin default; `AuditLog` entry for every clean action; zero delete path for Space Radar items.
- **Config versioning:** Bump `CONFIG_SCHEMA_VERSION` from `3` to `4` with deterministic `v3 -> v4` migration and backward-compatibility fixture tests.
- **UI copy:** Plain, calm English without Win32 jargon (`HRESULT`, `REPARSE_POINT`, `SHQueryRecycleBinW`, etc.).

---

## 4. Approaches Considered

| Option | Summary | Trade-offs |
| :--- | :--- | :--- |
| **Option A: Curated 2-Tier Cleaner** | Expand allowlist to ~25 targets (`Safe` + `Review`), expand project artifacts, add Drive `C:` overview and Explorer reveal. | Fast (~1s) and tightly bounded, but blind to unexpected large folders outside the allowlist (old backups, unfamiliar apps, large downloads, Docker VHDX). |
| **Option B: 3-Tier Cleaner + Broad Space Radar** | Option A + read-only Space Radar across user profile and AppData. | Solves unexpected disk bloat discovery, but naive user-profile walks risk slow scans, OneDrive/sparse phantom sizes, `Packages`/`Programs` noise, and unsafe raw `pnpm\store` deletion. |
| **Option C: Full-Drive `C:\` Analyzer** | Walk entire `C:\` tree to show drive-wide breakdown. | Slow under Standard User (no raw MFT access), heavy `Access Denied` noise in `C:\Windows`, duplicates v1.2 roadmap scope. |
| **Option B+ (Selected): Trusted 3-Layer Hygiene Engine** | Refined Option B addressing 5 adversarial failure modes: (1) move global `pnpm\store` & Docker/WSL to Read-Only Tool-Managed with copy-command; (2) show live Recycle Bin occupancy on the Drive `C:` strip; (3) bound & denylist-filter Space Radar using physical size-on-disk and strict deduplication against Tiers 1–2; (4) add 24h `%TEMP%` age guard and strict pure-cache-only IDE/browser paths; (5) collapse empty/missing targets and add expandable Top-5 drill-down + Explorer reveal. | Delivers maximum real-world daily utility on any Windows dev machine while strictly strengthening safety invariants and keeping scan latency bounded. |

---

## 5. Detailed Technical Design

### 5.1 System Drive & Recycle Bin Telemetry

Loaded immediately when the Cache Cleaner tab opens (and refreshed after cleanup), without performing any directory walk:

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DriveStorageOverview {
    pub drive_root: String,            // e.g. "C:\\"
    pub total_bytes: f64,
    pub free_bytes: f64,
    pub used_bytes: f64,
    pub recycle_bin_bytes: f64,
    pub recycle_bin_items: u32,
    pub captured_at: String,           // RFC 3339 UTC
}
```

- **Win32 implementation (`core/platform/hygiene.rs`):**
  - Requires adding `"Win32_Storage_FileSystem"` to `windows` crate features in `src-tauri/Cargo.toml`.
  - System drive resolved from `%SystemDrive%` (fallback `C:`), normalized to `<drive>:\`.
  - `GetDiskFreeSpaceExW` returns `total_bytes` and `free_bytes` (`used_bytes = total.saturating_sub(free)`).
  - `SHQueryRecycleBinW` queried with `PCWSTR::null()` (all volumes, matching Windows `shell:RecycleBinFolder` so deletions on `D:\` project roots are accurately reflected; `SHQUERYRBINFO.cbSize` initialized explicitly, `i64Size`/`i64NumItems` clamped `>= 0` before converting to `f64`/`u32`). If `SHQueryRecycleBinW` fails, degrade gracefully to `0` bytes / `0` items without failing the entire overview.
- **Open Recycle Bin:** `open_recycle_bin` IPC command invokes STA COM (`COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE`) `ShellExecuteW` with `"open"` and `"shell:RecycleBinFolder"` (zero user-supplied input; checks `(ret.0 as isize) > 32`).

### 5.2 Tier 1 (`safe`) & Tier 2 (`review`) Curated Targets

#### Data Model Evolution (`src-tauri/src/modules/hygiene/types.rs` & `core/platform/hygiene.rs`)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CacheSafetyTier {
    Safe,
    Review,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum CacheCategory {
    System,
    Browser,
    Ide,
    Developer,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheEntryPreview {
    pub name: String,
    pub path: String,
    pub bytes: f64,
    pub is_dir: bool,
    pub days_since_modified: u32,
}
```

`KnownCacheSpec` evolves from a single `root_path` to support multi-root curated targets (e.g., Chromium browsers with multiple profiles or an IDE's multiple pure cache subfolders) while keeping every single root independently validated through `path_guard`:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownCacheSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    pub impact: String,
    pub tier: CacheSafetyTier,
    pub category: CacheCategory,
    /// Display root shown in UI and opened by default when revealing the target.
    pub display_path: PathBuf,
    /// One or more exact allowlisted directories whose immediate children may be cleaned.
    pub roots: Vec<PathBuf>,
    /// Optional minimum file age in hours (e.g. `Some(config.temp_min_age_hours)` for `windows_temp`).
    pub min_age_hours: Option<u32>,
}
```

`CacheTargetSummary` replaces the unused `sample_paths: Vec<String>` with structured preview and trust metadata:

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheTargetSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub impact: String,
    pub tier: CacheSafetyTier,
    pub category: CacheCategory,
    pub root_path: String,
    pub exists: bool,
    pub file_count: u32,
    pub total_bytes: f64,
    pub top_entries: Vec<CacheEntryPreview>, // Top 5 heaviest immediate children
    pub reparse_skipped_count: u32,
    pub min_age_hours: Option<u32>,
    pub skipped_recent_count: u32,
}
```

#### Curated Target Catalog (All Dynamically Resolved from Standard Env Vars)

**Tier 1 — `Safe` (Zero-risk, fast-rebuilding, eligible for *Select All Safe*):**

| ID | Category | Dynamic Path Resolution | Notes / Safety Rule |
| :--- | :--- | :--- | :--- |
| `windows_temp` | `System` | `%TEMP%` | Respects `config.temp_min_age_hours` (default `24`). Immediate child files or directories whose latest modification time (checked on the item itself; for directories, bounded check up to depth 2) is newer than `min_age_hours` are skipped and counted in `skipped_recent_count`. |
| `windows_crash_dumps` | `System` | `%LOCALAPPDATA%\CrashDumps` | Windows user-mode `.dmp` crash files. |
| `ide_vsix_<slug>` | `Ide` | Dynamically discovered under `%APPDATA%\<IDE>\CachedExtensionVSIXs` for known Chromium-IDE directories (`Code`, `Code - Insiders`, `Cursor`, `Windsurf`, `Antigravity`, `Antigravity IDE` — slug normalized to lowercase ASCII with non-alphanumeric runs collapsed to `_`) — emitted only when the non-reparse parent IDE folder exists | Only `.vsix` installer archives; never touches installed extensions, settings, or workspace data. Intermediate parent dirs must be non-reparse. |
| `ide_cache_<slug>` | `Ide` | Same detected non-reparse IDEs, strictly allowlisting ONLY `CachedData`, `Cache\Cache_Data`, `Code Cache`, `GPUCache` | Emitted only when the non-reparse IDE folder exists. Never touches `User`, `globalStorage`, `workspaceStorage`, or `Local Storage`. |
| `browser_<slug>` | `Browser` | Dynamically discovered Chromium browsers (`Google\Chrome`, `Microsoft\Edge`, `BraveSoftware\Brave-Browser`, `Vivaldi`) under `%LOCALAPPDATA%\<Browser>\User Data`: validates every intermediate segment is non-reparse, enumerates non-reparse `Default` and `Profile *` dirs, and allowlists ONLY `Cache\Cache_Data`, `Code Cache`, `GPUCache`; plus Firefox (`%LOCALAPPDATA%\Mozilla\Firefox\Profiles\*\cache2` with non-reparse profile dirs) | Emitted only when non-reparse browser data dir exists. Strictly zero access to `Cookies`, `Network`, `Login Data`, `Bookmarks`, `Local Storage`, `IndexedDB`, `Sessions`. Locked files while browser is open are skipped calmly. |
| `discord_cache` | `System` | `%APPDATA%\discord` → strictly `Cache\Cache_Data`, `Code Cache`, `GPUCache` | Emitted only if Discord folder exists. |
| `npm_cache` | `Developer` | `%LOCALAPPDATA%\npm-cache` (fallback `%APPDATA%\npm-cache`) | Existing ID preserved. |
| `pip_cache` | `Developer` | `%LOCALAPPDATA%\pip\Cache` | Existing ID preserved. |
| `nuget_cache` | `Developer` | `%LOCALAPPDATA%\NuGet\v3-cache` | Existing ID preserved (HTTP index cache only). |
| `uv_cache` | `Developer` | `%LOCALAPPDATA%\uv\cache` | Python `uv` cache. |
| `yarn_cache` | `Developer` | `%LOCALAPPDATA%\Yarn\Cache` | Yarn cache. |
| `bun_cache` | `Developer` | `%USERPROFILE%\.bun\install\cache` | Bun package download cache. |
| `go_build_cache` | `Developer` | `%LOCALAPPDATA%\go-build` | Go compiler build cache. |
| `sccache` | `Developer` | `%LOCALAPPDATA%\Mozilla\sccache` | Shared Rust/C++ compiler cache. |

**Tier 2 — `Review` (Safe for OS, notable rebuild/redownload cost — NEVER auto-selected):**

| ID | Category | Dynamic Path Resolution | Impact Note |
| :--- | :--- | :--- | :--- |
| `directx_shaders` | `System` | `%LOCALAPPDATA%\D3DSCache` | Existing ID preserved. Games/apps recompile shaders on next launch. |
| `nvidia_shaders` | `System` | Existing subset of `%LOCALAPPDATA%\NVIDIA\DXCache`, `%LOCALAPPDATA%\NVIDIA\GLCache`, `%LOCALAPPDATA%\NVIDIA Corporation\NV_Cache` | Emitted when at least one NVIDIA shader dir exists. |
| `amd_shaders` | `System` | Existing subset of `%LOCALAPPDATA%\AMD\DxCache`, `%LOCALAPPDATA%\AMD\GLCache` | Emitted when at least one AMD shader dir exists. |
| `intel_shaders` | `System` | `%LOCALAPPDATA%\Intel\ShaderCache` | Emitted when folder exists. |
| `cargo_cache` | `Developer` | `%CARGO_HOME%\registry\cache` (fallback `%USERPROFILE%\.cargo\registry\cache`) | Existing ID preserved. Downloaded `.crate` archives. |
| `cargo_src` | `Developer` | `%CARGO_HOME%\registry\src` and `%CARGO_HOME%\git\checkouts` | Extracted Rust dependency sources; Cargo re-extracts/re-fetches on next build. |
| `nuget_packages` | `Developer` | `%USERPROFILE%\.nuget\packages` | Global NuGet package store; `dotnet restore` re-downloads on next build. |
| `playwright_browsers` | `Developer` | `%LOCALAPPDATA%\ms-playwright` | Downloaded browser binaries for Playwright tests; requires `playwright install` to restore. |
| `gradle_caches` | `Developer` | `%USERPROFILE%\.gradle\caches` | Gradle dependency/build caches; re-downloads on next Gradle build. |
| `maven_repository` | `Developer` | `%USERPROFILE%\.m2\repository` | Local Maven repository; re-downloads on next Maven build. |
| `ai_model_caches` | `Developer` | Existing subset of `%USERPROFILE%\.cache\huggingface`, `%USERPROFILE%\.cache\torch` | Emitted when present. Re-downloading model weights may consume several gigabytes. |

> **Important Change from M2.5:** `pnpm_store` (`%LOCALAPPDATA%\pnpm\store`) is intentionally **removed** from the direct-deletion `KnownCacheSpec` allowlist and moved into **Tier 3 Tool-Managed Stores** (Section 5.4) so it cannot be naively dumped into the Recycle Bin. Any IPC call attempting `clean_hygiene_caches` with `"pnpm_store"` is rejected with `ErrorCode::PathNotAllowed`.

#### Age Guard Semantics (`windows_temp`)
- When `spec.min_age_hours` is `Some(hours)` and `hours > 0`, both **scan** and **clean** apply the exact same age check (`is_entry_recent(path, meta, min_age_hours, now)`):
  - For a file: `now.duration_since(modified) < Duration::from_secs(hours * 3600)`.
  - For a directory: recent if the directory's own `modified` timestamp OR any child entry's `modified` timestamp (bounded check up to depth 2 so active nested temp subfolders like `%TEMP%\tool\sub\active.tmp` are protected without deep walks) is within `hours`.
  - If `modified` is in the future, metadata is unreadable, or `fs::read_dir` returns an error (`PermissionDenied`), treat as recent (fail-closed: skip rather than delete).
- This guarantees the dry-run byte total matches what `clean_caches` will actually remove.

#### Multi-Root Cleanup Safety
- Every multi-root target sets `display_path` to its natural parent container (e.g. `%APPDATA%\Code` for `ide_cache_code`) or its first existing root (e.g. for `nvidia_shaders`, `amd_shaders`, `cargo_src`, `ai_model_caches`) so `display_path` resolves reliably when `exists == true`.
- `clean_caches` pre-validates all requested `target_ids` (rejecting unknown IDs before deleting anything) and deduplicates both `target_ids` (case-insensitively) and `artifact_paths` (canonically).
- When cleaning a `KnownCacheSpec` with multiple `roots`, Caliber iterates each root, skips `NotFound`, validates `validate_allowlisted_root(&root)` (recording a per-root failure/skip in `CleanAccumulator` rather than aborting mid-run if a later root became invalid), enumerates immediate children, skips `metadata_is_cloud_or_reparse` (matching scan parity so cloud placeholders are never hydrated or deleted), enforces `min_age_hours` if configured, and validates every child via `validate_candidate_under_canonical_root(&canon_root, &child)` twice (at measurement and immediately before deletion) before sending to Recycle Bin (default) or permanent deletion.
- `top_entries` collects the top 5 heaviest non-empty (`bytes > 0`) immediate eligible children across all roots of the target during the scan pass (no extra filesystem walk). For multi-root specs, `CacheEntryPreview.name` is formatted relative to `spec.display_path` (or `<root_leaf>\<child_name>` when roots span different parents) so entries across profiles/subfolders remain clearly distinguishable.

---

### 5.3 Expanded Project Artifacts Scanner (Tier 2 — Review)

Strictly confined to user-configured `config.project_scan_roots` (`validate_allowlisted_root`). Every artifact kind requires a verified sibling manifest before it can be reported **or** cleaned:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum ProjectArtifactKind {
    NodeModules,
    CargoTarget,
    PythonVenv,
    NextBuild,
    NuxtBuild,
    DotnetBuild,
    LocalPnpmStore,
}
```

| Artifact Directory Name (case-insensitive) | Kind | Required Sibling Manifest in Parent Dir |
| :--- | :--- | :--- |
| `node_modules` | `NodeModules` | `package.json` |
| `target` | `CargoTarget` | `Cargo.toml` |
| `.venv` or `venv` | `PythonVenv` | `pyproject.toml`, `requirements.txt`, or `Pipfile` |
| `.next` | `NextBuild` | `package.json` |
| `.nuxt` | `NuxtBuild` | `package.json` |
| `bin` or `obj` | `DotnetBuild` | Any sibling `*.csproj`, `*.fsproj`, or `*.vbproj` file |
| `.pnpm-store` | `LocalPnpmStore` | `package.json` (regular non-reparse file — restricts deletion strictly to project/worktree-local stores, never shared volume/workspace stores like `D:\.pnpm-store` or `D:\Dev\.pnpm-store`), **and** never equal to or under `%PNPM_HOME%\store` or `%LOCALAPPDATA%\pnpm\store` |

- **Manifest integrity:** Every required sibling manifest check must verify `!metadata_is_cloud_or_reparse(&meta) && meta.is_file()` (never bare `.exists()`).
- **Never recurse** into any recognized artifact directory (whether matched or unmarked) or VCS/build directories (`.git`, `.hg`, `.svn`, `dist`, `build`, `vendor`, `__pycache__`, `.gradle`, `.vs`). Note: `.venv` and `.next` are handled by the artifact matcher, not the skip list.
- **Root deduplication:** Prune redundant nested `project_scan_roots` (e.g. `C:\Dev\sub` when `C:\Dev` is already configured) and deduplicate discovered artifacts by normalized canonical path before summing so overlapping roots never double-count bytes or emit duplicate rows.
- **Stale vs. Active visibility:** `discover_project_artifacts` returns **all** matched non-empty (`total_bytes > 0`) artifacts found under `project_scan_roots`, skipping `metadata_is_cloud_or_reparse` entries during walks. Each carries `days_since_modified: u32` (computed from freshest project activity marker: `package.json`, `Cargo.toml`, `pyproject.toml`, `requirements.txt`, `Pipfile`, `*.csproj`/`*.fsproj`/`*.vbproj`, lockfiles including `pnpm-lock.yaml`, `package-lock.json`, `yarn.lock`, `bun.lock`, `bun.lockb`, `Cargo.lock`, `uv.lock`, `poetry.lock`, `src`, or the artifact dir itself) and `is_stale: bool` (`days_since_modified >= config.stale_days`).
  - **Subtotal accounting (architectural call):** `CacheScanReport.total_review_bytes` (and `total_reclaimable_bytes = total_safe_bytes + total_review_bytes`) sums **only Tier 2 curated caches plus `is_stale == true` project artifacts**, never active builds. `CacheScanReport` also exposes `total_active_artifact_bytes: f64` separately.
  - Frontend defaults to showing **Stale (`>= N days`)** artifacts (matching `totalReviewBytes` exactly) and provides a one-click toggle to **Show all (`M` active)** with zero re-scan — updating displayed section subtotals dynamically from the visible rows. Switching back to **Stale only** automatically clears any selected active (`!isStale`) artifact paths so hidden active folders can never be silently deleted.
- **`clean_caches` validation:** Enforces the exact same directory-name + regular-file sibling-manifest + global-pnpm-store exclusion + `validate_candidate_under_canonical_root` checks for all 7 kinds before deletion, both before measurement and immediately before dispatch.

---

### 5.4 Tier 3: Space Radar (Strictly Read-Only — Zero Delete Path)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum RadarItemKind {
    ToolManaged,
    AppData,
    DotfileData,
    BackupFolder,
    LargeInstaller,
    VirtualDisk,
    CustomRootItem,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpaceRadarItem {
    pub id: String,
    pub name: String,
    pub path: String,
    pub bytes: f64,
    pub file_count: u32,
    pub kind: RadarItemKind,
    pub reason: String,
    pub recommended_command: Option<String>,
    pub days_since_modified: u32,
    pub truncated: bool,
}
```

#### Part A — Tool-Managed Stores (Always Checked When Space Radar Is Enabled)
*(Architectural call: Part A items are **exempt** from both `config.radar_threshold_mb` and the `MAX_RADAR_PART_B_ITEMS = 30` cutoff. Any Part A store that exists with `bytes > 0` is always emitted in its dedicated `Tool-Managed` subsection so commands like `clean pnpm` always surface the store regardless of size or how many Part B folders exist.)*

1. **Global `pnpm` Store** (`%PNPM_HOME%\store` if set, else `%LOCALAPPDATA%\pnpm\store`):
   - Measures size & file count (bounded), `kind: ToolManaged`, `recommended_command: Some("pnpm store prune")`, `reason: "Shared via hard links. Prune unused packages with pnpm instead of deleting the folder directly."`
2. **Docker Desktop Virtual Disks** (`%LOCALAPPDATA%\Docker\wsl`):
   - Walks `.vhdx` files using physical size on disk (`GetCompressedFileSizeW`), `kind: ToolManaged`, `recommended_command: Some("docker system prune")`, `reason: "Docker Desktop WSL virtual disk. Compact or prune safely through Docker CLI."`
3. **WSL Distribution Disks** (shallow inspection of `%LOCALAPPDATA%\Packages\*\LocalState\*.vhdx` — only checks `LocalState` directly under each immediate package folder, never deep-walking `Packages`):
   - Measures physical size on disk (`GetCompressedFileSizeW`), `kind: VirtualDisk`, `recommended_command: Some("wsl --shutdown")`, `reason: "WSL Linux virtual disk image. Manage or compact via WSL tools."`

#### Part B — Unexpected Heavy Folders & Installers (Dynamic, Zero Hardcoded Personal Apps)
Threshold: `config.radar_threshold_mb` (default `250 MB`) for folders; `min(config.radar_threshold_mb, 100 MB)` for large installers in `Downloads` so lowering `radar_threshold_mb` below `100 MB` behaves consistently. Top-`MAX_RADAR_PART_B_ITEMS = 30` cutoff applies **only to Part B** items (sorted descending by `bytes`, deduplicated by normalized canonical path).

1. **Deduplication Set (`excluded_paths`):** Before Space Radar runs, resolve the **full** Tier 1/2 `KnownCacheSpec` list once per scan and build a canonical normalized `excluded_paths: HashSet<String>` containing **strictly `spec.roots`** (never `spec.display_path`, so `%APPDATA%\Code` still surfaces non-cache heavy data!) plus Part A Tool-Managed roots (`pnpm_store`, `docker_wsl`). Canonicalize every Zone 1–5 root once (verifying non-reparse) before walking so 8.3 short paths (`ALICE~1`) always match `excluded_paths` cleanly and bytes are **never double-counted** between tiers.
2. **Scoped Read-Only Zones (Space Radar Denylist — Global `path_guard::is_forbidden_root` Unchanged):**
   - *(Architectural call: `path_guard::is_forbidden_root` is **not** modified to block `OneDrive`/`Pictures` or `Documents` subtrees so existing users with `project_scan_roots` under `Documents\Projects` or `OneDrive\Dev` are never broken. Instead, Space Radar enforces its own scoped denylist inside `radar.rs`.)*
   - **Zone 1 — `%LOCALAPPDATA%` immediate children:** Skip `Programs`, `Packages`, `Microsoft`, `Temp`, `ElevatedDiagnostics`, `PlaceholderTileLogoFolder`, `ConnectedDevicesPlatform`, `Comms`, `Publishers`, plus any path in `excluded_paths`.
   - **Zone 2 — `%APPDATA%` immediate children:** Skip `Microsoft`, plus any path in `excluded_paths`. (For IDEs whose pure caches are covered in Tier 1, walking their `%APPDATA%\<IDE>` folder automatically skips the Tier 1 cache subdirs via `excluded_paths`, so Space Radar only surfaces the IDE folder if its *remaining* non-cache data exceeds threshold!)
   - **Zone 3 — `%USERPROFILE%` dotfiles (`.*` directories):** *(Architectural call for deterministic traversal & zero double-counting:)*
     - An explicit allowlist of XDG/container dotfiles — `[".config", ".cache", ".local"]` — drills **1 level deeper**: each immediate non-excluded child directory is evaluated independently (with its own `MAX_RADAR_ENTRIES_PER_ITEM = 150_000` budget and an aggregate container cap of `MAX_RADAR_CONTAINER_ENTRIES = 300_000`, display name `<container>/<child>`, e.g. `.config/old-backup`). Any remaining un-emitted non-excluded content inside the container (loose files + sub-threshold child directories) is summed separately (propagating `truncated = true` if any sub-threshold child or the container cap truncated); if that remainder alone totals `>= radar_threshold_mb`, emit a single residual item named `<container> (other)` (otherwise omit it) — guaranteeing zero double-counting and zero dropped gigabytes.
     - All other `.*` directories under `%USERPROFILE%` (e.g. `.vscode`, `.rustup`, `.ollama`, `.gemini`, `.codex`) are evaluated at the dotfile root level (skipping any `excluded_paths` subdirs such as `.cargo\registry\cache`), avoiding noisy splits of toolchains/extensions.
     - Classify any emitted folder whose name contains `backup`, `.bak`, `.old`, or `-old` (case-insensitive) as `BackupFolder`, otherwise `DotfileData`.
   - **Zone 4 — `Downloads` Large Installers & Archives:** Shallow scan (max depth 2, bounded by `MAX_RADAR_ENTRIES_PER_ITEM`) of `%USERPROFILE%\Downloads` (or Known Folder `FOLDERID_Downloads` when available) for regular non-cloud files `>= min(radar_threshold_mb, 100 MB)` with extensions `.exe`, `.msi`, `.msix`, `.iso`, `.img`, `.zip`, `.7z`, `.rar` → `kind: LargeInstaller`. Never scans personal documents/photos/videos.
   - **Zone 5 — User-Pinned Extra Radar Roots (`config.radar_extra_roots`, e.g. `C:\tmp`):** Validated via `validate_allowlisted_root` **plus** Space Radar's personal-root denylist (subtree-blocks `%USERPROFILE%\OneDrive`, `OneDrive`/`OneDriveConsumer`/`OneDriveCommercial` env roots, and `%USERPROFILE%\{Pictures,Videos,Music}`; exact-blocks `Documents`/`Desktop` via `validate_allowlisted_root`). Prunes redundant nested extra roots, skips roots already covered by Zones 1–4, and scans immediate child directories **and** immediate child regular files, reporting any item `>= radar_threshold_mb` as `kind: CustomRootItem`. Blocked or invalid extra roots emit warnings into `CacheScanReport.warnings`.
3. **Performance & Cloud-File Safeguards:**
   - Skip all entries with `FILE_ATTRIBUTE_REPARSE_POINT`, `FILE_ATTRIBUTE_OFFLINE`, `FILE_ATTRIBUTE_RECALL_ON_OPEN`, or `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` (protects against symlinks, junctions, and OneDrive Files On-Demand cloud placeholders).
   - Use `GetCompressedFileSizeW` (passing cached `dwFileAttributes` from `WIN32_FIND_DATAW` to avoid extra syscalls, with `SetLastError(NO_ERROR)` before the call) for files with `FILE_ATTRIBUTE_SPARSE_FILE`, `FILE_ATTRIBUTE_COMPRESSED`, or `.vhdx` extension to avoid phantom logical sizes.
   - Bound every radar candidate walk to `MAX_RADAR_DEPTH = 16` and `MAX_RADAR_ENTRIES_PER_ITEM = 150_000`; if hit, stop walking that candidate cleanly and set `truncated: true`.
   - Flatten Part B candidates into a single slice walked by a single `map_bounded_parallel` pool (no nested parallel thread pools).
   - Merge all emitted Part A items (sorted descending by `bytes`) followed by deduplicated top `MAX_RADAR_PART_B_ITEMS = 30` Part B items (sorted descending by `bytes`).
4. **Structural Read-Only Guarantee:** Space Radar items have **no** corresponding deletion parameter or code path in `clean_hygiene_caches`. Frontend renders only *Open Folder*, *Copy Path*, and (when present) *Copy Command*.

---

### 5.5 Configuration & Schema Migration (`v3 -> v4`)

Update `HygieneConfig` in `src-tauri/src/core/config.rs`:

```rust
pub const CONFIG_SCHEMA_VERSION: u32 = 4;
pub const DEFAULT_TEMP_MIN_AGE_HOURS: u32 = 24;
pub const DEFAULT_RADAR_THRESHOLD_MB: u32 = 250;
pub const MAX_RADAR_EXTRA_ROOTS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HygieneConfig {
    pub project_scan_roots: Vec<String>,
    pub stale_days: u32,
    pub temp_min_age_hours: u32,
    pub radar_threshold_mb: u32,
    pub radar_extra_roots: Vec<String>,
}
```

- `sanitized()` clamps:
  - `stale_days`: `1..=365`
  - `temp_min_age_hours`: `0..=168` (`0` disables age guard)
  - `radar_threshold_mb`: `50..=10_000`
  - `radar_extra_roots`: trimmed, deduplicated case-insensitively, capped at `10`
- `migrate_value` adds a `3 -> 4` migration branch: when `value["hygiene"]` is already a JSON object, inserts missing/null `tempMinAgeHours`, `radarThresholdMb`, `radarExtraRoots` with defaults and updates `schemaVersion` to `4`, preserving existing `projectScanRoots` and `staleDays` (if `value["hygiene"]` is missing or non-object on a v3 file, leaves it untouched so normal `ConfigCorrupt` backup recovery triggers instead of silently erasing corrupt data).
- Add unit tests verifying `v1 -> v4`, `v2 -> v4`, and `v3 -> v4` forward migrations plus corruption recovery, and update `core::config::tests::prop_tests` for schema v4 (`5..=100` future versions, v3/v4 `hygiene_strat`, `is_valid_hygiene_json`, and `assert_config_sanitized`).

---

### 5.6 IPC Surface & Command Palette Updates

#### Backend IPC (`src-tauri/src/ipc/commands.rs`)
1. `get_hygiene_storage_overview() -> Result<DriveStorageOverview, AppError>`
2. `scan_hygiene_caches(scan_options: CacheScanOptions) -> Result<CacheScanReport, AppError>` *(parameter named `scan_options`, never `options`, to avoid colliding with `tauri-specta`'s generated trailing `options?: InvokeOptions` parameter in `bindings.ts`)*
   ```rust
   #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
   #[serde(rename_all = "camelCase")]
   pub struct CacheScanOptions {
       pub target_ids: Option<Vec<String>>,
       pub include_project_artifacts: bool,
       pub include_space_radar: bool,
   }
   ```
   `CacheScanReport` gains `storage_overview: Option<DriveStorageOverview>`, `space_radar: Vec<SpaceRadarItem>`, `total_safe_bytes: f64`, `total_review_bytes: f64`, and `total_active_artifact_bytes: f64` (keeping `total_reclaimable_bytes = total_safe_bytes + total_review_bytes`, strictly equal to deletable Tier 1 + Tier 2 stale bytes — **never** inflating it with active builds or read-only Space Radar bytes!). Space Radar warnings are merged into `CacheScanReport.warnings`.
3. `clean_hygiene_caches(target_ids: Vec<String>, artifact_paths: Vec<String>, permanent: bool) -> Result<CleanCachesResult, AppError>` (contract unchanged).
4. `reveal_hygiene_path(path: String) -> Result<(), AppError>`:
   - *(Architectural call — Hygiene-scope containment without mutable scan state:)* Validates `HygieneModule` is active, `path` is non-empty, not drive-relative, not UNC (`\\server\share` or `\\?\UNC\`), no `..`, not a symlink/junction (and rejects any intermediate symlink/junction ancestor up to the matching allowed root; short-circuits ancestor walk when `candidate` equals the allowed root itself), exists on disk, canonicalizes cleanly, AND its canonical path is equal to or strictly inside at least one Hygiene domain root:
     - any current `KnownCacheSpec` `display_path` or `roots`,
     - any valid `config.project_scan_roots` or `config.radar_extra_roots` (filtered through `validate_allowlisted_root` so system roots like `C:\Windows` cannot be smuggled into config), or
     - any non-denylisted Space Radar zone root (`%LOCALAPPDATA%` excluding Zone 1 denylisted subdirs, `%APPDATA%` excluding `Microsoft`, `%USERPROFILE%\.*` non-reparse dotfiles matched lazily without enumerating all profile entries, `Downloads`, `%PNPM_HOME%\store`, `%LOCALAPPDATA%\pnpm\store`, `%LOCALAPPDATA%\Docker\wsl`, `%LOCALAPPDATA%\Packages\<pkg>\LocalState` matched lazily).
   - Rejects paths outside Hygiene scope (e.g. `C:\Windows\System32\...` or `%LOCALAPPDATA%\Microsoft\...`) with `ErrorCode::PathNotAllowed`.
   - Inside the STA COM thread (`COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE`), re-verifies non-reparse `symlink_metadata`: for verified directories, opens the folder in Windows File Explorer via `ShellExecuteW("explore", path)` (verifying `(ret.0 as isize) > 32`, never invoking executable files); for verified regular files, selects the file inside its parent folder via `SHOpenFolderAndSelectItems` (which highlights without executing).
5. `open_recycle_bin() -> Result<(), AppError>`:
   - Validates `HygieneModule` is active and opens `shell:RecycleBinFolder` via STA COM `ShellExecuteW` (verifying `(ret.0 as isize) > 32`).

#### Command Palette (`src/app/palette/commandParser.ts`) & Deep-Link Scan Options
- Preserve working presets & aliases: `clean cargo`, `clean temp`, `clean npm`, `clean pip`, `clean nuget`, `clean uv`, `clean shaders`, `clean all`.
- Add `clean safe` (scans all curated targets with `{ targetIds: null, includeProjectArtifacts: false, includeSpaceRadar: false }` and switches filter to `Safe`) and `clean radar` (runs `{ targetIds: null, includeProjectArtifacts: config.projectScanRoots.length > 0, includeSpaceRadar: true }` and switches filter to `Space Radar`).
- Update `clean pnpm` alias so instead of targeting the removed deletable `pnpm_store` ID, it runs a Space Radar inspection (`clean:radar`) with custom per-alias description *"Inspect pnpm store in Hygiene Space Radar (`pnpm store prune`)"* — zero broken commands.
- Targeted single-cache deep links (`clean cargo`, `clean temp`, `clean uv`, etc.) pass `{ targetIds: [id], includeProjectArtifacts: false, includeSpaceRadar: false }` and focus `All` so targeted scans stay instant. `clean all` passes `{ targetIds: null, includeProjectArtifacts: config.projectScanRoots.length > 0, includeSpaceRadar: true }` and focuses `All`.

---

### 5.7 Frontend UX & Visual Architecture (`src/modules/hygiene/`)

Follows `DESIGN.md` (*Swiss Precision Foundry*): neutral mineral surfaces, 1px optical hairlines, action-only Precision Cobalt accent, no eyebrow labels, no nested bordered cards, `tabular-nums` on every metric/byte count.

```text
┌──────────────────────────────────────────────────────────────────────────┐
│ C:\  405.1 / 475.9 GB (85.1%)  ·  70.8 GB free    Recycle Bin: 1.2 GB [↗]│
│ ██████████████████████████████████████░░░░░░                             │
├──────────────────────────────────────────────────────────────────────────┤
│ [Scan Caches (Dry Run)] [x] Project Folders [x] Space Radar [Select Safe] [Clean] │
├──────────────────────────────────────────────────────────────────────────┤
│ View: [ All | Safe · 5.4 GB | Review · 11.2 GB | Radar · 24.3 GB ]       │
├──────────────────────────────────────────────────────────────────────────┤
│ Safe Cleanup                                          5.42 GB · 4 active │
│  [x] VS Code Extension Installers   > 5 items  [↗]    4.52 GB · 42 files │
│      └─ Impact: Re-downloaded only if you reinstall an extension.        │
│      └─ (expanded) top 5 heaviest .vsix files with sizes & ages          │
│  [x] Windows User Temp (>24h guard) > 5 items  [↗]    412 MB · 83 files  │
│  ▸ 9 empty or not-installed safe targets hidden                          │
├──────────────────────────────────────────────────────────────────────────┤
│ Review Before Cleaning (Not auto-selected)           11.20 GB · 3 active │
│  [ ] Playwright Browsers            > 4 items  [↗]    1.32 GB · 4,812    │
│  [ ] Cargo Registry Cache           > 5 items  [↗]    890 MB · 612       │
│  Project Artifacts  [Stale >= 14d (2)] [Show all (5)]                    │
│  [ ] tsume  [target]  3d ago  (Active)         [↗]    5.07 GB · 18,402   │
├──────────────────────────────────────────────────────────────────────────┤
│ Space Radar · Read-Only (Never auto-deleted)         24.30 GB · 6 found  │
│  Tool-Managed                                                            │
│  • pnpm Global Store                [Copy: pnpm store prune] [↗] 11.8 GB │
│  • Docker Desktop WSL Disk          [Copy: docker system prune] [↗] 4.5GB│
│  Heavy Folders (>= 250 MB) & Installers (>= 100 MB)                      │
│  • <detected folder> [Backup]  81d ago          [Copy path] [↗]   3.58 GB│
│  • <detected folder> [App Data] 12d ago         [Copy path] [↗]   6.77 GB│
└──────────────────────────────────────────────────────────────────────────┘
```

#### Key Frontend Decisions
- **Drive Overview Strip:** Fetches `getHygieneStorageOverview` immediately when `Hygiene` is active and on the `caches` tab, and refreshes after every clean. Guards `totalBytes > 0` (avoiding `NaN%`), renders a calm inline unavailable/degraded fallback if the query fails without blocking scanning, and uses color + text dual encoding (amber `"Getting full"` when free space `< 15%`, crimson `"Low space"` when `< 8%`).
- **Tier Filter (`SegmentedControl`):** Uses Caliber's `SegmentedControl` (not `rounded-full` pills, respecting `DESIGN.md` Shapes) for `All | Safe | Review | Space Radar`.
- **Select All Safe:** Replaces `selectedTargetIds` with all populated Tier 1 `safe` target IDs (`exists && totalBytes > 0`) and clears `selectedArtifacts`, guaranteeing Review targets and project folders are never included.
- **Auto-Hide Empty/Missing Targets:** Targets with `!exists || totalBytes === 0` are collapsed into a single inline toggle row per tier (`"N empty or not-installed targets hidden"`), keeping the scan report scannable and calm. *Open in Explorer* is disabled when `!target.exists`.
- **Expandable Top-5 Drill-Down:** Clicking the disclosure button on any populated target row expands a recessed `--well` list (hairline `border-t`, zero nested bordered cards) of `topEntries` (relative name, age, size, keyed by `entry.path`).
- **Open Folder & Copy Command:** Every existing target, project artifact, and Space Radar item has a compact *Open in Explorer* icon button (`revealHygienePath`). Space Radar Tool-Managed items have a one-click *Copy Command* button (feature-detecting `navigator.clipboard?.writeText` with `try/catch` error notice and unmount-safe copied-state timer).
- **Large Cleanup Recycle Bin Notice (`CleanConfirmDialog`):** Uses accurate `"project folder(s)"` wording (highlighting active folders explicitly if any `!isStale` artifact is selected). When `estimatedBytes >= 1 GiB` or `artifactPaths.length > 0` and `permanent` is unchecked, renders a clear informational note explaining that items moved to Recycle Bin continue occupying drive space until the Recycle Bin is emptied, while keeping Recycle Bin as the unchecked safe default.
- **Settings Panel (`ScannerSettingsPanel`):** Compact grouped scanner settings (preserving all 5 `HygieneConfig` fields and unsaved numeric drafts across every save) containing:
  - `projectScanRoots` + `staleDays` (existing, preserved)
  - `tempMinAgeHours` (default `24`, with `0` = include recent files)
  - `radarThresholdMb` (default `250`) + `radarExtraRoots` (optional extra read-only folders like `C:\tmp`)

---

## 6. Testing & Verification Strategy

1. **Rust Unit & Failure-Mode Tests (`cargo test`, TempDir + Mock `HygienePlatform` only — never touching real user folders):**
   - `path_guard`: verify all 7 project artifact kinds enforce sibling manifest & canonical containment; verify `reveal_hygiene_path` rejects UNC, drive-relative, reparse points, intermediate junction ancestors, and out-of-scope system paths (e.g. `C:\Windows\...`).
   - `cache`: verify `min_age_hours` skips recent files consistently during both `scan` and `clean` (including future-timestamp fail-safe); verify multi-root `KnownCacheSpec` scans, aggregates `top_entries` sorted descending (capped at 5), and cleans every root safely; verify `"pnpm_store"` is rejected by `clean_caches` with `PathNotAllowed`; verify `total_review_bytes` excludes `!is_stale` active artifacts while `total_active_artifact_bytes` tracks them accurately.
   - `space_radar`: verify Part A Tool-Managed stores are exempt from `radar_threshold_mb` and `MAX_RADAR_PART_B_ITEMS = 30`; verify deduplication against Tier 1/2 canonical roots (strictly `spec.roots`, never `display_path` — zero double-counting); verify Space Radar denylist skips `Programs`/`Packages` in Zone 1 and subtree-blocks `OneDrive`/`Pictures`/`Videos`/`Music` (plus exact `Documents`/`Desktop`) in Zone 5 without altering `path_guard::is_forbidden_root`; verify cloud placeholder / reparse entries are skipped; verify `MAX_RADAR_ENTRIES_PER_ITEM` and `MAX_RADAR_CONTAINER_ENTRIES` set `truncated = true` cleanly; verify `.config`/`.cache`/`.local` 1-level-deeper surfacing + `<container> (other)` residual accounting and `BackupFolder` classification.
   - `config`: verify `v1 -> v4`, `v2 -> v4`, `v3 -> v4` forward migrations and `sanitized()` clamping for all new fields.
   - `ipc`: `ts_bindings_are_up_to_date` contract check.
2. **Frontend Tests (`pnpm test` / Vitest):**
   - `HygieneView.test.tsx`: verify Drive `C:` & Recycle Bin strip rendering, 3-tier grouping & filtering, *Select All Safe* selects ONLY Tier 1 `safe` targets (never Tier 2 `review`), collapsed empty targets disclosure, expandable Top-5 drill-down, Stale vs. All project artifact toggle, Space Radar read-only actions (Open Folder / Copy Command, zero checkboxes), large-cleanup Recycle Bin note in `CleanConfirmDialog`, and updated `HygieneConfig` persistence.
   - `commandParser.test.ts`: verify `clean safe`, `clean radar`, `clean pnpm`, and existing aliases.
3. **All 9 Sequential Quality Gates:**
   - Frontend: `pnpm typecheck`, `pnpm lint`, `pnpm test`, `pnpm build`, `pnpm verify:safe-bundle`.
   - Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo build`.
   - Manual `pnpm tauri dev` smoke test on live Windows machine (verify drive overview, scan speed, Explorer reveal, Copy Command, safe dry-run + Recycle Bin clean).

---

## 7. Open Implementation Calls Left to Builder

- Exact icon selections from `lucide-react` and Tailwind spacing classes within `DESIGN.md` tokens.
- Splitting `src-tauri/src/modules/hygiene/cache.rs` into focused submodules (e.g. `cache.rs`, `artifacts.rs`, `radar.rs`) and splitting `src/modules/hygiene/CacheCleanerTab.tsx` into cohesive subcomponents (`StorageOverviewStrip.tsx`, `CacheTargetRow.tsx`, `SpaceRadarSection.tsx`, `ScannerSettingsPanel.tsx`) to keep file sizes readable and maintainable.
- Exact heuristic keyword list for `BackupFolder` detection (`backup`, `.bak`, `.old`, `-old`).
