# Milestone 2.5 Design — Hardening, Hot-Path Speed, Simplification & Property-Based Testing

**Date:** 2026-12-08  
**Status:** Approved (2026-12-08)  
**Target Baseline:** Caliber `main` at `9898a33` (Milestone 2 Complete; pre-Milestone 3 `monitor`)

---

## 1. Intent & Why

Before porting `monitor` (Milestone 3: live 1s hardware telemetry, HWiNFO64 shared memory, `.NET` `fps-sidecar` under Win32 Job Objects, always-on-top Mini Mode, Prometheus exporter), a full read-only audit of Caliber's Rust kernel, Win32 platform adapters, and React frontend exposed concrete failures across all four core quality axes:

1. **Broken safety & reliability invariants with proven counterexamples:**
   - NTFS ancestor-junction bypass and multi-second `measure_item_bytes` TOCTOU window in `hygiene` (`path_guard.rs`, `cache.rs`).
   - PID-reuse TOCTOU and same-name PID collision in `processes` (`processes/mod.rs`, `guard.rs`).
   - Orphaned immortal OS threads under concurrent `Keep Awake` / `Smart Idle` updates, plus `SmartIdlePhase::Triggered` repeatedly re-firing on background CPU/network spikes and NDIS filter double-counting (`keep_awake.rs`, `smart_idle.rs`, `platform/power.rs`).
   - Concurrent lost-update / `.tmp` clobbering race in `AppRuntime::mutate_config`, unrecoverable `schemaVersion: 0`, silent drop of fatal startup logs (`_log_guard`), lock-free `AuditLog::recent()` vs rotation race, and silent backup wipe on corrupt `startup-backup.json`.
   - `trash 5.4.0` panics (aborting the release binary under `panic = "abort"`) if executed on a `spawn_blocking` thread previously initialized for COM MTA.
   - Command Palette dynamic queries (`:8080`, `port :5173`, `awake 1.5h`, `awake 60m/120m`) returning zero results when modules are enabled, plus Palette auto-reopening on top of `main` after navigation commands (`toggleWindow` after blur-hide).
   - `processTree.ts` cycle double-counting and depth-8-vs-12 root teleportation, `ToastNotice` permanent auto-dismiss lockout, `Alt+F4` permanently destroying `mini`/`palette`, StrictMode Tauri event listener leaks, and unsequenced async polling races.
2. **Avoidable 10x–300x hot-path latency & memory overhead:**
   - Single-PID actions (`find_port_bindings`, `terminate_process`, `set_process_priority`, `reveal_process_folder`) perform full-system 300–500 process scans (~600–800 `OpenProcess` calls).
   - `hygiene` cache scanning runs single-threaded with 2x `fs::symlink_metadata` per file (ignoring zero-syscall `WIN32_FIND_DATAW`), and Recycle Bin cleanup spawns N separate COM `IFileOperation` sessions (15–50s for 1,000 `%TEMP%` files).
   - All 3 WebView2 windows (`main`, `mini`, `palette`) eagerly spawn at boot and parse the full 437 KB bundle; `ProcessExplorerTab` reconciles unvirtualized, unmemoized tables on every hover/`Ctrl`/poll; sync IPC commands run `fsync` and 5 MiB `audit.jsonl` parses directly on the UI thread.
3. **Cross-module boilerplate (~600–900 LOC) about to multiply in Milestone 3:**
   - Repeated `spawn_blocking` wrappers, 4x copy-pasted IP table parsers, 5x `record_audit`, 2x worker thread wrappers, dual `*_Serialize`/`*_Deserialize` IPC types, 4–6x copied React module chrome/dialogs/event listeners, and siloed `formatBytes`.
4. **Example-only tests unable to catch structural edge cases:**
   - Pure logic invariants (path containment, PID graphs, dynamic command parsing, hysteresis state machines, config/audit persistence, GUID/registry parsing) need property-based tests (`proptest` + `fast-check`) so entire bug classes cannot regress.

Milestone 2.5 resolves these foundational issues cleanly across **four independently green waves** so Milestone 3 builds on a fast, verified, low-boilerplate kernel.

---

## 2. Goals, Non-Goals & Anti-Goals

### Goals
- Eliminate every verified security, concurrency, data-integrity, lifecycle, and UX counterexample listed in Section 1.
- Deliver measurable hot-path improvements: sub-millisecond single-PID/single-port lookups, zero pinned process handles between polls, 10x–50x faster cache scans and batched Recycle Bin deletion, <50 µs `AuditLog::recent()`, zero UI-thread `fsync`, reduced boot WebView2 RAM via lazy `mini` + code-split `palette`, and 60fps process table scrolling.
- Consolidate duplicated kernel, Win32, and frontend boilerplate into deep shared primitives ready for Milestone 3 (`monitor`).
- Add six automated property-based test suites (`proptest` in Rust, `fast-check` in Vitest) running in default `cargo test` / `pnpm test` and CI.

### Non-Goals
- No new v1.0 feature modules (`monitor`, NVML, HWiNFO64 SHM, `fps-sidecar`, Prometheus exporter, `core/diagnostics.rs` remain Milestone 3).
- No UI visual redesign: strictly preserve the *Swiss Precision Foundry* visual tokens, layout proportions, and 5-state wrapper defined in `DESIGN.md`.
- Do **not** rewrite `Keep Awake` from `SetThreadExecutionState` to `PowerCreateRequest` (preserves proven Windows 11 Modern Standby S0ix behavior).
- Do **not** delete `EventBus` (Milestone 3 requires fan-out from `monitor` to frontend, Prometheus exporter, and `power` Smart Idle).
- Do **not** add a third-party table virtualization library (use a small fixed-height `<table>` windowing hook preserving native HTML table accessibility).
- Do **not** write custom raw COM `IFileOperationProgressSink` vtables (use `trash::delete_all` on a dedicated fresh STA thread).

