# Milestone 2.5 Hardening Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Eliminate all verified safety, concurrency, data-integrity, and UX counterexamples across Caliber's M0–M2 foundation, unlock 10x–300x hot-path latency and memory gains, consolidate cross-module boilerplate into deep shared primitives, and lock all six core invariant classes under automated property-based tests before Milestone 3 (`monitor`).

**Architecture:** Executes Approach A+ across four independently green waves: (1) Core kernel persistence, ring-buffered `AuditLog`, RAII `StoppableThread`, serialized `ModuleRegistry`, lazy `mini` + non-destructive `Alt+F4` + unified `tauri-specta` IPC; (2) Native Win32 `processes` collector with `(pid, creation_time)` pinned-handle mutations, hardened `hygiene` `path_guard` + parallel `DirEntry` scan + STA batched `trash::delete_all` + serialized `startup`, and `power` `SmartIdle` / hardware-NIC accuracy; (3) Code-split `WindowRouter`, fixed `commandParser`/`PaletteShell`, cycle-safe windowed `processTree`, leak-free/race-free React hooks, and shared UI/format primitives; (4) `proptest` + `fast-check` property-testing suites and runtime smoke verification.

**Tech Stack:** Rust 1.94 (Edition 2024, MSRV 1.90), Tauri v2, `tauri-specta =2.0.0-rc.29`, `specta =2.0.0-rc.28`, `specta-typescript =0.0.15`, `windows 0.62`, `trash 5.4`, `proptest 1`, React 19, TypeScript `~5.9.3`, Vite 8, Tailwind v4, Vitest 5, `fast-check`, ESLint 10, `pnpm`, Windows PowerShell 5.1.

**Spec:** [docs/superpowers/specs/2026-12-08-milestone-2-5-hardening-design.md](../specs/2026-12-08-milestone-2-5-hardening-design.md)

## Global Constraints