### Anti-Goals (Failure Conditions)
- Violating any non-negotiable invariant in `AGENTS.md`: module isolation, zero-cost-when-disabled, zero kernel drivers, Standard User default, isolated `unsafe` inside `core/platform/` with `// SAFETY:`, contract-first IPC, or no silent bar-lowering.
- Introducing new idle background threads, polling loops, or heavier cold-start memory.
- Shipping a single monolithic unreviewable diff instead of four independently verified waves.
- Surfacing internal Win32 API jargon in user-visible copy.

---

## 3. Constraints

- **Toolchain & Pins:** Rust 1.94 (Edition 2024, MSRV 1.90), `typescript ~5.9.3`, `specta =2.0.0-rc.28`, `tauri-specta =2.0.0-rc.29`, `specta-typescript =0.0.15`, `windows 0.62.x`, `trash 5.x`, React 19, Vite 8, Vitest 5, ESLint 10. Use `pnpm` exclusively and Windows PowerShell 5.1 syntax (`;` + `$LASTEXITCODE`).
- **Crate & License Policy:** Keep `sysinfo 0.38.x` untouched in `Cargo.toml` for Milestone 3 (`monitor` still needs it unless replaced later). Any new dev-dependency (`proptest` in Rust, `fast-check` in npm) must comply with `src-tauri/deny.toml` (`MIT` / `Apache-2.0`).
- **IPC Type Constraints (`specta-typescript 0.0.15`):**
  - Default `BigIntExportBehavior::Fail` remains unchanged (no unsafe silent truncation of 64-bit integers).
  - Process creation timestamps (`creation_time`) cross IPC as lossless `Option<String>` (decimal Windows `FILETIME` 100-ns ticks) rather than `u64` or precision-losing `f64`.
  - Existing `hygiene` byte-count fields remain `f64` (exported as `number | null`, normalized via helper in UI) to avoid unnecessary BigInt churn.
- **Validation Gate Per Wave:** Every wave must end green on `pnpm typecheck`, `pnpm lint`, `pnpm test`, `pnpm build`, `pnpm verify:safe-bundle`, `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (including `ts_bindings_are_up_to_date`), and `cargo build`.

---

## 4. Approaches Considered & Selected Approach

Three alternatives were evaluated before finalizing the chosen approach:

1. **Approach A (Layered Hardening, keeping `sysinfo` in `processes`):** Fixes all critical safety/concurrency/UX bugs, adds code-splitting, batch trash, shared primitives, and property tests while retaining `sysinfo 0.38.4` for full process snapshots. *Tradeoff:* Forces maintaining two parallel Win32 process-inspection stacks (single-PID Win32 handles + `sysinfo` snapshots) and keeps four verified upstream `sysinfo 0.38.4` bugs (pinned handles, 2nd-tick lifetime CPU average, elevated PID-reuse staleness, `MAX_PATH` truncation).
2. **Approach B (Full Native Rewrite):** Approach A plus native Win32 process collector, rewriting `Keep Awake` to `PowerCreateRequest`, custom raw COM `IFileOperation`, and lazy `mini` + `palette`. *Tradeoff:* Raw COM vtables and `PowerCreateRequest` add avoidable S0ix and maintenance risk; lazy `palette` adds 200–400ms first-open latency to `Alt+Space`.
3. **Approach C (Surgical Invariants Only):** Patches critical bugs and adds property tests, deferring performance, code-splitting, and UI consolidation until after Milestone 3. *Tradeoff:* Forces Milestone 3 to duplicate chrome/dialogs a 4th time, keeps 437 KB loaded into Mini Mode, and leaves `%TEMP%` cleanup slow.

### Selected: **Approach A+ (Skeptic-Refined Hybrid, 4 Independent Waves)**
Adopts the highest signal-to-risk subset verified against upstream crate sources:
- **Native Win32 process collector** inside `Win32ProcessesPlatform` (eliminates dual stacks and all 4 `sysinfo 0.38.4` bugs, pins zero handles, provides exact `(pid, creation_time)` identity).
- **`trash::delete_all` on a dedicated fresh STA thread** (single batched `IFileOperation` skipping locked items, zero custom COM `unsafe`, zero MTA panic-abort).
- **Retained `SetThreadExecutionState`** wrapped in RAII `StoppableThread` with `Drop` (preserves proven S0ix behavior while curing thread leaks).
- **Pre-warmed code-split `palette` + lazy-created `mini`** (<20ms `Alt+Space`, 0 idle boot RAM for unused Mini Mode).
- **Preserved `EventBus`** (cleaned up for Milestone 3) and **zero-dependency fixed-height `<table>` windowing**.

---

## 5. Architecture & Detailed Design by Wave

### Wave 1 — Core Kernel, Persistence, Windows & IPC Foundation

#### 1.1 Atomic Persistence & Config Integrity (`core/config.rs`, `runtime/state.rs`)
- Extract a shared `core::atomic_io::atomic_write_json<T: Serialize>(path: &Path, value: &T, err_code: ErrorCode)` helper used by both `ConfigStore` and `hygiene::startup`:
  - Writes to a unique sibling temp path (`<filename>.<pid>.<atomic_seq>.tmp`), flushes via `sync_all()`, and performs `fs::rename` with a bounded short retry (e.g., 3 retries with 15–30ms backoff on Windows `ErrorKind::PermissionDenied` / raw OS errors `5` and `32` for transient AV/indexer locks).
  - Uses an RAII temp-file guard so `write_all`, `sync_all`, or `rename` failures never leave orphan `.tmp` files.
- Serialize `AppRuntime::mutate_config` under a dedicated `config_write_lock: Mutex<()>` held across the read → mutate → `config_store.save(&updated)` → `config.write()` critical section so concurrent config edits are strictly linearizable and memory can never invert against disk.
- Update `ConfigStore::load_or_init()`:
  - Treat `schemaVersion == 0` (and any non-integer / missing version) as corrupt-recoverable rather than fatal; only `schemaVersion > CONFIG_SCHEMA_VERSION` returns `ConfigUnsupportedVersion`.
  - During `v1 -> v2 -> v3` migrations, replace explicit JSON `null` values in defaulted keys (`paletteShortcut`, `power`, `hygiene`) rather than only missing keys.
  - Always run `.sanitized()` on loaded `AppConfig` (`power.smart_idle`, `hygiene`) before storing in memory so `AppRuntime.config` never diverges from module internal state.
  - In `recover_corrupt_config`, use millisecond + atomic-counter backup names (`config.json.corrupt.<YYYYMMDDTHHMMSSmmmZ>-<seq>`) and copy/preserve the damaged file BEFORE atomically replacing `config.json` with defaults (so a failed default save never leaves `config.json` missing).
- Ensure transactional ordering across runtime mutations:
  - `AppRuntime::set_module_enabled`: persist config / roll back module start-stop on persistence failure so live registry state, `AppConfig`, and `AuditLog` stay consistent.
  - `persist_hygiene_config`: persist to disk before updating `HygieneModule`'s in-memory config.
  - `update_palette_shortcut`: keep previous hotkey valid or explicitly update `hotkey_status` to `Disabled`/`Conflict` if rollback fails; roll back OS registration if disk persistence fails; ensure unregister failure prevents duplicate active shortcuts; canonicalize shortcut display casing idempotently.
  - `start_keep_awake` / `update_smart_idle`: persist config preferences cleanly via `spawn_blocking` (never calling `sync_all()` directly on Tokio async worker threads) and reconcile on failure.

#### 1.2 Logging & Fatal Diagnostics (`runtime/logging.rs`, `main.rs`, `lib.rs`)
- Keep `_log_guard` alive until after any fatal initialization error is logged (log the fatal `AppError` inside `lib::run()` before `_log_guard` drops, or return the guard alongside the error to `main.rs`).
- Replace `tracing_appender::rolling::daily` (unbounded files, panics on unwritable directory) with `RollingFileAppender::builder().rotation(Rotation::DAILY).filename_prefix("caliber.log").max_log_files(14).build(&log_dir)`, falling back gracefully to stderr/no-op if the directory is unwritable.
- In debug builds (`cfg!(debug_assertions)`), attach a stdout/stderr `fmt` layer alongside file logging so `pnpm tauri dev` surfaces logs live.

#### 1.3 `AuditLog` Ring Buffer & Non-Blocking I/O (`core/audit.rs`)
- Guard all reads, appends, and rotations under a single `Mutex<AuditLogInner>` inside `AuditLog`.
- Maintain an in-memory bounded `VecDeque<AuditEntry>` (capacity `500`, newest at back or front consistently) hydrated lazily on first `recent()` call via a reverse-chunk tail scan reading `audit.jsonl` and, if fewer than 500 valid entries exist, continuing into `audit.1.jsonl`.
- `recent(limit)` serves directly from the in-memory ring buffer (<50 µs, zero disk reads after hydration) and seamlessly spans rotations.
- `record(entry)` formats a single `format!("{line}\n")` buffer and issues one `write_all` + `sync_data` (avoiding two-syscall `writeln!`), updates the ring buffer after flush, and rotates safely (preferring `MoveFileExW` / rename-to-backup fallback so `audit.1.jsonl` is not deleted before `audit.jsonl` is successfully moved).
- Make `AuditEntry.id` collision-free across restarts and clock adjustments by incorporating a per-process boot nonce (e.g., PID + startup millis) with the atomic sequence counter.
- Move `AuditLog` / `ConfigStore` disk-writing commands (`set_module_enabled`, `update_shell_settings`, `update_hygiene_config`, `list_audit_entries`) off Tauri's main UI thread via `run_blocking`. *(Note: `update_palette_shortcut` performs OS shortcut registration on the Tauri `AppHandle` and moves disk persistence + audit logging off the UI thread.)*

#### 1.4 `ModuleRegistry`, `StoppableThread` & `EventBus` (`core/module.rs`, `core/event_bus.rs`, `runtime/state.rs`)
- Add a transition lock (`transition_lock: Mutex<()>`) inside `ModuleRegistry` serializing `set_enabled`, `sync_with_config`, and `stop_all_reverse` so a concurrent `start()` cannot complete after `stop_all_reverse()`.
- When `module.stop()` returns `Err(err)`: keep `state.active = true` and `state.last_error = Some(err)`, and update `status_for()` to report `ModuleHealth::Error` when `last_error.is_some()` even if `enabled == false`, ensuring errors remain visible and shutdown/retry still attempts cleanup.
- Acquire `states.read()` once inside `ModuleRegistry::statuses()` instead of locking per module; recover gracefully from poisoned read locks (or log error) instead of returning `[]`.
- Introduce a small shared `ModuleLifecycle` helper (wrapping `RwLock<Option<ModuleContext>>` as the single source of truth for active state) and `ModuleContext::record_audit(&self, entry)` (logging `tracing::warn!` on `AuditIo` failures instead of silent `if let Ok`), eliminating 5 duplicated `record_audit` implementations and active/context split-brain across modules.
- Introduce a shared RAII `StoppableThread` primitive in `core/` (mutex-protected `Option<RunningWorker>` whose `Drop` sets its stop flag, notifies its `Condvar`, and joins the thread), used by both `KeepAwakeController` and `SmartIdleController`.
- Add an `AtomicBool` once-guard to `AppRuntime::shutdown()` so Tray Quit (`tray.rs` → `ExitRequested` → `Exit`) executes teardown exactly once.
- Ensure `AppBootstrap` reads `config`, `hotkey_status`, and `registry.statuses()` consistently, and add `HotkeyStatusUpdatedEvent` emitted right after `register_initial_hotkey` in `.setup()` so early WebView bootstraps never stay stuck on `Disabled`.
- Keep `EventBus` for Milestone 3, strip unused `Serialize`/`Deserialize`/`Type` derives from `CoreEvent`, and handle `RecvError::Lagged` in `lib.rs` by emitting a lightweight resync or refreshing affected state snapshots.

#### 1.5 Multi-Window Lifecycle & IPC Contract Cleanup (`tauri.conf.json`, `runtime/windows.rs`, `ipc/`)
- **Lazy `mini` window:** Remove the static `mini` object from `src-tauri/tauri.conf.json`. Create `mini` on demand via `WebviewWindowBuilder::new(app, "mini", WebviewUrl::App("index.html?window=mini".into()))` inside `runtime/windows.rs` with identical dimensions (`560×64`, min `420×56`, max `820×140`, `x: 24, y: 24`), `decorations(false)`, `transparent(true)`, `shadow(false)`, `always_on_top(true)`, `skip_taskbar(true)`, attaching its `CloseRequested` hide handler immediately on creation. Verify `src-tauri/capabilities/mini-window.json` continues granting least-privilege permissions by `"windows": ["mini"]`.
- **Zero-flash `start_minimized`:** Set `"visible": false` on `main` in `tauri.conf.json` and call `main.show()` + `main.set_focus()` inside `.setup()` only when `!runtime.start_minimized()`.
- **Non-destructive `Alt+F4`:** Attach `WindowEvent::CloseRequested => api.prevent_close(); window.hide()` to all three windows (`main`, `mini`, `palette`) so `Alt+F4` hides instead of permanently destroying `mini` or `palette`.
- **Idempotent `hide_window` & toggle fixes:**
  - Add IPC command `hide_window(label: WindowLabel) -> Result<(), AppError>` for unambiguous dismissal (used by `PaletteShell` and `MiniShell`).
  - Fix `toggle_window(Main)`: if `is_minimized() == true`, call `unminimize()`, `show()`, and `set_focus()` instead of hiding.
  - Fix Palette blur-then-toggle bounce: record `last_blur_hide: AtomicU64` (monotonic ms) when `palette` auto-hides on `Focused(false)`; if `toggle_window(Palette)` runs within ~200ms of a blur-hide caused by clicking the Tray/Main toggle button, treat it as completing the hide rather than immediately re-opening.
  - Route `MainNavigateEvent` with `emit_to("main", ...)` and `PaletteOpenedEvent` with `emit_to("palette", ...)` instead of broadcasting to all WebViews; return an error from `navigate_main_view` if `main` is unavailable.
- **IPC Contract & Build Cleanliness:**
  - Collapse the 16 repeated `spawn_blocking` blocks in `ipc/commands.rs` into a single generic `run_blocking(label, f)` helper.
  - Enable `Builder::disable_serde_phases()` in `src-tauri/src/ipc/mod.rs` *(Architect's call — verified against `tauri-specta 2.0.0-rc.29` and `core/config.rs`, which uses no asymmetric `#[serde(default)]` attributes)* so `tauri-specta` emits single unified TypeScript types (`T | null`) instead of dual `*_Serialize`/`*_Deserialize` pairs, allowing `src/shared/ipc/index.ts` to drop manual `*_Serialize` alias remapping. (Future Milestone 3 IPC structs must likewise stay serde-symmetric and handle defaults in explicit constructors/migrations.)
  - Replace stringly-typed `section: String` in `navigate_main_view` and `MainNavigateEvent` with `#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)] #[serde(rename_all = "kebab-case")] pub enum MainSection { Monitor, Power, Processes, Hygiene, Audit, Settings }`.
  - Replace `PaletteOpenedEvent.opened_at_ms` with monotonic `seq: u32`.
  - Deduplicate `build_specta_builder()` on debug boot (`lib.rs`) and write `src/shared/ipc/bindings.ts` only when the generated string differs from disk (eliminates spurious Vite HMR reload on `pnpm tauri dev`).
  - Update `src-tauri/Cargo.toml`: set `crate-type = ["rlib"]` (removing unused mobile `staticlib`/`cdylib` LTO overhead) and prune unused Tokio features if unreferenced.