- Follow all non-negotiable invariants in `AGENTS.md`: zero cross-module imports (`modules/a` <-> `modules/b`), zero-cost when disabled (zero threads/timers/OS handles), zero ring-0 drivers, Standard User default, isolated `unsafe` exclusively inside `src-tauri/src/core/platform/` with `// SAFETY:` comments, contract-first IPC (never hand-edit `src/shared/ipc/bindings.ts` or call raw `invoke()`), and zero silent bar-lowering (`#[allow]`, `@ts-ignore`, `eslint-disable`, skipped/weakened tests).
- Keep `typescript` pinned to `~5.9.3`, `sysinfo` untouched at `0.38.x` for Milestone 3, `specta-typescript` at `=0.0.15` with `BigIntExportBehavior::Fail`, and `src-tauri/build.rs` unified manifest intact.
- Use `pnpm` exclusively (never `npm`/`npx`) and Windows PowerShell 5.1 syntax (`;` + `$LASTEXITCODE`, never `&&`/`||`). If local `sccache` hits `os error 10054`, prefix Cargo commands with `$env:RUSTC_WRAPPER=''`.
- Keep all new dev-dependencies (`proptest`, `fast-check`) compliant with `src-tauri/deny.toml` (`MIT` / `Apache-2.0`).
- Keep visible UI copy strictly free of internal Win32 API jargon and preserve the *Swiss Precision Foundry* visual system in `DESIGN.md`.
- Regenerate bindings via PowerShell whenever Rust IPC signatures change: `$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS`.
- Every wave ends green on: `pnpm typecheck`, `pnpm lint`, `pnpm test`, `pnpm build`, `pnpm verify:safe-bundle`, `cargo fmt --manifest-path src-tauri/Cargo.toml --check`, `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `cargo build --manifest-path src-tauri/Cargo.toml`.

## Review Focus

1. **Elevated / PPL `ERROR_ACCESS_DENIED` processes under Standard User:** `list_processes` and `find_port_bindings` must never fail or omit elevated processes/ports; they must degrade cleanly to `access_limited = true`, `creation_time = None`, `exe_path = None`, and `priority = None`. *(Pinned in Task 5.)*
2. **Repeated `mini` window toggle / minimize-restore / `Alt+F4` hide:** Lazy creation must never collide with an existing hidden `"mini"` window, and `toggle_window(Main)` while minimized must unminimize and focus rather than hiding. *(Pinned in Task 3.)*
3. **Oversized audit entry (`> max_bytes`) or empty `audit.jsonl` with valid `audit.1.jsonl`:** `AuditLog` must never loop infinitely on rotation and `recent()` must span seamlessly into `audit.1.jsonl`. *(Pinned in Task 2.)*
4. **Mixed-case drive letters, trailing slashes, and nested NTFS junctions inside cache/artifact folders:** `path_guard` and `delete_permanently` must never follow nested reparse points and must tolerate locked/reparse siblings without aborting unlocked deletions. *(Pinned in Task 6.)*
5. **Hover-pause escape when filtering to 0 rows or switching tabs:** `ProcessExplorerTab` and `PortsTab` must reset `interactionPaused` when unmounted or emptied so live polling never sticks permanently on `"Paused on hover"`. *(Pinned in Task 11.)*

---

## File Structure Map

### Rust Backend (`src-tauri/`)
- Create `src-tauri/src/core/atomic_io.rs` — Unique-temp atomic JSON writer with RAII cleanup and Windows rename retry.
- Create `src-tauri/src/core/stoppable_thread.rs` — RAII `StoppableThread` primitive with serialized replacement and `Drop` signal+join.
- Modify `src-tauri/src/core/{mod,config,audit,module,event_bus}.rs` — Config hardening/sanitization, ring-buffered lock-safe `AuditLog`, serialized `ModuleRegistry` + `ModuleLifecycle` + `ModuleContext::record_audit`, cleaned `CoreEvent`.
- Modify `src-tauri/src/core/platform/{mod,processes,hygiene,power}.rs` — Shared `strip_verbatim_prefix`/`to_wide_null`, native Win32 process collector + pinned single-handle mutations + generic `collect_mib_table`, STA batch `trash::delete_all` + safe `delete_permanently` + `RegQueryInfoKeyW` + Known Folder Startup paths, separated Power watcher/dry-run baselines + hardware NIC LUID deltas + strict `parse_guid`.
- Modify `src-tauri/src/modules/processes/{mod,guard,types}.rs` — Single-port fast path, pinned-handle mutation delegation, full `self_pid` descendant & dynamic `%SystemRoot%` protection, `creation_time: Option<String>`.
- Modify `src-tauri/src/modules/hygiene/{path_guard,cache,startup,mod}.rs` — Ancestor-before-break junction fix, expanded forbidden roots, parallel `DirEntry::metadata()` scan, TOCTOU-minimized batch clean, mutex-serialized startup backups + corrupt preservation + path validation.
- Modify `src-tauri/src/modules/power/{keep_awake,smart_idle,mod}.rs` — `StoppableThread` migration, strict `SmartIdlePhase::Triggered` invariant, `Instant` elapsed delta, cancel watermark, shared `evaluate_thresholds`.
- Modify `src-tauri/src/runtime/{logging,state,windows,hotkeys,tray}.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/main.rs`, `src-tauri/tauri.conf.json` — Safe bounded rolling logger + fatal log preservation, serialized `mutate_config` + transactional mutations + `shutdown` once-guard, lazy `mini` + non-destructive `Alt+F4` + `hide_window` + blur-debounce, `MainSection` enum, `HotkeyStatusUpdatedEvent`, `start_minimized` zero-flash.
- Modify `src-tauri/src/ipc/{mod,commands,events}.rs`, `src-tauri/Cargo.toml` — `Builder::disable_serde_phases()`, `run_blocking` helper, `hide_window`, diff-only bindings write, `crate-type = ["rlib"]`, minimal `windows` features, `proptest` dev-dep.

### Frontend (`src/`)
- Create `src/shared/format.ts` — Unified `formatBytes`, `formatMemoryKb` (KB/MB/GB), `formatCpuTenths`.
- Create `src/shared/hooks/useTauriEvent.ts` — Unmount-safe Tauri event listener hook.
- Create `src/shared/ui/{ModuleHeader,ErrorBanner,ConfirmDialog}.tsx` — Shared module chrome, alert banner, native `<dialog>` confirmation primitive, and `resolveModuleUiState()`.
- Create `src/modules/processes/useTableWindow.ts` — ~40-line zero-dep fixed-height `<table>` windowing hook.
- Delete `src/modules/hygiene/formatBytes.ts` (consolidated into `src/shared/format.ts`).
- Modify `index.html`, `src/main.tsx`, `src/shared/ipc/index.ts`, `src/shared/hooks/{useThemeSync,useWindowControls}.ts`, `src/shared/ui/{ToastNotice.tsx,tokens.css}`, `src/app/**`, `src/modules/**`, `package.json` — Code-split `WindowRouter` & views, zero-FOWT, fixed `commandParser`/`PaletteShell`, spanning-forest `processTree` + windowed `ProcessExplorerTab`, generation-guarded hooks, preserved tab/view state, ARIA & UX fixes, `fast-check` property suites + regression tests.

---

## Wave 1 — Core Kernel, Persistence, Windows & IPC Foundation

### Task 1: Atomic JSON I/O, Config Hardening & Safe Logging

**Files:**
- Create: `src-tauri/src/core/atomic_io.rs`
- Modify: `src-tauri/src/core/mod.rs`, `src-tauri/src/core/config.rs`, `src-tauri/src/runtime/logging.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/main.rs`

**Interfaces:**
- Consumes: `crate::core::error::{AppError, ErrorCode}`
- Produces:
  - `core::atomic_io::atomic_write_json<T: Serialize>(path: &Path, value: &T, err_code: ErrorCode) -> Result<(), AppError>`
  - `ConfigStore::load_or_init(&self) -> Result<LoadedConfig, AppError>` (sanitizes loaded `AppConfig`, recovers `schemaVersion == 0` and JSON `null` defaults, preserves corrupt files with ms+seq suffix before atomic default write)
  - `runtime::logging::init_logging(data_dir: &Path) -> Option<tracing_appender::non_blocking::WorkerGuard>` (14-day cap, non-panicking fallback, debug stdout layer)

- [ ] **Step 1: Write failing unit tests in `core/atomic_io.rs` and `core/config.rs`**

```rust
// In core/atomic_io.rs tests:
// - atomic_write_json_creates_and_replaces_without_leaving_tmp_files
//   (asserts target content matches JSON and directory contains 0 `*.tmp` files)
// - concurrent_atomic_write_json_never_collides_on_tmp_path
//   (spawns 8 threads writing 20 iterations each to same target; asserts zero errors and final file parses as valid JSON)

// In core/config.rs tests:
// - schema_version_zero_recovers_as_corrupt_instead_of_failing_startup
//   (writes `{"schemaVersion": 0}`, asserts load_or_init returns Ok with ConfigNoticeKind::RecoveredCorrupt and preserves exact original bytes in backup)
// - migration_replaces_explicit_null_fields_with_defaults
//   (writes v1 JSON with `"paletteShortcut": null, "power": null, "hygiene": null`, asserts load_or_init migrates to v3 with valid defaults)
// - loaded_config_is_sanitized_before_returning
//   (writes v3 JSON with `idleMinutes: 0`, `staleDays: 9999`, 25 `projectScanRoots`, asserts loaded config clamps to `idle_minutes == 1`, `stale_days == 365`, `project_scan_roots.len() == 20`)
// - consecutive_corrupt_recoveries_within_same_second_produce_distinct_backups
//   (runs two corrupt recoveries back-to-back, asserts two distinct backup files exist)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml core::config::tests`
Expected: FAIL (new tests fail on `schemaVersion: 0`, `null` fields, unsanitized load, and `atomic_io` missing).

- [ ] **Step 3: Implement `core/atomic_io.rs`, harden `core/config.rs`, and harden `runtime/logging.rs` + `lib.rs` / `main.rs`**

1. Create `src-tauri/src/core/atomic_io.rs` (exported from `core/mod.rs`) implementing `pub fn atomic_write_json<T: Serialize>(path: &Path, value: &T, err_code: ErrorCode) -> Result<(), AppError>`:
   - Unique temp path `<filename>.<pid>.<ATOMIC_SEQ>.tmp` with RAII `TempFileGuard` deleting temp file on drop unless disarmed after rename.
   - `write_all`, `sync_all`, then `fs::rename` with 3 bounded retries (15ms, 30ms, 60ms) on `PermissionDenied` or Windows raw OS errors `5`/`32`.
2. Update `core/config.rs`:
   - Route `ConfigStore::save` through `atomic_write_json(path, cfg, ErrorCode::ConfigIo)`.
   - In `load_or_init`: treat `schemaVersion == 0` (or missing/non-u64) as corrupt recovery; keep `version > CONFIG_SCHEMA_VERSION` returning `ErrorCode::ConfigUnsupportedVersion`.
   - In `migrate_value`: replace keys whose value is `Value::Null` (not just absent keys) with defaults.
   - Always call `sanitize_app_config(&mut config)` (`power.smart_idle = config.power.smart_idle.sanitized(); config.hygiene = config.hygiene.sanitized();`) on every loaded config.
   - In `recover_corrupt_config`: copy/persist backup to `config.json.corrupt.<YYYYMMDDTHHMMSSmmmZ>-<seq>` BEFORE calling `self.save(&defaults)?` so a failed save never deletes `config.json`.
   - Remove unused `ConfigStore::path()` and unreachable `else` branch in `migrate_value`.
3. Update `runtime/logging.rs`, `lib.rs`, `main.rs`:
   - Build file appender via `RollingFileAppender::builder().rotation(Rotation::DAILY).filename_prefix("caliber.log").max_log_files(14).build(&log_dir)` returning `Option<WorkerGuard>` (never panic if unwritable).
   - Attach stdout `fmt` layer alongside file layer when `cfg!(debug_assertions)`.
   - In `lib.rs::run()`, log any fatal initialization error via `tracing::error!` BEFORE `_log_guard` drops (and before returning `Err` to `main.rs`).

- [ ] **Step 4: Run Rust verification**

Run: `cargo test --manifest-path src-tauri/Cargo.toml core::; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/core/atomic_io.rs src-tauri/src/core/mod.rs src-tauri/src/core/config.rs src-tauri/src/runtime/logging.rs src-tauri/src/lib.rs src-tauri/src/main.rs
git commit -m "fix(core,logging): harden atomic config persistence, schema recovery, and bounded logging"
```

---

### Task 2: Ring-Buffered Lock-Safe `AuditLog` & Shared Lifecycle Primitives

**Files:**
- Create: `src-tauri/src/core/stoppable_thread.rs`
- Modify: `src-tauri/src/core/mod.rs`, `src-tauri/src/core/audit.rs`, `src-tauri/src/core/module.rs`, `src-tauri/src/core/event_bus.rs`

**Interfaces:**
- Consumes: `crate::core::error::{AppError, ErrorCode}`
- Produces:
  - `core::audit::AuditLog` (`record` + `recent` synchronized under single `Mutex<AuditLogInner>` with 500-entry `VecDeque` ring buffer spanning `audit.1.jsonl`, single-buffer `write_all`, safe rotation, boot-nonce IDs)
  - `core::stoppable_thread::{StopSignal, StoppableThread}` (`StoppableThread::replace(&self, name: &str, f: impl FnOnce(StopSignal) + Send + 'static) -> Result<(), AppError>`, `StoppableThread::stop(&self)`, `impl Drop for StoppableThread`, `StopSignal::is_stopped()`, `StopSignal::wait_timeout(Duration) -> bool`)
  - `core::module::ModuleContext::record_audit(&self, entry: AuditEntry)`
  - `core::module::ModuleLifecycle` (`new()`, `start(&self, ctx: &ModuleContext)`, `stop(&self)`, `is_active(&self) -> bool`, `ensure_active(&self, display_name: &str) -> Result<ModuleContext, AppError>`, `context(&self) -> Option<ModuleContext>`)
  - `core::module::ModuleRegistry` (serialized `transition_lock`, error preservation on failed `stop()`, single-lock `statuses()`)

- [ ] **Step 1: Write failing unit tests in `core/audit.rs`, `core/stoppable_thread.rs`, and `core/module.rs`**

```rust
// In core/audit.rs tests:
// - recent_spans_rotated_backup_file_without_dropping_history
//   (sets max_bytes=220, records 3 entries triggering rotation, asserts recent(10) returns all 3 newest-first, and fresh AuditLog instance hydrating from disk also returns all 3)
// - oversized_entry_larger_than_max_bytes_records_without_looping (Review Focus #3)
//   (sets max_bytes=32, records 1 entry, asserts Ok and recent(5).len() == 1)
// - concurrent_record_and_recent_across_rotations_never_fail_with_io_error
//   (4 writer threads + 4 reader threads across 50 rotated entries; asserts 0 Err results)

// In core/stoppable_thread.rs tests:
// - drop_and_replace_join_previous_thread_before_returning
//   (spawns worker waiting on StopSignal, calls replace() then drops; asserts old worker exit counter incremented before new worker starts and active worker count == 0 after drop)

// In core/module.rs tests:
// - failed_stop_keeps_module_active_and_surfaces_error_health
//   (TestModule with fail_stop=true; asserts set_enabled(false) returns Err, status_for reports ModuleHealth::Error, and stop_all_reverse retries stop())
// - concurrent_start_and_stop_all_reverse_never_leave_active_module_after_shutdown
//   (blocks inside start() via barrier/condvar while stop_all_reverse runs; asserts serialized transition)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml core::audit::tests; cargo test --manifest-path src-tauri/Cargo.toml core::module::tests`
Expected: FAIL on rotated history, failed-stop health/retry, and missing `stoppable_thread`.

- [ ] **Step 3: Implement `StoppableThread`, harden `AuditLog`, `ModuleRegistry`, `ModuleLifecycle`, and `CoreEvent`**

1. Create `src-tauri/src/core/stoppable_thread.rs` (exported in `core/mod.rs`):
   - `StopSignal` wraps `Arc<(Mutex<bool>, Condvar)>` with `is_stopped(&self) -> bool`, `signal(&self)`, and `wait_timeout(&self, dur: Duration) -> bool` (returns `true` if stopped).
   - `StoppableThread` holds `Mutex<Option<(StopSignal, JoinHandle<()>)>>`. `replace()` acquires the mutex, stops+joins any existing worker first, spawns the new named thread while holding the mutex (preventing concurrent orphan leaks), and stores it. `stop()` and `Drop` signal and join.
2. Refactor `src-tauri/src/core/audit.rs`:
   - `AuditLogInner { ring: Option<VecDeque<AuditEntry>> }` inside `Mutex<AuditLogInner>` (cap `AUDIT_RING_CAPACITY = 500`).
   - Lazy hydration reads tail chunks backwards from `audit.jsonl` (up to 500 valid entries), then continues backwards into `audit.1.jsonl` if fewer than 500 entries were found.
   - `record()` formats `let payload = format!("{line}\n");`, writes via single `file.write_all(payload.as_bytes())` + `file.sync_data()`, rotates only when `current_len > 0 && current_len + payload.len() > max_bytes` (so oversized single entries don't loop), moves `audit.jsonl` safely without pre-deleting `audit.1.jsonl` before verifying rename/replace (Windows `MoveFileExW` / rename to `.old` → swap → remove `.old`), and updates `ring` if hydrated.
   - Prefix `AuditEntry.id` with process-unique boot nonce (`pid-boot_ms-seq`). Remove unused `AuditLog::path()`.
3. Update `src-tauri/src/core/module.rs`:
   - Add `ModuleContext::record_audit(&self, entry: AuditEntry)` that logs `tracing::warn!(error = %err, ...)` if `audit_log.record` fails and publishes `CoreEvent::AuditEntryRecorded` on success.
   - Add `ModuleLifecycle` struct encapsulating `RwLock<Option<ModuleContext>>` as single source of truth for module active state.
   - Add `transition_lock: Mutex<()>` to `ModuleRegistry` acquired across `set_enabled` and `stop_all_reverse`.
   - On failed `module.stop()`: store `enabled = false, active = true, last_error = Some(...)`; in `status_for()`: check `state.last_error` BEFORE `!state.enabled` so `ModuleHealth::Error` is never hidden.
   - Acquire `states.read()` once in `ModuleRegistry::statuses()` (recovering poisoned locks with `into_inner()` + `tracing::error!`). Remove unused `ModuleId::ALL`.
4. Update `src-tauri/src/core/event_bus.rs`: strip unused `Serialize`, `Deserialize`, `Type`, and `#[serde(...)]` from `CoreEvent`.

- [ ] **Step 4: Run Rust tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml core::; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/core/stoppable_thread.rs src-tauri/src/core/mod.rs src-tauri/src/core/audit.rs src-tauri/src/core/module.rs src-tauri/src/core/event_bus.rs
git commit -m "feat(core): add ring-buffered AuditLog, RAII StoppableThread, and serialized ModuleRegistry"
```

---

### Task 3: Transactional `AppRuntime`, Lazy `mini`, Non-Destructive `Alt+F4` & `hide_window`

**Files:**
- Modify: `src-tauri/src/runtime/state.rs`, `src-tauri/src/runtime/windows.rs`, `src-tauri/src/runtime/hotkeys.rs`, `src-tauri/src/runtime/tray.rs`, `src-tauri/src/lib.rs`, `src-tauri/tauri.conf.json`

**Interfaces:**
- Consumes: `core::atomic_io`, `core::module::{ModuleContext::record_audit, ModuleRegistry}`, `core::event_bus::CoreEvent`
- Produces:
  - `runtime::windows::hide_window(app: &AppHandle, label: WindowLabel) -> Result<(), AppError>`
  - `runtime::windows::toggle_window(app: &AppHandle, label: WindowLabel) -> Result<bool, AppError>` (lazy-creates `mini` via `WebviewWindowBuilder`, restores minimized `main`, debounces Palette blur-hide within 200ms)
  - `runtime::windows::navigate_main_view` using `emit_to("main", ...)` and erroring if `main` is missing *(keeps existing `&str` signature until Task 4 switches the IPC contract to `MainSection` atomically)*
  - `runtime::state::AppRuntime` (`config_write_lock` serialized `mutate_config`, transactional `set_module_enabled`/`persist_hygiene_config`/`persist_palette_shortcut`, `shutdown()` `AtomicBool` once-guard, consistent `bootstrap()`)
  - `runtime::hotkeys::parse_and_validate_shortcut` (idempotent canonical formatting e.g. `"Ctrl+Alt+P"`)

- [ ] **Step 1: Write failing unit tests in `runtime/state.rs` and `runtime/hotkeys.rs`**

```rust
// In runtime/state.rs tests:
// - concurrent_mutate_config_is_linearizable_and_matches_disk
//   (spawns two threads toggling distinct fields: theme vs start_minimized / module flags; asserts neither update is lost and in-memory config == disk config)
// - shutdown_is_idempotent_when_invoked_multiple_times
//   (calls runtime.shutdown() 3 times; asserts clean no-op after first teardown)
// - persist_hygiene_config_does_not_mutate_module_when_disk_write_fails
//   (points config path to an existing directory so save fails; asserts HygieneModule retains prior config)

// In runtime/hotkeys.rs tests:
// - parse_and_validate_shortcut_canonicalizes_modifier_and_key_casing_idempotently
//   (asserts "  ctrl+alt+p  " -> Some("Ctrl+Alt+P") and re-parsing yields identical string)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml runtime::`
Expected: FAIL on concurrent `mutate_config`, `persist_hygiene_config` failure rollback, and canonical hotkey casing.

- [ ] **Step 3: Implement transactional `AppRuntime`, lazy `mini`, non-destructive `Alt+F4`, `hide_window`, and canonical hotkeys**

1. `src-tauri/src/runtime/state.rs`:
   - Add `config_write_lock: Mutex<()>` held for the full read → apply → `config_store.save(&updated)` → `config.write()` inside `mutate_config` (also snapshot `bootstrap()` under `config_write_lock` or consistent read order, and propagate poisoned locks via `AppError` instead of silent defaults).
   - Add `shutdown_done: AtomicBool` once-guard in `AppRuntime::shutdown()`.
   - Make `set_module_enabled` roll back `registry.set_enabled(module, !enabled, &self.context)` if `mutate_config` fails; make `persist_hygiene_config` persist to disk first, then update `self.hygiene.update_config(sanitized)`.
   - Delegate all `record_audit` calls to `self.context.record_audit(entry)`.
2. `src-tauri/src/runtime/hotkeys.rs`:
   - Canonicalize valid shortcut strings deterministically (`Alt+Space`, `Ctrl+Shift+K`, etc.).
   - In `update_registered_hotkey`: if unregistering `prev_sc` fails, return `Err` instead of registering a second active shortcut; if registering `next_sc` fails and rollback `register(prev_sc)` also fails, return a structured state/error allowing `AppRuntime` to update `hotkey_status` to `Disabled`/`Conflict` instead of stale `Registered`.
3. `src-tauri/tauri.conf.json` & `src-tauri/src/runtime/windows.rs`:
   - Remove the static `mini` window entry from `tauri.conf.json` and set `main.visible = false` (zero flash on `start_minimized`; `lib.rs` `.setup()` calls `show_and_focus_main(&handle)` only when `!start_minimized`).
   - Add `ensure_mini_window(app: &AppHandle) -> Result<WebviewWindow, AppError>` using `WebviewWindowBuilder::new(app, "mini", WebviewUrl::App("index.html?window=mini".into()))` with `560×64`, min `420×56`, max `820×140`, position `(24, 24)`, `decorations(false)`, `transparent(true)`, `shadow(false)`, `always_on_top(true)`, `skip_taskbar(true)`, `visible(false)`, attaching `WindowEvent::CloseRequested => { api.prevent_close(); let _ = win.hide(); }`.
   - Attach `WindowEvent::CloseRequested => { api.prevent_close(); let _ = win.hide(); }` to `palette` as well as `main` and `mini`.
   - Track `LAST_PALETTE_BLUR_MS: AtomicU64` when `palette` hides on `Focused(false)`: in `toggle_window(Palette)`, if `!is_visible` and `< 200ms` elapsed since `LAST_PALETTE_BLUR_MS`, return `Ok(false)` instead of immediately reopening (cures Tray/Titlebar toggle bounce).
   - Fix `toggle_window(Main)`: check `window.is_minimized().unwrap_or(false)` before `is_visible`; if minimized, unminimize + show + focus and return `Ok(true)` (Review Focus #2).
   - Add `pub fn hide_window(app: &AppHandle, label: WindowLabel) -> Result<(), AppError>` (returns `Ok(())` cleanly if `mini` hasn't been created yet).
   - Emit `MainNavigateEvent` via `emit_to("main", ...)` and `PaletteOpenedEvent` via `emit_to("palette", ...)`; return `Err(AppError::unavailable(...))` if `main` is missing.
4. `src-tauri/src/lib.rs`:
   - Show `main` in `.setup()` only if `!start_minimized`.
   - On `RecvError::Lagged`, emit current `ConfigUpdatedEvent` + `PowerStateEvent` (if available) to resync frontends cleanly, without holding locks across `.emit()`.

- [ ] **Step 4: Run Rust tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml runtime::; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/runtime/ src-tauri/src/lib.rs src-tauri/tauri.conf.json
git commit -m "fix(runtime,windows): add serialized config mutations, lazy mini window, Alt+F4 hide, and hide_window"
```

---

### Task 4: Unified `tauri-specta` Contract (`disable_serde_phases`, `MainSection`, `run_blocking`) & Cargo Cleanup

**Files:**
- Modify: `src-tauri/src/core/event_bus.rs`, `src-tauri/src/runtime/{state,windows}.rs`, `src-tauri/src/ipc/{mod,commands,events}.rs`, `src-tauri/src/lib.rs`, `src-tauri/Cargo.toml`, `src/shared/ipc/bindings.ts` (regenerated), `src/shared/ipc/index.ts`, `src/app/AppShell.tsx`, `src/app/windows/PaletteShell.tsx`

**Interfaces:**
- Consumes: `runtime::windows::hide_window`, `runtime::state::AppRuntime`
- Produces:
  - `runtime::windows::MainSection` enum (`Monitor | Power | Processes | Hygiene | Audit | Settings`, `#[serde(rename_all = "kebab-case")]`)
  - `ipc::commands::hide_window(label: WindowLabel) -> Result<(), AppError>`
  - `ipc::commands::navigate_main_view(section: MainSection, query: Option<String>) -> Result<(), AppError>`
  - `ipc::events::HotkeyStatusUpdatedEvent { status: HotkeyStatus }`, `PaletteOpenedEvent { seq: u32 }`, `MainNavigateEvent { section: MainSection, query: Option<String> }`
  - Unified TypeScript exports in `src/shared/ipc/bindings.ts` and simplified `src/shared/ipc/index.ts` (zero `*_Serialize` aliases)

- [ ] **Step 1: Write failing IPC contract test in `ipc/mod.rs`**

```rust
// In ipc/mod.rs tests:
// - exported_bindings_contain_no_serde_phase_suffixes_and_include_hide_window
//   (asserts generated bindings do NOT contain "_Serialize" or "_Deserialize", and DO contain "hideWindow", "MainSection", and "hotkeyStatusUpdatedEvent")
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test --manifest-path src-tauri/Cargo.toml ipc::tests`
Expected: FAIL (bindings currently contain `_Serialize` and lack `hideWindow` / `MainSection`).

- [ ] **Step 3: Implement IPC helper, `disable_serde_phases()`, diff-only export, Cargo cleanup, and sync frontend IPC call sites**

1. `src-tauri/src/ipc/commands.rs`:
   - Add generic helper `async fn run_blocking<T, F>(label: &'static str, f: F) -> Result<T, AppError> where T: Send + 'static, F: FnOnce() -> Result<T, AppError> + Send + 'static`.
   - Convert all blocking disk/OS commands (`set_module_enabled`, `update_shell_settings`, `list_audit_entries`, `update_hygiene_config`, plus all 16 existing async commands) to use `run_blocking` (zero `fsync` or 5 MiB JSONL reads on Tauri's main UI thread; move `start_keep_awake` / `update_smart_idle` config persistence inside `run_blocking` too; in `update_palette_shortcut`, roll back OS registration if `persist_palette_shortcut` fails).
   - Add `#[tauri::command] #[specta::specta] pub fn hide_window(label: WindowLabel, app: tauri::AppHandle) -> Result<(), AppError>`.
   - Update `navigate_main_view` signature to take `section: MainSection`.
2. `src-tauri/src/runtime/windows.rs`, `src-tauri/src/core/event_bus.rs`, `src-tauri/src/runtime/state.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/ipc/events.rs` & `src-tauri/src/ipc/mod.rs`:
   - Add `MainSection` enum in `runtime/windows.rs` and switch `navigate_main_view` + `MainNavigateEvent.section` to `MainSection`.
   - Switch `PaletteOpenedEvent` to `{ pub seq: u32 }` driven by an `AtomicU32` counter in `runtime/windows.rs`.
   - Add `CoreEvent::HotkeyStatusChanged { status: HotkeyStatus }`, publish it from `AppRuntime::set_hotkey_status`, emit `HotkeyStatusUpdatedEvent` from `lib.rs`'s event bridge, and register `HotkeyStatusUpdatedEvent` + `commands::hide_window` in `ipc/mod.rs`.
   - Enable `.disable_serde_phases()` on `Builder::<tauri::Wry>::new()` in `build_specta_builder()`.
   - In `export_bindings_if_changed(builder: &Builder<tauri::Wry>, path: &Path)` (used by `lib.rs` debug boot — reusing the existing `specta_builder` instance instead of constructing it twice), only write `bindings.ts` if normalized content differs from disk.
3. `src-tauri/Cargo.toml`: set `crate-type = ["rlib"]` and verify minimal `tokio` features (`["sync", "rt-multi-thread"]` if `time` is unused).
4. Regenerate bindings (`$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS`).
5. Update `src/shared/ipc/index.ts` (remove all `*_Serialize as ...` aliases, export `MainSection`, `HotkeyStatusUpdatedEvent`), and update any TS compile breaks in `AppShell.tsx` / `PaletteShell.tsx` for `MainSection` / `PaletteOpenedEvent`.

- [ ] **Step 4: Run full Wave 1 verification gate**

Run:
```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test --manifest-path src-tauri/Cargo.toml; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm typecheck; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm lint; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm build; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm verify:safe-bundle
```
Expected: All 8 commands exit 0.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/Cargo.toml src-tauri/src/core/event_bus.rs src-tauri/src/runtime/ src-tauri/src/ipc/ src-tauri/src/lib.rs src/shared/ipc/ src/app/
git commit -m "refactor(ipc): unify specta types via disable_serde_phases, add MainSection/hide_window, and offload blocking commands"
```

---

## Wave 2 — Win32 Engines (`processes`, `hygiene`, `power`)

### Task 5: Native Win32 `processes` Collector, Pinned Single-Handle Mutations & Fast Single-Port Lookup

**Files:**
- Modify: `src-tauri/Cargo.toml`, `src-tauri/src/core/platform/mod.rs`, `src-tauri/src/core/platform/processes.rs`, `src-tauri/src/modules/processes/{mod,guard,types}.rs`, `src-tauri/src/ipc/commands.rs`, `src/shared/ipc/bindings.ts` (regenerated), `src/shared/ipc/index.ts`, `src/modules/processes/{useProcessesState,ProcessesView,ProcessExplorerTab,PortsTab}.tsx` (pass `creationTime`)

**Interfaces:**
- Consumes: `core::module::{ModuleContext::record_audit, ModuleLifecycle}`, `core::platform::{strip_verbatim_prefix, to_wide_null}`
- Produces:
  - `ProcessInfo.creation_time: Option<String>` and `PortBinding.creation_time: Option<String>`
  - `terminate_process(pid: u32, expected_name: String, expected_creation_time: Option<String>) -> Result<TerminateResult, AppError>`
  - `set_process_priority(pid: u32, expected_name: String, expected_creation_time: Option<String>, priority: ProcessPriority) -> Result<(), AppError>`
  - `ProcessesPlatform` methods: `list_processes`, `inspect_process(pid)`, `list_port_bindings`, `terminate_process_verified(pid, validator)`, `set_process_priority_verified(pid, priority, validator)`, `reveal_path_in_explorer`, `reset_cache`
  - `guard::validate_mutation_target(pid, actual_name, exe_path, actual_creation_time, expected_name, expected_creation_time, self_pid, is_self_descendant) -> Result<(), AppError>`

- [ ] **Step 1: Write failing unit tests in `modules/processes/guard.rs`, `modules/processes/mod.rs`, and `core/platform/processes.rs`**

```rust
// In modules/processes/guard.rs tests:
// - protects_self_descendants_and_expanded_critical_system_names
//   (asserts is_self_descendant=true -> Err(ProtectedProcess); asserts "msmpeng.exe", "sihost.exe", "Secure System" -> protected=true)
// - exe_path_fallback_catches_systemroot_critical_binary_when_name_is_pid_fallback
//   (asserts name="PID 612", exe_path=Some("<SystemRoot>\\System32\\lsass.exe") -> protected=true; asserts name="cmd.exe", exe_path=Some("<SystemRoot>\\System32\\cmd.exe") -> protected=false)
// - rejects_same_name_pid_reuse_when_creation_time_differs
//   (asserts pid=4242, actual_name="node.exe", actual_creation_time=Some("200"), expected_name="node.exe", expected_creation_time=Some("100") -> Err(ProcessNotFound))

// In modules/processes/mod.rs tests:
// - find_port_bindings_uses_single_pid_inspect_without_calling_list_processes
//   (MockProcessesPlatform counts list_processes calls; asserts find_port_bindings(3000) returns binding with list_processes_calls == 0)
// - terminate_and_priority_do_not_call_list_processes_and_verify_pinned_identity
//   (asserts terminate_process and set_process_priority succeed with list_processes_calls == 0)
// - elevated_access_denied_process_degrades_gracefully_in_snapshot_and_ports (Review Focus #1)
//   (mock process with access_limited=true, exe_path=None, creation_time=None, priority=None; asserts snapshot and find_port_bindings succeed and mark access_limited=true)

// In core/platform/processes.rs tests:
// - cpu_delta_computes_exact_interval_percentage_and_handles_first_tick_zero
//   (pure math test: first tick -> 0; second tick 100ms proc / 1000ms sys -> 100 tenths = 10.0%; zero delta -> 0)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml processes`
Expected: FAIL on missing `creation_time`, `list_processes_calls > 0`, and missing `self_descendant` / `exe_path` tests.

- [ ] **Step 3: Implement native Win32 process collector, pinned single-handle mutations, generic IP table parser, and updated IPC**

1. Add `Win32_System_Diagnostics_ToolHelp`, `Win32_System_ProcessStatus`, and `Wdk_System_Threading` to `windows` features in `src-tauri/Cargo.toml`.
2. Move shared `strip_verbatim_prefix` and `to_wide_null` into `src-tauri/src/core/platform/mod.rs` (unifying `core/platform/{processes,hygiene}.rs`).
3. Replace `sysinfo` inside `src-tauri/src/core/platform/processes.rs` with native Win32 collection (all `unsafe` blocks documented with `// SAFETY:`):
   - Enumerate via `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)` + `Process32FirstW`/`Process32NextW`.
   - Read system times once via `GetSystemTimes`; compute interval CPU% via `(delta_proc_100ns / delta_sys_100ns) * 100.0` (clamped `0.0..=100.0` → `cpu_tenths: u16`; tick 1 records baseline and returns `0`).
   - Per PID (skipping handle open on PID 0/4): open ONE `HANDLE` (`PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION`, fallback `PROCESS_QUERY_LIMITED_INFORMATION`), read `GetProcessTimes` (`creation_time`, `kernel+user`), `K32GetProcessMemoryInfo` (`WorkingSetSize`), `GetPriorityClass`, and on `(pid, creation_time)` cache miss read `QueryFullProcessImageNameW` + `NtQueryInformationProcess(ProcessCommandLineInformation)`. Close handle before continuing (**0 handles retained between ticks**); prune exited keys each tick and clear on `reset_cache()`.
   - Implement `inspect_process(pid)` (single-PID lookup for `find_port_bindings` and `reveal_process_folder`).
   - Implement pinned single-handle `terminate_process_verified` and `set_process_priority_verified`: open ONE handle (`PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE` or `PROCESS_SET_INFORMATION`), read `QueryFullProcessImageNameW` + `GetProcessTimes` + bounded parent-chain self-descendant check (max depth 6 via `NtQueryInformationProcess(ProcessBasicInformation)`, verifying `ancestor.creation_time <= child.creation_time`), invoke `validator(PinnedProcessIdentity) -> Result<(), AppError>`, then call `TerminateProcess` / `SetPriorityClass` on that exact pinned handle.
   - Run `SHOpenFolderAndSelectItems` inside `reveal_path_in_explorer` on a fresh STA `std::thread::spawn` (avoiding MTA `RPC_E_CHANGED_MODE`).
   - Collapse all 4 IP table functions into one generic `collect_mib_table<Row, F>` using `bOrder = false`, reusable cached `Vec<u32>` scratch buffer, explicit truncation retry/error when `required > actual_size`, and IPv6 `dwLocalScopeId` preserved in dedup key.
4. Update `modules/processes/guard.rs` and `modules/processes/mod.rs`:
   - Compute `self_descendants` via BFS in `build_snapshot` (covering WebView2 Browser → Renderer/GPU tree).
   - Resolve `%SystemRoot%` dynamically for the `exe_path` fallback check; add `"secure system"`, `"msmpeng.exe"`, `"sihost.exe"`.
   - Migrate `ProcessesModule` to `ModuleLifecycle` + guard `stop()` against late `snapshot()` repopulating the cache; remove `O(N log N)` `.to_ascii_lowercase()` allocations in `sort_by`.
5. Update `ipc/commands.rs`, regenerate `bindings.ts`, and wire `expectedCreationTime` through `useProcessesState.ts` / `ProcessesView.tsx` / `ProcessExplorerTab.tsx` / `PortsTab.tsx` (passing `proc.creationTime ?? null`).

- [ ] **Step 4: Run Rust + Frontend verification**

Run:
```powershell
$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS
cargo test --manifest-path src-tauri/Cargo.toml; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm typecheck; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm test
```
Expected: All checks PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/Cargo.toml src-tauri/src/core/platform/ src-tauri/src/modules/processes/ src-tauri/src/ipc/ src/shared/ipc/ src/modules/processes/
git commit -m "perf(processes): replace sysinfo with native Win32 collector, pinned-handle mutations, and fast port lookup"
```

---

### Task 6: `hygiene` Path Guard Hardening, Parallel `DirEntry` Scan & STA Batch Recycle Bin

**Files:**
- Modify: `src-tauri/src/modules/hygiene/path_guard.rs`, `src-tauri/src/modules/hygiene/cache.rs`, `src-tauri/src/core/platform/hygiene.rs`, `src-tauri/src/modules/hygiene/mod.rs`

**Interfaces:**
- Consumes: `core::platform::strip_verbatim_prefix`
- Produces:
  - `path_guard::validate_candidate_under_canonical_root(canon_root: &Path, candidate: &Path) -> Result<PathBuf, AppError>`
  - `HygienePlatform::delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus>` (runs `trash::delete_all` on dedicated fresh STA `std::thread::spawn` + targeted per-survivor classification)
  - Hardened `delete_permanently(&self, path: &Path) -> DeleteStatus` (non-reparse recursive removal, clears `FILE_ATTRIBUTE_READONLY` on verified non-reparse cache files, separates `Locked` `32`/`33` from ACL `Failed` `5`)

- [ ] **Step 1: Write failing unit tests in `modules/hygiene/path_guard.rs`, `modules/hygiene/cache.rs`, and `core/platform/hygiene.rs`**

```rust
// In modules/hygiene/path_guard.rs tests:
// - rejects_self_referencing_and_bounce_back_ancestor_junctions (Windows mklink /J)
//   (creates root\loop -> root and root\out -> outside + outside\back -> root\sub; asserts validate_candidate_under_root rejects both!)
// - forbids_users_programdata_programfiles_subtrees_and_unc_roots
//   (asserts is_forbidden_root rejects C:\Users, C:\ProgramData, %ProgramFiles%\Common Files, %UserProfile%\Documents, \\?\UNC\server\share)
// - normalize_comparable_handles_unc_and_mixed_case_drive_letters (Review Focus #4)

// In modules/hygiene/cache.rs tests:
// - discover_stale_artifacts_never_recurses_into_unmarked_node_modules_or_target
//   (creates node_modules/nested_pkg/package.json + node_modules/nested_pkg/node_modules without root package.json; asserts 0 artifacts found)
// - clean_caches_uses_batch_recycle_bin_and_tolerates_locked_siblings (Review Focus #4)
//   (mock platform verifying delete_batch_to_recycle_bin called once per target batch, locked sibling recorded without aborting unlocked deletions)

// In core/platform/hygiene.rs tests:
// - delete_permanently_clears_readonly_file_and_refuses_junction_without_deleting_outside_target (Review Focus #4)
//   (creates TempDir with read-only file + NTFS junction pointing to outside_dir\keep.txt; asserts read-only file deleted, junction skipped/refused, outside_dir\keep.txt untouched)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene`
Expected: FAIL on ancestor junction bypass, forbidden roots, read-only permanent delete, and batch recycle bin.

- [ ] **Step 3: Implement `path_guard`, parallel `DirEntry` scan, STA batch Recycle Bin, and safe permanent delete**

1. `src-tauri/src/modules/hygiene/path_guard.rs`:
   - In ancestor loop: invoke `is_reparse_or_symlink(ancestor)?` **BEFORE** comparing `canon_anc == canon_root` or breaking on `!starts_with`.
   - Fix `normalize_comparable` for `\\?\UNC\host\share` → `\\host\share`; perform Windows case-insensitive component prefix checks consistently.
   - Remove dead `ends_with(":\\")` line; forbid drive roots, `C:\Users`, `C:\ProgramData`, `%WINDIR%` (+ subtrees), `%SYSTEMROOT%` (+ subtrees), `%PROGRAMFILES%` (+ subtrees), `%PROGRAMFILES(X86)%` (+ subtrees), `%USERPROFILE%`, `%USERPROFILE%\Documents`, `%USERPROFILE%\Desktop`, `%USERPROFILE%\AppData`, and UNC share roots; fail closed when `WINDIR`/`SYSTEMROOT` are unset.
   - Export `validate_candidate_under_canonical_root(canon_root: &Path, candidate: &Path)` and reuse it in `cache.rs` batch loops.
2. `src-tauri/src/modules/hygiene/cache.rs`:
   - Replace double `fs::symlink_metadata` calls in `walk_dir_safe` and `discover_stale_artifacts_in_dir` with single `entry.metadata()` (zero extra syscalls on Windows via `WIN32_FIND_DATAW`).
   - Parallelize `scan_known_target` across targets and `discover_stale_artifacts_in_dir` across project scan roots using `std::thread::scope`.
   - Never recurse into `node_modules`, `target`, `.git`, `.hg`, `.svn`, `.venv`, `dist`, `build`, `.next`, `vendor`, `__pycache__`, `.gradle`, `.vs` regardless of sibling manifests.
   - Include `package-lock.json`, `yarn.lock`, and top-level `src` directory mtime in `project_activity_days`.
   - In `clean_caches`: measure candidate sizes first, then re-validate every candidate via `validate_candidate_under_canonical_root` immediately before dispatching `platform.delete_batch_to_recycle_bin(&batch)` (for non-permanent) or `platform.delete_permanently(&path)` (for permanent).
3. `src-tauri/src/core/platform/hygiene.rs`:
   - Implement `delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus>` spawning a dedicated fresh STA `std::thread::spawn` that runs `trash::delete_all(paths)` once; for any path still existing on disk afterward, runs individual `trash::delete(p)` on that same STA thread to classify exact `Locked` vs `Failed` status.
   - Rewrite `delete_permanently` using `fs::symlink_metadata`: refuse reparse points; for directories walk children without following reparse points; on verified non-reparse files clear `readonly(false)` if set before `remove_file`; map sharing violations (`32`/`33`) to `DeleteStatus::Locked` and ACL errors (`5`) to `DeleteStatus::Failed`.

- [ ] **Step 4: Run Rust tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/modules/hygiene/path_guard.rs src-tauri/src/modules/hygiene/cache.rs src-tauri/src/core/platform/hygiene.rs
git commit -m "fix(hygiene): close path_guard junction/TOCTOU gaps, parallelize DirEntry scan, and batch Recycle Bin on STA thread"
```

---

### Task 7: `hygiene` Startup Concurrency, Corrupt-Backup Preservation & `RegQueryInfoKeyW` Fix

**Files:**
- Modify: `src-tauri/src/modules/hygiene/startup.rs`, `src-tauri/src/modules/hygiene/mod.rs`, `src-tauri/src/core/platform/hygiene.rs`

**Interfaces:**
- Consumes: `core::atomic_io::atomic_write_json`, `core::module::ModuleLifecycle`, `modules::hygiene::path_guard`
- Produces:
  - Mutex-serialized `HygieneModule::set_startup_entry_enabled` with corrupt backup preservation (`startup-backup.json.corrupt.<ts>`), rollback on backup-save failure, and `path_guard`-validated folder restore
  - `Win32HygienePlatform`: `RegQueryInfoKeyW`-sized `enumerate_run_key`, first-NUL `decode_reg_string`, `SHGetKnownFolderPath` Startup folders, strict `ERROR_FILE_NOT_FOUND` reporting on `delete_hkcu_run_value`

- [ ] **Step 1: Write failing unit tests in `modules/hygiene/startup.rs` and `core/platform/hygiene.rs`**

```rust
// In modules/hygiene/startup.rs tests:
// - corrupt_backup_json_is_preserved_and_returns_error_instead_of_wiping
//   (writes "{broken" to startup-backup.json, calls set_startup_entry_enabled; asserts Err(ConfigIo/Internal), backup preserved as *.corrupt.*, and original entry untouched)
// - restore_folder_entry_rejects_backup_paths_outside_allowed_directories
//   (crafts startup-backup.json pointing original_file_path outside startup dir; asserts Err(PathNotAllowed) and file not moved)
// - decode_reg_string_stops_at_first_nul_and_ignores_trailing_garbage
//   (passes UTF-16LE bytes for "app.exe\0garbage\0"; asserts decoded == "app.exe")
// - distinct_whitespace_names_do_not_collide_in_entry_id
//   (asserts make_entry_id(HkcuRun, "MyApp") != make_entry_id(HkcuRun, " MyApp "))
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene::startup; cargo test --manifest-path src-tauri/Cargo.toml core::platform::hygiene`
Expected: FAIL on corrupt backup wipe, unvalidated restore path, NUL trailing bytes, and ID collision.

- [ ] **Step 3: Implement serialized startup store, validation, rollback, and Win32 registry/folder fixes**

1. `src-tauri/src/modules/hygiene/mod.rs`: migrate to `ModuleLifecycle` and add `startup_lock: Mutex<()>` held across `list_startup_entries` / `set_startup_entry_enabled`.
2. `src-tauri/src/modules/hygiene/startup.rs`:
   - Replace custom temp write in `save_backup_store` with `core::atomic_io::atomic_write_json`.
   - On corrupt `startup-backup.json`, copy/rename to `startup-backup.json.corrupt.<ms-seq>` and return `AppError::internal(ErrorCode::Internal, ...)` instead of `unwrap_or_default()`.
   - Validate `backup_file_path` (under `data_dir/disabled-startup`) and `original_file_path` (under user Startup folder) with `path_guard` before moving; use `fs::symlink_metadata` in `read_folder_entries` and reject symlinks during cross-volume fallback move.
   - Roll back OS registry/file mutation if `save_backup_store` fails; clean up superseded disabled-startup file on reinstall; add atomic counter nonce to backup filenames; carry `expand_env` from the first registry lookup so disabling HKCU entries does not enumerate registry keys twice.
   - Stop trimming value names in `make_entry_id` (case-fold only, preserving leading/trailing spaces).
3. `src-tauri/src/core/platform/hygiene.rs`:
   - Query `RegQueryInfoKeyW` once before `RegEnumValueW` to allocate exact `max_value_name_len + 1` and `max_value_len` buffers (never drops ≥260-char value names).
   - Extract `open_hkcu_run_write()` helper; stop `decode_reg_string` at the first `0u16`; preserve whitespace-only value names; return `Err` instead of `Ok(())` when `RegDeleteValueW` hits `ERROR_FILE_NOT_FOUND`; resolve user/common Startup folders via `SHGetKnownFolderPath(FOLDERID_Startup / FOLDERID_CommonStartup)` with `%APPDATA%`/`%ProgramData%` fallback.

- [ ] **Step 4: Run Rust tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/modules/hygiene/ src-tauri/src/core/platform/hygiene.rs
git commit -m "fix(hygiene): serialize startup backups, preserve corrupt stores, validate restore paths, and fix RegEnumValueW sizing"
```

---

### Task 8: `power` `StoppableThread` Migration, `SmartIdle` `Triggered` Invariant & Hardware NIC Delta

**Files:**
- Modify: `src-tauri/src/modules/power/keep_awake.rs`, `src-tauri/src/modules/power/smart_idle.rs`, `src-tauri/src/modules/power/mod.rs`, `src-tauri/src/core/platform/power.rs`

**Interfaces:**
- Consumes: `core::stoppable_thread::{StopSignal, StoppableThread}`, `core::module::{ModuleContext::record_audit, ModuleLifecycle}`
- Produces:
  - Leak-free `KeepAwakeController` and `SmartIdleController` backed by `StoppableThread`
  - `SmartIdleEngine`: strict `Triggered` lock until `user_idle_seconds < required_idle_seconds`, cancel cooldown watermark, shared `evaluate_thresholds`
  - `PowerPlatform::sample_idle_metrics_dry_run(&self)` (isolated baseline from background watcher), hardware-only per-LUID `sample_net_kbps`, strict `parse_guid`, non-silent `DisplayOff` error propagation

- [ ] **Step 1: Write failing unit tests in `modules/power/smart_idle.rs`, `modules/power/keep_awake.rs`, `modules/power/mod.rs`, and `core/platform/power.rs`**

```rust
// In modules/power/smart_idle.rs tests:
// - triggered_phase_does_not_retrigger_after_background_cpu_or_net_spike_without_user_input
//   (triggers SmartIdle -> phase=Triggered; feeds high CPU spike with user_idle_seconds still > required -> asserts phase stays Triggered; drops CPU low again for 60s -> asserts zero second Trigger; feeds user_idle_seconds=0 -> asserts phase returns to Monitoring)
// - cancel_countdown_does_not_immediately_rearm_without_user_input
//   (cancels during CountingDown; feeds idle samples with same high user_idle_seconds; asserts does not re-enter CountingDown until user input or full reset interval)

// In modules/power/keep_awake.rs tests:
// - concurrent_start_calls_never_orphan_execution_state_thread
//   (spawns 4 threads calling start() concurrently, then stop(); asserts every thread_id that called set(true) called set(false) and active_threads == 0)

// In core/platform/power.rs tests:
// - parse_guid_rejects_plus_sign_and_unbalanced_braces
//   (asserts "+0000001-+002-+003-+004-+00000000005" and "{{381b4222-f694-41f0-9685-ff5bb260df2e" return Err(InvalidInput))
// - per_interface_luid_delta_ignores_disconnected_nic_drop
//   (pure helper test: NIC A drops from 10MB->removed while NIC B increases 1MB->2MB -> reports 1MB delta, not 0)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml power`
Expected: FAIL on `Triggered` re-fire, `parse_guid("+...")`, and cancel watermark.

- [ ] **Step 3: Implement `StoppableThread` migration, `SmartIdleEngine` invariants, and `Win32PowerPlatform` accuracy fixes**

1. `modules/power/keep_awake.rs`: replace manual session thread with `StoppableThread` + single `Mutex<KeepAwakeInner>` protecting both thread replacement and state transitions (eliminates concurrent orphan threads and expiry-overwrite race).
2. `modules/power/smart_idle.rs`:
   - Replace manual watcher handle with `StoppableThread` and measure actual `Instant::now()` elapsed seconds between wakeups (immune to spurious `Condvar` wakeups).
   - Extract `evaluate_thresholds(cfg, sample)` shared by live tick and dry-run.
   - In `SmartIdleEngine::evaluate`: handle `SmartIdlePhase::Triggered` BEFORE the `!meets_all` reset so `Triggered` exits ONLY when `sample.user_idle_seconds < required_idle_seconds`.
   - Store `canceled_at_idle_secs: Option<u64>` in `cancel_countdown()` so re-arming requires user input (`user_idle_seconds < canceled_at_idle_secs`) or a full `required_idle_seconds` additional elapsed idle period.
3. `modules/power/mod.rs`: migrate to `ModuleLifecycle` (only mark active after watcher starts cleanly — fixes half-active rollback bug); stop calling `list_power_plans()` on Keep Awake / Smart Idle actions and avoid double enumeration in `switch_power_plan`; normalize GUIDs before comparing `previous_plan`.
4. `core/platform/power.rs`:
   - Separate `watcher_baselines` vs `dry_run_baselines` (returning `None` instead of `Some(0)` when `total == 0` or `elapsed_ms == 0`).
   - In `sample_net_kbps`: check `InterfaceAndOperStatusFlags` (`HardwareInterface` set and `FilterInterface` unset) and compute per-`InterfaceLuid.Value` `HashMap<u64, u64>` deltas.
   - Tighten `parse_guid` with `.bytes().all(|b| b.is_ascii_hexdigit())` and exact balanced optional `{...}`; return `Err` when `SendMessageTimeoutW` returns `0` during `DisplayOff`.

- [ ] **Step 4: Run full Wave 2 verification gate**

Run:
```powershell
cargo fmt --manifest-path src-tauri/Cargo.toml --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test --manifest-path src-tauri/Cargo.toml; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --manifest-path src-tauri/Cargo.toml
```
Expected: All 4 commands exit 0.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/modules/power/ src-tauri/src/core/platform/power.rs
git commit -m "fix(power): adopt RAII StoppableThread, enforce SmartIdle Triggered invariant, and filter hardware NIC deltas"
```

---

## Wave 3 — Frontend Speed, Correctness & Shared UI Primitives

### Task 9: Shared UI Primitives, `src/shared/format.ts`, `useTauriEvent` & `ToastNotice` Hardening

**Files:**
- Create: `src/shared/format.ts`, `src/shared/hooks/useTauriEvent.ts`, `src/shared/ui/ModuleHeader.tsx`, `src/shared/ui/ErrorBanner.tsx`, `src/shared/ui/ConfirmDialog.tsx`
- Modify: `src/shared/ui/ToastNotice.tsx`, `src/shared/ui/ToastNotice.test.tsx`, `src/shared/ui/tokens.css`, `src/shared/hooks/useThemeSync.ts`, `src/shared/hooks/useWindowControls.ts`
- Delete: `src/modules/hygiene/formatBytes.ts`

**Interfaces:**
- Consumes: `src/shared/ipc` (`AppError`, `ModuleStatus`), `src/shared/ui/{StatusDot,cn}`
- Produces:
  - `src/shared/format.ts`: `formatBytes(bytes: number | null | undefined): string`, `formatMemoryKb(memoryKb: number): string` (scales KB → MB → GB), `formatCpuTenths(cpuTenths: number): string`
  - `src/shared/hooks/useTauriEvent.ts`: `useTauriEvent<T>(subscribe: (cb: (payload: T) => void) => Promise<() => void>, handler: (payload: T) => void, enabled?: boolean)`
  - `src/shared/ui/ModuleHeader.tsx`: `<ModuleHeader title status actions? />` + `resolveModuleUiState(status, opts)`
  - `src/shared/ui/ErrorBanner.tsx`: `<ErrorBanner error onDismiss />`
  - `src/shared/ui/ConfirmDialog.tsx`: `<ConfirmDialog open title description confirmLabel confirmTone busy onConfirm onCancel>{children}</ConfirmDialog>`
  - `ToastNotice`: accepts `{ id: number; message: string; tone?: ... } | null` (or optional `noticeKey?: number`) with independent `hoveredRef` / `focusedRef` reset on close/change

- [ ] **Step 1: Write failing Vitest tests in `src/shared/ui/ToastNotice.test.tsx` and `src/shared/format.test.ts`**

```ts
// In src/shared/ui/ToastNotice.test.tsx:
// - hover then manual close does NOT lock out auto-dismiss on subsequent toasts
//   (renders toast 1, mouseEnter, clicks Dismiss, renders toast 2 with fake timers, advances autoDismissMs -> asserts onDismiss called!)
// - mouseLeave does NOT prematurely dismiss while Dismiss button retains keyboard focus
// - repeated identical message with incremented noticeKey restarts auto-dismiss timer

// In src/shared/format.test.ts:
// - formatMemoryKb scales 512 -> "512 KB", 12800 -> "12.5 MB", 4404019 -> "4.20 GB"
// - formatBytes handles null/undefined/0 cleanly as "0 B"
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `pnpm vitest run src/shared/ui/ToastNotice.test.tsx src/shared/format.test.ts`
Expected: FAIL on hover+close lockout and missing `src/shared/format.ts`.

- [ ] **Step 3: Implement shared primitives, `useTauriEvent`, and fix `ToastNotice` / `useThemeSync` / `useWindowControls` / `tokens.css`**

1. Create `src/shared/format.ts` (`formatBytes`, `formatMemoryKb`, `formatCpuTenths`); delete `src/modules/hygiene/formatBytes.ts` (update Hygiene/Processes imports in Tasks 11–12 or immediately so `pnpm typecheck` stays green — update `HygieneView.tsx` & `processTree.ts` re-exports in this task so the commit is green!).
2. Create `src/shared/hooks/useTauriEvent.ts` holding latest handler in a ref and guarding late-resolving `listen()` promises with `let active = true; ... if (!active) unlisten();`.
3. Create `src/shared/ui/{ModuleHeader.tsx,ErrorBanner.tsx,ConfirmDialog.tsx}` matching `DESIGN.md` tokens (single `<dialog>` `showModal()`/`setAttribute("open")` fallback without conflicting `backdrop:bg-black/55` classes).
4. Fix `ToastNotice.tsx`: separate `hoveredRef` and `focusedRef`, clear both whenever `message` becomes `null` or `noticeKey` changes, honor `autoDismissMs` on resume, and eliminate timer resets from unstable `onDismiss` references via ref.
5. Fix `useWindowControls.ts`: monotonic sequence counter for `isMaximized()` resize checks and remove dead `startDragging` export.
6. Fix `useThemeSync.ts`: remove unused `dataset.theme` write; prevent forcing `"dark"` before bootstrap resolves when theme is unknown.
7. Update `src/shared/ui/tokens.css`: remove global `text-rendering: optimizeLegibility` so dense 1s-updating tables stay on Chromium's fast text path.

- [ ] **Step 4: Run frontend checks**

Run: `pnpm typecheck; if ($LASTEXITCODE -eq 0) { pnpm lint }; if ($LASTEXITCODE -eq 0) { pnpm test }`
Expected: All PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src/shared/ src/modules/hygiene/ src/modules/processes/processTree.ts
git commit -m "refactor(ui): add shared module primitives, formatters, useTauriEvent, and fix ToastNotice lockout"
```

---

### Task 10: Code-Split `WindowRouter`, Zero-FOWT & Command Palette Fixes

**Files:**
- Modify: `index.html`, `src/main.tsx`, `src/app/WindowRouter.tsx`, `src/app/palette/commandParser.ts`, `src/app/palette/commandParser.test.ts`, `src/app/windows/PaletteShell.tsx`, `src/app/windows/MiniShell.tsx`, `src/app/AppShell.tsx`, `src/app/views/AuditLogView.tsx`, `src/app/views/SettingsView.tsx`

**Interfaces:**
- Consumes: `commands.hideWindow`, `events.hotkeyStatusUpdatedEvent`, `MainSection`, `useTauriEvent`, `ErrorBanner`
- Produces:
  - Code-split `WindowRouter` (`React.lazy` chunks for `AppShell`, `MiniShell`, `PaletteShell`) and lazy module views inside `AppShell`
  - Fixed `buildPaletteCommands` matching all dynamic queries (`:8080`, `port :5173`, `kill :3000`, `awake 1.5h`, `awake 60m`, `awake 120m`, `awake 2 hours`, disabled `awake off` / `power high`)
  - Nonce-based `NavigationRequest { section: MainSection; query: string | null; nonce: number }`

- [ ] **Step 1: Write failing tests in `src/app/palette/commandParser.test.ts` and `src/app/AppShell.test.tsx`**

```ts
// In src/app/palette/commandParser.test.ts:
// - dynamic queries with shorthand/unit rewrites always match when modules are enabled
//   (asserts ":8080", "port :5173", "kill :3000", "port 00080", "awake 1.5h", "awake 60m", "awake 120m", "awake 2 hours", "awake 30 mins", "awake 45min" all return non-empty results with expected action at index 0; asserts "awake 1m" uses singular "1 minute")
// - disabled power fallback still surfaces enable action for "awake off" and "power high"

// In src/app/AppShell.test.tsx:
// - deduplicates audit entries when auditLogUpdatedEvent races with initial load
// - routes mainNavigateEvent and Ctrl+1..6 through navigateTo with fresh nonce
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `pnpm vitest run src/app/palette/commandParser.test.ts src/app/AppShell.test.tsx`
Expected: FAIL on `:8080`, `awake 1.5h`, `awake 120m`, and audit dedup.

- [ ] **Step 3: Implement code splitting, zero-FOWT, Command Palette fixes, and Shell/Audit/Settings fixes**

1. `index.html` / `src/main.tsx`: synchronously apply `.window-transparent` on `document.documentElement` when `?window=mini` or `?window=palette` before first paint.
2. `src/app/WindowRouter.tsx`: switch to `React.lazy` for `AppShell`, `MiniShell`, and `PaletteShell` wrapped in `<Suspense fallback={null}>`; lazy-load module views inside `AppShell.tsx`.
3. `src/app/palette/commandParser.ts`: include raw `normalized` query string inside `keywords` for all dynamic command builders (`:port`, `port`, `kill`, `awake`, `clean`), fix `"1 minute"` singular grammar, and add `"off"` / `"high"` / `"balanced"` / `"saver"` aliases to disabled-Power fallback keywords.
4. `src/app/windows/PaletteShell.tsx`:
   - Replace every dismissal `commands.toggleWindow("palette")` with `commands.hideWindow("palette")`.
   - Defer initial IPC hydration until first `paletteOpenedEvent` (stop firing `getAppBootstrap`/`getPowerState` while hidden at boot) and subscribe via `useTauriEvent` (`configUpdatedEvent`, `powerStateEvent`, `hotkeyStatusUpdatedEvent`, `paletteOpenedEvent`), removing duplicated `hydrate`/`reloadPaletteContext` code.
   - Wrap `buildPaletteCommands` in `useMemo`; remove no-op `backdrop-blur-xl`; fix ARIA `role="combobox"`, `aria-activedescendant`, remove nested `<button>` inside `role="option"`, skip disabled items on `ArrowUp`/`ArrowDown`, and `scrollIntoView({ block: "nearest" })`.
5. `src/app/windows/MiniShell.tsx`: replace `toggleWindow("mini")` close button with `hideWindow("mini")`, subscribe via `useTauriEvent`, remove no-op `backdrop-blur-xl`.
6. `src/app/AppShell.tsx`, `AuditLogView.tsx`, `SettingsView.tsx`:
   - Subscribe to all Tauri events via `useTauriEvent` (including `hotkeyStatusUpdatedEvent`); deduplicate `auditEntries` by `id` and remove redundant `loadAuditEntries()` calls after actions that emit `auditLogUpdatedEvent`.
   - Use `{ section: MainSection, query: string | null, nonce: number }` for deep-link navigation; route `mainNavigateEvent` and `Ctrl+1..6` through `navigateTo()`.
   - Hoist `WORKBENCH_ITEMS` / `SYSTEM_ITEMS` constants, extract one nav item renderer, avoid layout-thrashing sidebar transitions where unneeded, and replace inline danger alert banner with `<ErrorBanner>`.
   - Memoize `AuditLogView` filtering + single-pass outcome counts; in `SettingsView`, keep typed hotkey draft in input when `onUpdatePaletteShortcut` rejects it.

- [ ] **Step 4: Run frontend checks**

Run: `pnpm typecheck; if ($LASTEXITCODE -eq 0) { pnpm lint }; if ($LASTEXITCODE -eq 0) { pnpm test }; if ($LASTEXITCODE -eq 0) { pnpm build }`
Expected: All PASS with 0 warnings; `dist/assets/` contains split chunks for `MiniShell` and `PaletteShell`.

- [ ] **Step 5: Commit**

```powershell
git add index.html src/main.tsx src/app/
git commit -m "perf(shell,palette): code-split windows, fix dynamic command matching, hideWindow race, and ARIA combobox"
```

---

### Task 11: `processTree.ts` Spanning-Forest Fix & 60fps Windowed `ProcessExplorerTab` / `useProcessesState`

**Files:**
- Create: `src/modules/processes/useTableWindow.ts`
- Modify: `src/modules/processes/processTree.ts`, `src/modules/processes/processTree.test.ts`, `src/modules/processes/useProcessesState.ts`, `src/modules/processes/ProcessExplorerTab.tsx`, `src/modules/processes/PortsTab.tsx`, `src/modules/processes/TerminateDialog.tsx`, `src/modules/processes/ProcessesView.tsx`, `src/modules/processes/ProcessesView.test.tsx`

**Interfaces:**
- Consumes: `src/shared/format.ts`, `src/shared/ui/{ModuleHeader,ErrorBanner,ConfirmDialog}`, `ProcessInfo.creationTime`
- Produces:
  - Cycle-free, depth-consistent `buildCollapsibleTreeRows` / `buildFlatRows` in `processTree.ts`
  - `useTableWindow({ itemCount, rowHeight, overscan, scrollRef })` returning `{ startIndex, endIndex, topSpacerPx, bottomSpacerPx }`
  - Generation-guarded `useProcessesState` preserving view/tab state without polling while hidden

- [ ] **Step 1: Write failing Vitest tests in `src/modules/processes/processTree.test.ts` and `src/modules/processes/ProcessesView.test.tsx`**

```ts
// In src/modules/processes/processTree.test.ts:
// - two_node_cycle_never_double_counts_cpu_memory_or_descendants
//   ([{pid:1,parentPid:2,cpuTenths:10,memoryKb:100},{pid:2,parentPid:1,cpuTenths:20,memoryKb:200}] -> collapsed root displayCpuTenths==30, displayMemoryKb==300, descendantCount==1; expanded child has hasChildren==false)
// - deep_chain_beyond_depth_8_never_teleports_nodes_to_depth_0_or_vanishes_on_collapse
//   (14-node chain P0..P13 -> expanded emits all 14 under P0 with visual depth clamped <= 8; collapsed P0 emits 1 row with descendantCount==13)
// - search_reports_filtered_matching_descendant_count

// In src/modules/processes/ProcessesView.test.tsx:
// - hover_pause_resets_when_filter_empties_table_or_tab_switches (Review Focus #5)
// - out_of_order_snapshot_response_never_overwrites_newer_snapshot
// - terminate_keeps_busy_until_post_terminate_refresh_completes_even_during_poll
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `pnpm vitest run src/modules/processes/`
Expected: FAIL on cycle double-counting, depth-14 chain, hover-pause reset, and out-of-order response.

- [ ] **Step 3: Implement spanning-forest `processTree.ts`, `useTableWindow.ts`, memoized rows, and hardened `useProcessesState`**

1. `src/modules/processes/processTree.ts`:
   - Re-export `formatCpuTenths` / `formatMemoryKb` from `@/shared/format`.
   - Pre-tokenize `normalizedQuery` once (`const tokens = ...`); use module-level `const NAME_COLLATOR = new Intl.Collator(undefined, { sensitivity: "base" })`.
   - Build a deterministic cycle-free spanning forest (break cycles deterministically by lowest PID in cycle becoming root) BEFORE rolling up `SubtreeStats` so no back-edges exist, memory/CPU/descendant counts are exact, and expanded cycles never show phantom chevrons.
   - Walk full tree depth while clamping only visual `depth = Math.min(realDepth, 8)` (`MAX_VISUAL_DEPTH = 8`); track `matchingDescendantCount` for search mode; guard orphan fallback loop with `if (visited.size < processes.length)`.
2. `src/modules/processes/useTableWindow.ts`: ~40-line scroll-listener hook over a container ref calculating visible `[startIndex, endIndex)` + top/bottom spacer pixel heights for native `<table>` `<tbody>` spacer `<tr>` rows.
3. `src/modules/processes/ProcessExplorerTab.tsx` & `PortsTab.tsx`:
   - Wrap tree/flat builds and `totalCpuTenths` in `useMemo`; render windowed rows using `useTableWindow` + `React.memo` row component with stable callbacks (eliminates `INITIAL_VISIBLE_ROWS` cliff).
   - Reset `interactionPaused` to `false` via `useEffect` whenever visible row count hits `0` or component unmounts (Review Focus #5); add `onFocusCapture`/`onBlurCapture` to `PortsTab` too.
   - Fix `"1 child process"` singular grammar; add `<caption>` and `scope="col"` on both tables; make `PortsTab` row keys collision-free (`${protocol}-${localAddr}-${localPort}-${pid}-${state}-${idx}`).
4. `src/modules/processes/useProcessesState.ts`, `TerminateDialog.tsx`, `ProcessesView.tsx`:
   - Add monotonic `requestSeqRef` ignoring stale snapshots; clear `settled`/`rawSnapshot` when `active` flips `false`; surface polling errors in degraded/error state; keep `busyAction` active through forced post-terminate refresh (bypassing poll `inFlightRef` suppression); pass `noticeKey` to `ToastNotice`.
   - Adopt `<ModuleHeader>`, `<ErrorBanner>`, and `<ConfirmDialog>` (in `TerminateDialog.tsx`).

- [ ] **Step 4: Run frontend checks**

Run: `pnpm typecheck; if ($LASTEXITCODE -eq 0) { pnpm lint }; if ($LASTEXITCODE -eq 0) { pnpm test }`
Expected: All PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src/modules/processes/
git commit -m "perf(processes): fix processTree cycles/depth, add windowed table rendering, and eliminate polling races"
```

---

### Task 12: `Hygiene` & `Power` Async Race Fixes, Tab State Retention & Shared Primitive Adoption

**Files:**
- Modify: `src/modules/hygiene/{useHygieneState,HygieneView,CacheCleanerTab,StartupManagerTab,CleanConfirmDialog,HygieneView.test}.tsx`, `src/modules/power/{usePowerState,PowerView,KeepAwakeSection,PowerPlansSection,SmartIdleSection,PowerView.test}.tsx`, `src/modules/monitor/MonitorView.tsx`, `src/app/AppShell.tsx`

**Interfaces:**
- Consumes: `src/shared/ui/{ModuleHeader,ErrorBanner,ConfirmDialog}`, `src/shared/format.ts`, `src/shared/hooks/useTauriEvent.ts`
- Produces:
  - Race-free `useHygieneState` (lazy startup tab fetch, monotonic scan/startup seq IDs, `cleaning` active through post-clean refresh, preserved `includeProjects`, cleared cleaned selections) and `usePowerState` (loading skeleton on disable→enable, `useTauriEvent`, monotonic seq IDs)
  - Preserved `Hygiene` `scanReport` and `Processes`/`Hygiene` tab UI state across tab & view switches (without background polling when hidden)

- [ ] **Step 1: Write failing Vitest tests in `HygieneView.test.tsx` and `PowerView.test.tsx`**

```ts
// In src/modules/hygiene/HygieneView.test.tsx:
// - keeps cleaning busy until post-clean rescan completes and preserves includeProjects flag
// - does not eagerly call listStartupEntries while on default Caches tab; loads on switching to Startup tab
// - prevents adding duplicate project scan roots and allows backspacing staleDays input cleanly

// In src/modules/power/PowerView.test.tsx:
// - renders loading skeleton (not blank ready state) when Power transitions from disabled to enabled
// - highlights custom duration cleanly (does not falsely highlight 1h preset for 45m Keep Awake)
// - PowerPlansSection supports keyboard arrow navigation across radio group
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `pnpm vitest run src/modules/hygiene/HygieneView.test.tsx src/modules/power/PowerView.test.tsx`
Expected: FAIL on re-enable blank state, eager startup fetch, `cleaning` timing, and custom preset highlight.

- [ ] **Step 3: Implement Hygiene, Power, Monitor & Shell state retention upgrades**

1. `src/modules/hygiene/*`:
   - Add monotonic sequence counters to `runDryRunScan` and `refreshStartup`; defer `listStartupEntries()` until Startup tab is opened.
   - Keep `cleaning = true` until post-clean `scanHygieneCaches` completes; preserve `lastIncludeProjects` on post-clean rescan; clear cleaned target/artifact selections after successful clean; keep `CleanConfirmDialog` `permanent` checkbox stable while `busy` (reset only on dialog close).
   - Sync `staleDaysInput` / `includeProjects` with `config` prop updates; fix numeric input backspacing (`string` draft committed & clamped on blur/submit); deduplicate `projectScanRoots` before adding and only clear input on successful save; avoid StrictMode double-scan on deep-link and don't discard deep-link when Hygiene is disabled.
   - Adopt `<ModuleHeader>`, `<ErrorBanner>`, `<ConfirmDialog>`, and `formatBytes` from `@/shared/format`.
2. `src/modules/power/*`:
   - In `usePowerState`: reset `loading = true` when `enabled` flips `false -> true`, add monotonic request seq counter, migrate event subscription to `useTauriEvent`, add `ToastNotice` feedback parity.
   - In `KeepAwakeSection`: recognize custom non-preset durations without falsely selecting `"60"` (`1h`).
   - In `SmartIdleSection`: fix numeric input backspacing/upper-clamping (`240` / `90` / `100000`) via string draft + clamp on commit; adopt `<ConfirmDialog>` for Sleep confirmation.
   - In `PowerPlansSection`: implement proper roving `tabIndex` + ArrowUp/ArrowDown/ArrowLeft/ArrowRight radio group navigation without disabling the currently checked radio button.
   - Adopt `<ModuleHeader>` and `<ErrorBanner>` in `PowerView.tsx` and `MonitorView.tsx`.
3. `src/app/AppShell.tsx`: preserve `Hygiene` scan state / `Processes` & `Hygiene` tab state across switches (e.g., lift lightweight cached report/tab state or keep inactive tab panel mounted with `hidden` while gating polling strictly on `isViewVisible`).

- [ ] **Step 4: Run full Wave 3 verification gate**

Run:
```powershell
pnpm typecheck; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm lint; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm build; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm verify:safe-bundle
```
Expected: All 5 commands exit 0.

- [ ] **Step 5: Commit**

```powershell
git add src/modules/hygiene/ src/modules/power/ src/modules/monitor/ src/app/AppShell.tsx
git commit -m "fix(hygiene,power,ui): fix async races, preserve tab state, and adopt shared UI primitives"
```

---

## Wave 4 — Property-Based Testing Fortress & Runtime Smoke Verification

### Task 13: Rust `proptest` Suites (4 Suites)

**Files:**
- Modify: `src-tauri/Cargo.toml`, `src-tauri/src/modules/hygiene/path_guard.rs`, `src-tauri/src/modules/processes/guard.rs`, `src-tauri/src/core/platform/power.rs`, `src-tauri/src/core/platform/hygiene.rs`, `src-tauri/src/modules/hygiene/startup.rs`, `src-tauri/src/modules/power/smart_idle.rs`, `src-tauri/src/modules/power/keep_awake.rs`, `src-tauri/src/core/config.rs`, `src-tauri/src/core/audit.rs`

**Interfaces:**
- Consumes: All hardened Rust modules from Waves 1–2
- Produces: 4 `proptest!` suites executing inside default `cargo test` in ≤15s total

- [ ] **Step 1: Add `proptest = "1"` under `[dev-dependencies]` in `src-tauri/Cargo.toml`**

Verify lockfile resolves cleanly and all new transitive licenses satisfy `src-tauri/deny.toml`.

- [ ] **Step 2: Write the 4 `proptest` suites**

1. **`path_guard` (`modules/hygiene/path_guard.rs`):**
   - `prop_zero_escape_and_reparse_rejection`: generates random nested paths, `..` segments, sibling prefix traps (`foo` vs `foobar`), mixed case, and Windows `mklink /J` junctions; proves every `Ok(p)` is strictly inside `canon_root` with zero reparse points along the path.
   - `prop_forbidden_root_closure`: generates random casing/slash variants and subpaths of forbidden roots; proves closure.
2. **Process Guard, GUID & Startup (`guard.rs`, `platform/power.rs`, `platform/hygiene.rs`, `startup.rs`):**
   - `prop_protection_totality_and_identity_soundness`: arbitrary `(pid, name, exe_path, creation_time, is_self_descendant)` proves protected targets always return `Err(ProtectedProcess)` and `Ok(())` requires exact name + creation_time match.
   - `prop_guid_roundtrip_and_strict_hex_rejection`: arbitrary 16 bytes roundtrip losslessly; arbitrary strings with `'+'` or unbalanced braces return `Err(InvalidInput)`.
   - `prop_decode_reg_string_stops_at_first_nul` & `prop_startup_disable_restore_roundtrip`: arbitrary UTF-16LE + trailing bytes; randomized `(name, command, expand_env)` disable→restore roundtrip leaves identical registry state and empty backup.
3. **`SmartIdleEngine` & `KeepAwakeController` (`smart_idle.rs`, `keep_awake.rs`):**
   - `prop_smart_idle_trigger_safety_and_single_fire`: arbitrary sequences of `(IdleMetricsSample, keep_awake_active, tick_secs, cancel)` prove never triggers when Keep Awake active, respects hysteresis + grace period, and never triggers twice without `user_idle_seconds < required_idle_seconds`.
   - `prop_keep_awake_thread_affinity_and_zero_leak`: randomized start/stop/drop sequences prove every `set(true)` pairs with `set(false)` on the exact same `ThreadId` and 0 threads remain after `stop()`.
4. **`ConfigStore` & `AuditLog` (`config.rs`, `audit.rs`):**
   - `prop_config_load_never_panics_and_always_sanitizes`: arbitrary byte strings and JSON `Value`s with random `schemaVersion` prove panic-freedom, `schemaVersion == 0` recovery, exact corrupt byte preservation, and post-load bounds (`1..=240`, `1..=365`, `roots <= 20`).
   - `prop_audit_log_preserves_integrity_across_rotations`: arbitrary UTF-8 `AuditEntry` payloads + random `max_bytes` prove newest-first ordering, JSONL integrity, and cross-rotation `recent(limit)` continuity.

- [ ] **Step 3: Run Rust test & clippy suite**

Run: `cargo test --manifest-path src-tauri/Cargo.toml; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
Expected: All unit + property tests PASS in ≤15s with 0 warnings.

- [ ] **Step 4: Commit**

```powershell
git add src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/src/
git commit -m "test(core,modules): add proptest property suites for path_guard, process guard, SmartIdle, config, and audit"
```

---

### Task 14: Frontend `fast-check` Suites, Targeted Regression Tests & Final Gate

**Files:**
- Modify: `package.json`, `pnpm-lock.yaml`, `src/modules/processes/processTree.test.ts`, `src/app/palette/commandParser.test.ts`
- Create: `src/app/windows/PaletteShell.test.tsx`

**Interfaces:**
- Consumes: Hardened Wave 3 frontend modules
- Produces: 2 `fast-check` property suites (`processTree`, `commandParser`), `PaletteShell` regression suite, and full verified green tree ready for Milestone 3

- [ ] **Step 1: Install `fast-check` as a dev dependency**

Run: `pnpm add -D fast-check`
Expected: `fast-check` added to `devDependencies` in `package.json` and `pnpm-lock.yaml`.

- [ ] **Step 2: Write `fast-check` property suites and `PaletteShell.test.tsx`**

1. **`processTree` (`src/modules/processes/processTree.test.ts`):**
   - `fc.property` generating arbitrary directed PID graphs (cycles, self-loops, orphans, depth-20 chains, shuffled orders):
     - Every unique PID appears **exactly once** when expanded with empty query.
     - Sum of `displayMemoryKb` across collapsed top-level roots equals `sum(p.memoryKb)`.
     - Shuffling input array produces identical `rows`.
     - Every row with `hasChildren === true` produces `>= 1` visible child when expanded, and `descendantCount` equals actual visible descendants.
     - Every `isSearchContext === true` row has `>= 1` non-context matching descendant.
2. **`commandParser` (`src/app/palette/commandParser.test.ts`):**
   - `fc.property` generating valid queries across `:port`, `port :N`, `port N`, `kill N`, `kill :N`, `awake <N><m|min|mins|h|hours>`, `awake <decimal>h`, and `clean <target>`:
     - Every query parsed by `parseDynamic*Query` appears at index `0` of `buildPaletteCommands(q, allEnabledCtx)` with matching action type.
3. **`PaletteShell.test.tsx`:**
   - Verifies no IPC calls fire before `paletteOpenedEvent`, verifies `hideWindow("palette")` (never `toggleWindow`) is called on Escape and after `navigateMainView`, verifies ARIA `combobox` / `aria-activedescendant` and arrow-key skipping of disabled items.

- [ ] **Step 3: Run full end-to-end automated verification gate**

Run:
```powershell
pnpm typecheck; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm lint; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm test; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm build; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
pnpm verify:safe-bundle; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo fmt --manifest-path src-tauri/Cargo.toml --check; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo test --manifest-path src-tauri/Cargo.toml; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
cargo build --manifest-path src-tauri/Cargo.toml
```
Expected: All 9 commands exit 0.

- [ ] **Step 4: Commit**

```powershell
git add package.json pnpm-lock.yaml src/
git commit -m "test(frontend): add fast-check property suites for processTree and commandParser plus PaletteShell tests"
```

- [ ] **Step 5: Live Runtime Smoke Check (`pnpm tauri dev`)**

Verify manually on live Windows host:
1. Cold start with `start_minimized = false` vs `true` (zero window flash).
2. `Alt+Space` opens Palette instantaneously; test `:3000`, `awake 1.5h`, `open processes`, `clean cargo` (all match, zero auto-reopen).
3. Press `Alt+F4` on `palette` and `mini` → hides cleanly, re-opens cleanly on next toggle; verify `mini` creates lazily on first toggle.
4. `Processes` Live 1s polling: smooth 60fps scrolling across all processes, hover/Ctrl pauses without visual jump, hover→empty-search unpauses cleanly, `Reveal in Explorer` opens folder, attempting to kill Caliber/WebView2 refuses as Protected.
5. `Hygiene`: fast parallel scan, batched Recycle Bin cleanup on `%TEMP%` tolerating locked files, Startup toggle with zero layout shift and `ToastNotice` hover+close recovery.
6. Tray Quit exits cleanly with zero orphan threads or console errors.