---

### Wave 2 — Win32 Engines (`processes`, `hygiene`, `power`)

#### 2.1 Native Win32 `processes` Collector & Pinned Single-Handle Mutations (`core/platform/processes.rs`, `modules/processes/`)
- **Enable minimal `windows 0.62` features:** Add `Win32_System_Diagnostics_ToolHelp`, `Win32_System_ProcessStatus`, and `Wdk_System_Threading` in `src-tauri/Cargo.toml`.
- **Replace `sysinfo` inside `Win32ProcessesPlatform` with a clean Win32 collector:**
  - Enumerate active PIDs, parent PIDs, and image names via `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)` + `Process32FirstW` / `Process32NextW`.
  - Sample system times once per poll via `GetSystemTimes`.
  - For each PID (skipping handle open on PID 0/4): open **at most one** `HANDLE` per process — attempt `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION, false, pid)` first (success implies `can_modify = true`), falling back to `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)` (`can_modify = false`).
  - On that single handle: read `GetProcessTimes` (`creation_time`, `kernel + user` 100-ns ticks), `K32GetProcessMemoryInfo` (`WorkingSetSize` in KB), and `GetPriorityClass`.
  - Cache immutable metadata `(exe_path, command_line)` keyed by `(pid, creation_time)` inside `Mutex<Option<ProcessCollectorCache>>`:
    - On cache miss only: call `QueryFullProcessImageNameW` (supports long paths and `PROCESS_QUERY_LIMITED_INFORMATION`) and `NtQueryInformationProcess(ProcessCommandLineInformation)` (gracefully degrading to `None` on access denied or error).
    - Drop every `HANDLE` immediately inside the loop (**zero open process handles retained between polls**).
    - Prune exited `(pid, creation_time)` keys at the end of each snapshot; clear the entire cache on `ProcessesModule::stop()`.
  - **Interval CPU% calculation:** Compute exact delta `(delta_proc_100ns / delta_sys_100ns) * 100.0` (where `delta_sys_100ns = delta_kernel + delta_user` already spans all logical cores, matching Windows Task Manager 0–100% scale; clamp `0.0..=100.0` → `cpu_tenths: u16`). On tick 1 (no prior baseline for `(pid, creation_time)`), store baseline and emit `0` — tick 2+ produces accurate interval CPU% regardless of poll cadence (no 200ms freeze, no lifetime-average spike).
- **Pinned single-handle mutations (Zero PID-Reuse TOCTOU, 100x–300x faster):**
  - Expose `creation_time: Option<String>` on `ProcessInfo` and `PortBinding`; pass `expected_creation_time: Option<String>` into `terminate_process` and `set_process_priority` IPC commands.
  - Platform methods `terminate_process_verified(pid, expected_name, expected_creation_time, self_pid)` and `set_process_priority_verified(...)` (or a clean platform `inspect_and_mutate_process` primitive keeping pure guard logic in `guard.rs` via callback/validator!):
    - Open ONE `HANDLE` with `PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE` (or `PROCESS_SET_INFORMATION`).
    - Read live image path (`QueryFullProcessImageNameW`), `creation_time` (`GetProcessTimes`), and check whether the target is a descendant of `self_pid` via a bounded parent-chain walk (max depth 6) using `NtQueryInformationProcess(ProcessBasicInformation)` (`InheritedFromUniqueProcessId`, verifying `ancestor.creation_time <= child.creation_time` to prevent PID-reuse false positives) — O(depth) in microseconds with zero full-system scan.
    - Run `guard::validate_mutation_target` (checking protected PIDs/names/self-descendants + image name + exact `creation_time` match when supplied).
    - Execute `TerminateProcess(handle, 1)` or `SetPriorityClass(handle, class)` on that **same pinned handle** before closing.
  - `reveal_process_folder(pid)` opens a single `PROCESS_QUERY_LIMITED_INFORMATION` handle, reads `QueryFullProcessImageNameW`, and invokes `SHOpenFolderAndSelectItems` on a dedicated fresh STA thread (preventing `RPC_E_CHANGED_MODE` MTA conflicts).
- **Single-port fast path & generic IP table parser:**
  - `find_port_bindings(port)` queries ONLY `list_port_bindings()`, filters to `local_port == port` (typically 0–3 bindings), and inspects ONLY those unique owning PIDs via single-PID `inspect_process(pid)` instead of calling `self.snapshot()`.
  - Collapse `collect_tcp_v4`, `collect_tcp_v6`, `collect_udp_v4`, and `collect_udp_v6` into one generic `collect_mib_table<Row, F>` helper using `bOrder = false`, cached scratch buffers, explicit truncation error/retry when `required > actual_size`, and IPv6 scope-aware deduplication (`dwLocalScopeId`).
- **Protection guard & lifecycle hardening:**
  - Extend `guard.rs` to protect **all descendants of `self_pid`** *(Architect's call — Windows WebView2 spawns a 2-level tree `caliber.exe -> msedgewebview2.exe (Browser) -> msedgewebview2.exe (Renderer/GPU/Utility)`, so direct-children-only would still leave Caliber's own renderer/GPU killable; snapshots compute `self_descendants` via BFS over the snapshot parent map, while single-PID mutations use the bounded `ProcessBasicInformation` ancestor walk above)*.
  - Add `secure system`, `msmpeng.exe`, and `sihost.exe` to `PROTECTED_PROCESS_NAMES`. Keep the `exe_path` fallback check using dynamically resolved `%SystemRoot%\System32` / `%SystemRoot%\SysWOW64` *(Architect's call — retained specifically to catch critical binaries when `name` is missing/fallback like `"PID N"` or differs from `exe_path`'s basename, without blocking ordinary `%SystemRoot%` user tools like `cmd.exe`/`powershell.exe` and while keeping `exe_path: None` name-based protection intact)*.
  - Guard `ProcessesModule::stop()` vs in-flight `snapshot()` so a late snapshot cannot repopulate the cache after disable.
  - Remove `O(N log N)` `.to_ascii_lowercase()` allocations in `sort_by` comparators.

#### 2.2 `hygiene` Path Guard, Parallel Scan, STA Batch Trash & Startup Integrity (`modules/hygiene/`, `core/platform/hygiene.rs`)
- **`path_guard.rs` security fixes:**
  - In `validate_candidate_under_root`, check `is_reparse_or_symlink(ancestor)?` **BEFORE** evaluating `canon_anc == canon_root` or breaking out of the ancestor loop (eliminates self-referencing and bounce-back NTFS junction bypasses).
  - Fix `normalize_comparable` for `\\?\UNC\server\share` → `\\server\share`; perform Windows case-insensitive component containment checks consistently.
  - Remove dead `ends_with(":\\")` branch; expand `is_forbidden_root` to forbid drive roots, `C:\Users`, `C:\ProgramData`, `%WINDIR%` and descendants, `%SYSTEMROOT%` and descendants, `%PROGRAMFILES%` and descendants, `%PROGRAMFILES(X86)%` and descendants, `%USERPROFILE%`, `%USERPROFILE%\Documents`, `%USERPROFILE%\Desktop`, `%USERPROFILE%\AppData`, and UNC share roots; fail closed if `WINDIR`/`SYSTEMROOT` env vars are absent.
  - Add `validate_candidate_under_canonical_root(canon_root: &Path, candidate: &Path)` so batch clean loops validate the allowlisted root once instead of re-canonicalizing 6 paths per child.
- **Fast parallel scanning (`cache.rs`):**
  - Replace double `fs::symlink_metadata` calls in `walk_dir_safe` and `discover_stale_artifacts_in_dir` with `entry.metadata()` (zero extra syscalls on Windows via `WIN32_FIND_DATAW`, inspecting `file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT`, `is_dir()`, `is_file()`, and `len()` in one pass).
  - Parallelize known-target scans and project-root discovery using `std::thread::scope` (zero new dependencies).
  - Never recurse into `node_modules` or `target` even when no sibling `package.json`/`Cargo.toml` exists; also skip `.git`, `.hg`, `.svn`, `.venv`, `dist`, `build`, `.next`, `vendor`, `__pycache__`, `.gradle`, `.vs`.
  - Expand `project_activity_days` markers to include `package-lock.json`, `yarn.lock`, and top-level `src/` mtime so active repos aren't falsely flagged stale.
- **Safe TOCTOU-minimized deletion & STA batch Recycle Bin (`cache.rs`, `core/platform/hygiene.rs`):**
  - Estimate reclaimed sizes before final validation, then re-validate every candidate against `canon_root` **immediately prior to deletion** (eliminating the multi-second `measure_item_bytes` TOCTOU window).
  - Add a batch method `delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus>` on `HygienePlatform`:
    - Spawns a short-lived dedicated STA `std::thread::spawn` (guaranteeing fresh STA COM initialization — zero `RPC_E_CHANGED_MODE` panic-abort under `panic = "abort"`).
    - Runs `trash::delete_all(&batch)` in one batched `IFileOperation` session (50x faster; skips locked items while recycling all unlocked items).
    - Checks which paths survived on disk; for the small remaining subset only, calls individual `trash::delete(p)` on that same STA thread to classify exact `Locked` vs `Failed` reasons.
  - Rewrite `delete_permanently` to inspect `fs::symlink_metadata(path)` (never symlink-following `path.is_dir()`), refuse reparse points, and walk/remove directories without following any nested symlinks/junctions. For verified non-reparse files inside allowlisted cache/artifact roots marked `FILE_ATTRIBUTE_READONLY` (common in `.git`, `cargo_cache`, and `%TEMP%`), clear the read-only bit and delete them *(Architect's call — matches Recycle Bin / Windows `IFileOperation` behavior so permanent cache cleanup does not leave half-deleted folders behind)*, reserving `DeleteStatus::Locked` strictly for OS sharing violations (`32`/`33`) and `DeleteStatus::Failed` for ACL denials (`ERROR_ACCESS_DENIED = 5`) or other I/O errors.
- **Startup Manager concurrency & safety (`startup.rs`, `core/platform/hygiene.rs`):**
  - Serialize all `set_startup_entry_enabled` and backup store reads/writes behind a `Mutex<()>` on `HygieneModule` using shared `atomic_write_json`.
  - On corrupt `startup-backup.json`, preserve it as `startup-backup.json.corrupt.<ts>` and return an explicit `AppError` instead of silently defaulting to empty and wiping backups on the next toggle.
  - Validate `backup_file_path` (must be under `data_dir/disabled-startup`) and `original_file_path` (must be under the resolved real user Startup folder) through `path_guard` before `restore_folder_entry` moves any file; use `fs::symlink_metadata` in `read_folder_entries` and reject symlinks during cross-volume move fallback.
  - Roll back registry/file restoration if `save_backup_store` fails; clean up superseded disabled-startup files on app reinstall and use collision-free filename nonces.
  - Resolve user/common Startup folders via `SHGetKnownFolderPath(FOLDERID_Startup / FOLDERID_CommonStartup)` with `%APPDATA%` fallback.
  - Fix `RegEnumValueW` buffer sizing using `RegQueryInfoKeyW` once before enumeration (prevents dropping names ≥ 260 UTF-16 units); stop `decode_reg_string` at the first NUL; avoid whitespace-trim collisions in `make_entry_id`; do not map `ERROR_FILE_NOT_FOUND` on `RegDeleteValueW` to `Ok(())` during expected disables; eliminate the redundant second registry enumeration when disabling HKCU entries.

#### 2.3 `power` Concurrency, Smart Idle Invariants & Network Accuracy (`modules/power/`, `core/platform/power.rs`)
- Refactor `KeepAwakeController` and `SmartIdleController` onto shared `StoppableThread` + serialized state mutex:
  - Eliminates concurrent-start orphaned immortal threads.
  - Fixes Keep Awake expiry-overwrite race (state written before thread release / synchronized under one mutex).
  - Fixes `PowerModule::start()` rollback so failed watcher spawn leaves `active == false`.
- **Fix `SmartIdleEngine` state machine (`smart_idle.rs`):**
  - Enforce the `Triggered` invariant strictly: once in `SmartIdlePhase::Triggered`, remain in `Triggered` until `sample.user_idle_seconds < required_idle_seconds` (actual user input occurred), **regardless** of transient CPU or network spikes.
  - Measure actual elapsed `Instant::now()` deltas in the watcher loop instead of passing hardcoded `5` seconds across `Condvar::wait_timeout` (immune to spurious wakeups).
  - Add a cancel watermark/cooldown in `cancel_countdown()` (requiring user input or a full idle reset interval before re-entering `CountingDown`).
  - Extract one shared `evaluate_thresholds(cfg, sample)` used by both live evaluation and `run_smart_idle_dry_run`.
- **Fix `Win32PowerPlatform` metrics & GUID validation (`core/platform/power.rs`):**
  - Separate baseline samplers for background watcher (`sample_idle_metrics`) vs on-demand `dry_run` (`sample_idle_metrics_dry_run`), returning `None` (not `0%`/`0 KB/s`) when `total_delta == 0` or `elapsed_ms == 0`.
  - In `sample_net_kbps`, filter `GetIfTable2` entries using `InterfaceAndOperStatusFlags` (`HardwareInterface == true && FilterInterface == false`) and compute per-interface deltas keyed by `InterfaceLuid.Value` (`HashMap<u64, u64>`) so stacked NDIS filters don't multiply throughput 3x–6x and disconnecting one NIC never zeros out another.
  - Tighten `parse_guid` to validate exact ASCII hex digits (`is_ascii_hexdigit()`, rejecting leading `'+'` and unbalanced braces `{...}`), normalize GUIDs before comparing `previous_plan` in `switch_power_plan`, and return `Err` when `SendMessageTimeoutW` fails during `DisplayOff` instead of writing a false `AuditOutcome::Success`.
  - Stop re-enumerating Windows Power Plans on Keep Awake / Smart Idle actions, and avoid double enumeration inside `switch_power_plan`.

---

### Wave 3 — Frontend Speed, Correctness & Shared UI Primitives

#### 3.1 Bundle Splitting, Hydration & Zero-FOWT (`WindowRouter.tsx`, `AppShell.tsx`, `MiniShell.tsx`, `PaletteShell.tsx`, `index.html`)
- Switch `WindowRouter.tsx` to `React.lazy` dynamic imports for `AppShell`, `MiniShell`, and `PaletteShell`, and lazy-load module views inside `AppShell.tsx` so `palette` and `mini` WebView2 processes parse minimal JS chunks.
- Defer `PaletteShell` IPC hydration until the first `paletteOpenedEvent` (no boot-time `getAppBootstrap` / `getPowerState` flood while hidden) and keep state synced via `configUpdatedEvent` + `powerStateEvent` + `hotkeyStatusUpdatedEvent` without redundant waterfalls.
- Apply transparent window class synchronously before first paint for `mini`/`palette` (checking `window.location.search` in `index.html` or `main.tsx` before React render) and eliminate double theme flash in `useThemeSync.ts`; remove unused `dataset.theme` write, unused `startDragging` export, and no-op `backdrop-blur-xl` on transparent shells.

#### 3.2 Command Palette Fixes (`commandParser.ts`, `PaletteShell.tsx`)
- Include raw normalized user queries inside dynamic command `keywords` for `:port`, `port`, `kill`, `awake`, and `clean` (and add `"off"` / plan aliases to disabled-Power fallback keywords) so every parseable dynamic query matches its generated top command. Fix `"1 minute"` singular grammar.
- Replace `commands.toggleWindow("palette")` on dismissal with `commands.hideWindow("palette")` across all execution and Escape paths (eliminates auto-reopen race after `navigateMainView` or slow commands).
- Memoize `buildPaletteCommands(...)` so arrow-key / hover selection changes don't re-parse and re-sort commands.
- Fix ARIA combobox compliance (`role="combobox"`, `aria-activedescendant`, no nested `<button>` inside `role="option"`), skip disabled options on `ArrowUp`/`ArrowDown`, and call `scrollIntoView({ block: "nearest" })`.

#### 3.3 `processTree.ts` Correctness & 60fps Virtualized `ProcessExplorerTab`
- **Algorithmic fixes in `processTree.ts`:**
  - Break cycles deterministically into a cycle-free spanning forest before rolling up subtree stats (so cycle back-edges never double-count CPU/RAM/descendants and expanded cycles never render phantom chevrons).
  - Remove the 8-vs-12 depth cap mismatch: walk full tree depth cleanly while clamping only the visual indentation level at `MAX_VISUAL_DEPTH = 8` (eliminates deep-chain teleportation to depth 0).
  - During active search, display the filtered matching descendant count instead of unfiltered `stats.descendantCount`.
  - Pre-tokenize `normalizedQuery` once per build (not inside per-process predicates), use a module-level `Intl.Collator(undefined, { sensitivity: "base" })`, and guard the orphan pass with `if (visited.size < processes.length)`.
- **Rendering performance (`ProcessExplorerTab.tsx`):**
  - Wrap `buildCollapsibleTreeRows` / `buildFlatRows` and `totalCpuTenths` in `useMemo` so hover-pause, `Ctrl`, toast, and dialog toggles never rebuild/re-sort the tree.
  - Add a ~40-line zero-dependency fixed-height `<table>` windowing hook (`useTableWindow`) rendering only visible rows + overscan bounded by top/bottom spacer `<tr>` rows (removes the `INITIAL_VISIBLE_ROWS` cliff while keeping native `<table>` semantics and 60fps updates for 600+ rows).
  - Memoize row components (`React.memo`) with stable handler props; fix `"1 child process"` singular grammar; add `<caption>` and `scope="col"` on process and port tables; remove global `text-rendering: optimizeLegibility` in `tokens.css` and avoid layout-thrashing `transition-[width]` where needed.

#### 3.4 Async Races, Event Leaks, State Retention & UX Polish
- Add `src/shared/hooks/useTauriEvent.ts` guarding late-resolving `listen()` promises on unmount (eliminates StrictMode native listener leaks in `AppShell` and `PaletteShell`).
- Add monotonic request generation counters to `useProcessesState`, `useHygieneState`, `usePowerState`, and `useWindowControls`:
  - Ignore stale out-of-order IPC responses.
  - Clear `settled`/`rawSnapshot` on module disable→re-enable; set `loading = true` when `power` transitions `disabled -> enabled` (fixes blank screen on re-enable).
  - Surface polling errors in `useProcessesState` instead of silently swallowing them.
  - Keep `busy` active through post-terminate and post-clean refreshes (fixes post-terminate stale list and premature re-enabling of `CleanConfirmDialog` confirm button); preserve `includeProjects` after clean; clear cleaned target selections; keep `CleanConfirmDialog` permanent toggle stable while `busy`.
- Preserve view/tab UI state across tab switches (`Processes` tabs, `Hygiene` tabs, and active `Hygiene` `scanReport` when navigating between sidebar sections) while pausing live process polling whenever `Processes` is not the active visible view.
- Fix `AppShell` audit deduplication by `id` and remove redundant `loadAuditEntries()` calls when `auditLogUpdatedEvent` already updates state; use `{ section, query, nonce }` for `NavigationRequest` so repeated identical deep-links always execute; defer consuming deep-link query when a module is disabled or avoid StrictMode double-scan; route `mainNavigateEvent` and `Ctrl+1..6` through `navigateTo()`.
- Fix `ToastNotice.tsx`: track `hoveredRef` and `focusedRef` independently, reset both on dismiss/message change (eliminates permanent lockout after hover + click `X`), honor `autoDismissMs`, and key notices with a monotonic numeric ID so repeated identical messages restart the timer and re-announce.
- Fix stuck `interactionPaused = true` when filtered process/port lists become empty or tabs switch; fix `PortsTab` row keys and `CacheCleanerTab` duplicate scan-root prevention; fix numeric input backspacing/upper-clamping in `SmartIdleSection` and `CacheCleanerTab`; fix `KeepAwakeSection` active preset state for custom Palette durations; preserve `SettingsView` hotkey draft on rejected save; fix `PowerPlansSection` roving `tabIndex` and arrow-key radio navigation; memoize `AuditLogView` filtering and single-pass outcome counts.

#### 3.5 Shared UI & Formatting Primitives (`src/shared/`)
- Extract `<ModuleHeader>`, `<ErrorBanner>`, `<ConfirmDialog>` (unifying `TerminateDialog`, `CleanConfirmDialog`, `SmartIdleSection` sleep confirmation, resolving conflicting backdrop classes with `tokens.css`), and `resolveModuleUiState()` in `src/shared/ui/`.
- Move and unify `formatBytes`, `formatMemoryKb` (scaling cleanly across KB / MB / GB), and `formatCpuTenths` into `src/shared/format.ts`, removing prop-drilling of `formatBytes` in `HygieneView`.

---

### Wave 4 — Property-Based Testing Fortress & Runtime Smoke Verification

- **Dependencies:** Add `proptest = "1"` under `[dev-dependencies]` in `src-tauri/Cargo.toml` and `fast-check` under `devDependencies` in `package.json`.
- **Six Property-Based Test Suites:**
  1. **`path_guard` (`proptest`):** Randomized directory trees containing real NTFS junctions (`mklink /J` under Standard User), `..` traversals, mixed casing, `\\?\` & `\\?\UNC\` prefixes, and forbidden roots → prove *zero-escape* and *forbidden-root closure* invariants.
  2. **Process Guard, GUID & Startup Roundtrip (`proptest`):** Arbitrary `(pid, name, exe_path, creation_time)` into `guard.rs` → prove *protection totality* and *identity soundness*; arbitrary strings into `parse_guid` → prove *strict hex bijection*; arbitrary UTF-16LE buffers into `decode_reg_string` → prove *first-NUL termination*; randomized `(name, command, expand_env)` + injected I/O faults into `startup.rs` → prove *lossless disable→restore roundtrip* and *no silent backup loss*.
  3. **`SmartIdleEngine` & `KeepAwakeController` (`proptest`):** Arbitrary `(IdleMetricsSample, keep_awake_active, tick_secs, config, cancel)` sequences → prove `Trigger` never fires while Keep Awake is active, always respects hysteresis + grace period, and never fires twice without user input; randomized concurrent `KeepAwakeController` start/stop/drop interleavings → prove strict thread-affinity pairing and zero leaked threads.
  4. **`ConfigStore` & `AuditLog` (`proptest`):** Arbitrary byte/JSON inputs and `schemaVersion` values → prove panic-freedom, `schemaVersion == 0` recovery, exact corrupt byte preservation, and post-load sanitization invariants; randomized concurrent `mutate_config` and concurrent `AuditLog::record` / `recent` / rotation → prove linearizability, zero `.tmp` collisions, and cross-rotation history continuity.
  5. **`processTree` (`fast-check` in Vitest):** Arbitrary directed PID graphs (cycles, self-loops, orphans, depth-20 chains, shuffled input arrays) → prove exact-once PID appearance when expanded, memory conservation when collapsed, input-order invariance, `hasChildren <=> visible descendants >= 1`, and valid search context ancestry.
  6. **`commandParser` (`fast-check` in Vitest):** Generated valid queries across `:port`, `port`, `kill`, `awake` (`m`/`min`/`mins`/`h`/`hours`/decimals), and `clean` → prove every parsed dynamic query appears as the top command in `buildPaletteCommands` when enabled and surfaces an enable action when disabled.
- **Targeted Regression Tests:** Cover previously untested areas (`PaletteShell`, `ToastNotice` hover+close regression, `useProcessesState` out-of-order/re-enable, `usePowerState` re-enable skeleton, `useHygieneState` clean timing).
- **Final Verification:** Full automated gate across Rust + Frontend + safe-bundle check + `impeccable detect --changed`, followed by a live `pnpm tauri dev` runtime smoke pass (single-instance focus, `start_minimized` zero flash, `Alt+Space` Palette `:port`/`awake 1.5h`/`open processes` zero reopen, `Alt+F4` on `mini`/`palette`, lazy `mini` creation, live Process Tree 1s scrolling, batched `%TEMP%` Recycle Bin cleanup, clean Tray Quit).

---

## 6. What's Left to the Builder

The planner and implementer retain freedom over:
- Internal file decomposition within `src-tauri/src/core/` (e.g., `atomic_io.rs`, `stoppable_thread.rs`) and `src/shared/` (`format.ts`, `hooks/useTauriEvent.ts`, `ui/ConfirmDialog.tsx`, `ui/ModuleHeader.tsx`, `ui/ErrorBanner.tsx`).
- Exact fixed row height and overscan count for `useTableWindow` in `ProcessExplorerTab.tsx` (matching `DESIGN.md` desktop density).
- Exact `proptest` / `fast-check` iteration counts tuned so `cargo test` completes within ~10–15s and `pnpm test` within ~5–8s while exercising deep edge cases.
- Atomic commit boundaries inside each wave following Conventional Commits (`fix(...)`, `perf(...)`, `refactor(...)`, `test(...)`).
