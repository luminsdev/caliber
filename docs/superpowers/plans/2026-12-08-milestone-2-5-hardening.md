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
- Create `src-tauri/src/core/atomic_io.rs` — Unique-temp atomic JSON writer (`atomic_write_json`) and `rename_with_retry` with RAII cleanup and Windows sharing-violation retry.
- Create `src-tauri/src/core/stoppable_thread.rs` — RAII `StoppableThread` primitive (`Default`) with `StopSignal::wait()`, deadline-looped `wait_timeout`, self-join guard, and `Drop` signal+join.
- Modify `src-tauri/src/core/{mod,config,audit,module,event_bus}.rs` — Config UTF-8/schema-0/null hardening & sanitization, ring-buffered lock-safe `AuditLog` (zero `unsafe`), serialized `ModuleRegistry` (`set_enabled_locked`, `shutting_down`, error recovery) + `ModuleLifecycle` + `ModuleContext::record_audit`, cleaned `CoreEvent`.
- Modify `src-tauri/src/core/platform/{mod,processes,hygiene,power}.rs` — Shared `strip_verbatim_prefix`/`to_wide_null`, native Win32 process collector (`Vec<u64>` command line, 15.6ms CPU baseline protection) + pinned single-handle mutations + ToolHelp PPL fallback + generic `collect_mib_table`, chunked STA batch `trash::delete_all` + iterative safe `delete_permanently` + `RegQueryInfoKeyW` + `CoTaskMemFree`-guarded Known Folder Startup paths, separated Power watcher/dry-run baselines + hardware NIC LUID deltas + `SendNotifyMessageW` `DisplayOff` + strict cross-platform `parse_guid`.
- Modify `src-tauri/src/modules/processes/{mod,guard,types}.rs` — Single-port fast path, pinned-handle mutation delegation + `snapshot_gate`, full `self_pid` descendant & dynamic `%SystemRoot%` protection, `creation_time: Option<String>`.
- Modify `src-tauri/src/modules/hygiene/{path_guard,cache,startup,mod}.rs` — Fail-closed ancestor junction fix, split subtree vs exact-root forbidden list, `validate_destination_under_root`, bounded-worker parallel `DirEntry::metadata()` scan, TOCTOU-minimized batch clean, mutex-serialized startup backups + corrupt rename preservation + destination validation.
- Modify `src-tauri/src/modules/power/{keep_awake,smart_idle,mod}.rs` — Two-lock deadlock-free `StoppableThread` migration, explicit `ctx` handoff in `start()`, strict `SmartIdlePhase::Triggered` invariant, `Instant` elapsed delta, cancel watermark, shared `evaluate_thresholds`.
- Modify `src-tauri/src/runtime/{logging,state,windows,hotkeys,tray}.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/main.rs`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/palette-window.json` — Safe bounded rolling logger + fatal log preservation, `Clone`-able `Arc<AppRuntimeInner>` + acyclic lock hierarchy + transactional mutations + `shutdown` once-guard, async off-main-thread lazy `mini` + `MINI_WINDOW_LOCK` + non-destructive `Alt+F4` + `hide_window` + blur-debounce, `MainSection` enum, `HotkeyStatusUpdatedEvent` (subscribed before registration), `start_minimized` zero-flash.
- Modify `src-tauri/src/ipc/{mod,commands,events}.rs`, `src-tauri/Cargo.toml` — `Builder::disable_serde_phases()`, `run_blocking` helper, `hide_window`, async `toggle_window`/`update_palette_shortcut`, `std::env::temp_dir()` diff-only bindings write, `crate-type = ["rlib"]`, minimal `windows` features (incl. `Win32_System_Kernel`), lean `proptest` (`default-features = false, features = ["std"]`).

### Frontend (`src/`)
- Create `public/window-init.js` — Static CSP-compliant (`default-src 'self'`) pre-paint script applying `.window-transparent` for `?window=mini` / `?window=palette`.
- Create `src/shared/format.ts` — Unified `formatBytes`, `formatMemoryKb` (KB/MB/GB), `formatCpuTenths`.
- Create `src/shared/hooks/useTauriEvent.ts` — Unmount-safe, React-Hooks-v7 compliant Tauri event listener hook accepting stable event sources.
- Create `src/shared/ui/{ModuleHeader,ErrorBanner,ConfirmDialog}.tsx` and `src/shared/ui/moduleState.ts` — Shared module chrome, non-component `resolveModuleUiState()` (satisfying `react-refresh/only-export-components`), alert banner, and jsdom-safe native `<dialog>` confirmation primitive.
- Create `src/modules/processes/useTableWindow.ts` — ~40-line zero-dep jsdom-safe fixed-height `<table>` windowing hook.
- Delete `src/modules/hygiene/formatBytes.ts` (consolidated into `src/shared/format.ts`).
- Modify `index.html`, `eslint.config.js`, `src/shared/ipc/index.ts`, `src/shared/hooks/{useThemeSync,useWindowControls}.ts`, `src/shared/ui/{SegmentedControl.tsx,ToastNotice.tsx,tokens.css}`, `src/app/**`, `src/modules/**`, `package.json` — Code-split `WindowRouter` (keeping `AppShell` views synchronous for View Transitions & `<h1>` focus), CSP-safe zero-FOWT, priority-boosted `commandParser` + first-open-safe `PaletteShell`, iterative spanning-forest `processTree` + windowed `ProcessExplorerTab`, generation-guarded React-Hooks-v7 compliant hooks, lifted view/tab cache in `AppShell`, ARIA & UX fixes, `fast-check` property suites + regression tests.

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
  - `core::atomic_io::rename_with_retry(src: &Path, dst: &Path, err_code: ErrorCode) -> Result<(), AppError>`
  - `ConfigStore::load_or_init(&self) -> Result<ConfigLoadResult, AppError>` (sanitizes loaded `AppConfig`, recovers non-UTF-8 bytes, `schemaVersion == 0`, and JSON `null` defaults, preserves corrupt files with `%Y%m%dT%H%M%S%3fZ-<seq>` suffix via `create_new` copy before atomic default write)
  - `runtime::logging::init_logging(data_dir: &Path) -> Option<tracing_appender::non_blocking::WorkerGuard>` (14-day cap, non-panicking fallback, single debug stdout layer)

- [ ] **Step 1: Write failing unit tests in `core/atomic_io.rs` and `core/config.rs`**

```rust
// In core/atomic_io.rs tests:
// - atomic_write_json_creates_and_replaces_without_leaving_tmp_files
//   (asserts target content matches JSON and directory contains 0 `*.tmp` files)
// - concurrent_atomic_write_json_never_collides_on_tmp_path
//   (spawns 8 threads writing 20 iterations each to same target; asserts zero errors and final file parses as valid JSON)

// In core/config.rs tests:
// - schema_version_zero_recovers_as_corrupt_instead_of_failing_startup
//   (writes `{"schemaVersion": 0}`, asserts load_or_init returns Ok with notice.code == ErrorCode::ConfigCorrupt and preserves exact original bytes in backup)
// - non_utf8_bytes_recover_as_corrupt_preserving_exact_bytes
//   (writes `[0xFF, 0xFE, 0x00, 0x80]`, asserts load_or_init recovers defaults with notice.code == ErrorCode::ConfigCorrupt and backup matches exact raw bytes)
// - migration_replaces_explicit_null_fields_with_defaults
//   (writes v1 JSON with `"paletteShortcut": null, "power": null, "hygiene": null`, asserts load_or_init migrates to v3 with valid defaults)
// - loaded_config_is_sanitized_before_returning
//   (writes v3 JSON with `idleMinutes: 0`, `staleDays: 9999`, 25 `projectScanRoots`, asserts loaded config clamps to `idle_minutes == 1`, `stale_days == 365`, `project_scan_roots.len() == 20`)
// - consecutive_corrupt_recoveries_within_same_second_produce_distinct_backups
//   (runs two corrupt recoveries back-to-back, asserts two distinct backup files exist)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml core::config::tests`
Expected: FAIL (new tests fail on `schemaVersion: 0`, non-UTF-8 bytes, `null` fields, unsanitized load, and `atomic_io` missing).

- [ ] **Step 3: Implement `core/atomic_io.rs`, harden `core/config.rs`, and harden `runtime/logging.rs` + `lib.rs` / `main.rs`**

1. Create `src-tauri/src/core/atomic_io.rs` (exported from `core/mod.rs`) implementing `pub fn atomic_write_json<T: Serialize>(path: &Path, value: &T, err_code: ErrorCode) -> Result<(), AppError>` and `pub fn rename_with_retry(src: &Path, dst: &Path, err_code: ErrorCode) -> Result<(), AppError>`:
   - Create parent dir via `fs::create_dir_all` if needed; create unique temp path `<filename>.<pid>.<ATOMIC_SEQ>.tmp` using `OpenOptions::new().write(true).create_new(true)` with RAII `TempFileGuard` deleting temp file on drop unless disarmed after rename.
   - `write_all`, `sync_all`, **explicitly close/drop the `File` handle** before renaming (Windows fails `rename` with `ERROR_SHARING_VIOLATION` if open), then `rename_with_retry` with 3 bounded retries (15ms, 30ms, 60ms) on `PermissionDenied` or Windows raw OS errors `5`, `32`, `33`.
2. Update `core/config.rs`:
   - Route `ConfigStore::save` through `atomic_write_json(&self.path, cfg, ErrorCode::ConfigIo)`.
   - In `load_or_init`: read raw bytes (`fs::read`) and validate UTF-8 (`std::str::from_utf8`), recovering via `recover_corrupt_config` on invalid UTF-8; treat `schemaVersion == 0` (or missing/non-u64) as corrupt recovery; keep `version > CONFIG_SCHEMA_VERSION` returning `ErrorCode::ConfigUnsupportedVersion`.
   - In `migrate_value`: replace keys whose value is `Value::Null` (not just absent keys) with defaults.
   - Always call `sanitize_app_config(&mut config)` (`power.smart_idle = config.power.smart_idle.sanitized(); config.hygiene = config.hygiene.sanitized();`) on every loaded config; normalize `/` to `\` in `HygieneConfig::sanitized()`'s dedup key so `"C:/Dev"` and `"C:\\Dev"` deduplicate identically.
   - In `recover_corrupt_config`: write corrupt backup to `config.json.corrupt.<%Y%m%dT%H%M%S%3fZ>-<seq>` via `create_new(true)` copy BEFORE calling `self.save(&defaults)?` so a failed save never deletes `config.json`.
   - Remove unused `ConfigStore::path()` and unreachable `else` branch in `migrate_value`.
3. Update `runtime/logging.rs`, `lib.rs`, `main.rs`:
   - Build file appender via `RollingFileAppender::builder().rotation(Rotation::DAILY).filename_prefix("caliber.log").max_log_files(14).build(&log_dir)` returning `Option<WorkerGuard>` (never panic if unwritable).
   - Attach stdout `fmt` layer alongside file layer when `cfg!(debug_assertions)` (without attaching a duplicate stdout layer if file appender init fell back to stderr).
   - Wrap post-`init_logging` startup in `lib.rs::run()` so any fatal initialization error logs via `tracing::error!` BEFORE `_log_guard` drops (and never add `eprintln!`/`println!` in `main.rs`, which triggers `clippy::print_stderr`).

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
- Consumes: `crate::core::atomic_io::rename_with_retry`, `crate::core::error::{AppError, ErrorCode}`
- Produces:
  - `core::audit::AuditLog` (`record` + `recent` synchronized under single `Mutex<AuditLogInner>` with 500-entry `VecDeque` ring buffer spanning `audit.1.jsonl`, single-buffer `write_all`, safe zero-`unsafe` rotation via `rename_with_retry`, `OnceLock<String>` boot-nonce IDs)
  - `core::stoppable_thread::{StopSignal, StoppableThread}` (`Default`, `StoppableThread::replace(&self, name: &str, f: impl FnOnce(StopSignal) + Send + 'static) -> Result<(), AppError>`, `StoppableThread::stop(&self)`, `impl Drop for StoppableThread`, `StopSignal::is_stopped()`, `StopSignal::wait()`, deadline-looped `StopSignal::wait_timeout(Duration) -> bool`)
  - `core::module::ModuleContext::record_audit(&self, entry: AuditEntry)`
  - `core::module::ModuleLifecycle` (`Default`, `new()`, `start(&self, ctx: &ModuleContext)`, `stop(&self)`, `is_active(&self) -> bool`, `ensure_active(&self, display_name: &str) -> Result<ModuleContext, AppError>`, `context(&self) -> Option<ModuleContext>`)
  - `core::module::ModuleRegistry` (serialized `transition_lock` + `set_enabled_locked`, `shutting_down` guard, error preservation & re-enable recovery on failed `stop()`, single-lock `statuses()`)

- [ ] **Step 1: Write failing unit tests in `core/audit.rs`, `core/stoppable_thread.rs`, and `core/module.rs`**

```rust
// In core/audit.rs tests:
// - recent_spans_rotated_backup_file_without_dropping_history
//   (sets max_bytes=500 so 2 entries fit before rotation, records 3 entries triggering 1 rotation, asserts recent(10) returns all 3 newest-first, and fresh AuditLog instance hydrating from disk also returns all 3; also update existing `rotates_when_exceeding_max_bytes` assertion from len 1 -> len 2)
// - oversized_entry_larger_than_max_bytes_records_without_looping (Review Focus #3)
//   (sets max_bytes=32, records 1 entry, asserts Ok and recent(5).len() == 1)
// - recent_reads_backup_when_primary_file_is_missing_or_empty (Review Focus #3)
//   (writes valid entries to audit.1.jsonl with empty/missing audit.jsonl; asserts recent(10) returns them)
// - concurrent_record_and_recent_across_rotations_never_fail_with_io_error
//   (4 writer threads + 4 reader threads across 50 rotated entries; asserts 0 Err results)

// In core/stoppable_thread.rs tests:
// - drop_and_replace_join_previous_thread_before_returning
//   (spawns worker waiting on StopSignal::wait() and wait_timeout(), calls replace() then drops; asserts old worker exit counter incremented before new worker starts and active worker count == 0 after drop)

// In core/module.rs tests:
// - failed_stop_keeps_module_active_surfaces_error_health_and_allows_reenable
//   (TestModule with fail_stop=true; asserts set_enabled(false) returns Err, status_for reports ModuleHealth::Error, set_enabled(true) clears error & restores enabled=true, and stop_all_reverse retries stop())
// - concurrent_start_and_stop_all_reverse_never_leave_active_module_after_shutdown
//   (blocks inside start() via barrier/condvar while stop_all_reverse runs, and attempts set_enabled(true) after shutdown; asserts serialized transition and post-shutdown start rejected)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml core::audit::tests; cargo test --manifest-path src-tauri/Cargo.toml core::module::tests`
Expected: FAIL on rotated history, failed-stop health/retry, and missing `stoppable_thread`.

- [ ] **Step 3: Implement `StoppableThread`, harden `AuditLog`, `ModuleRegistry`, `ModuleLifecycle`, and `CoreEvent`**

1. Create `src-tauri/src/core/stoppable_thread.rs` (exported in `core/mod.rs`):
   - `StopSignal` wraps `Arc<(Mutex<bool>, Condvar)>` with `is_stopped(&self) -> bool`, `signal(&self)`, `wait(&self)` (blocks via `Condvar::wait_while` until stopped — needed for indefinite Keep Awake), and `wait_timeout(&self, dur: Duration) -> bool` (loops with `Condvar::wait_timeout_while` until stopped or `Instant::now() >= deadline`, recovering poisoned locks via `into_inner()` without `.unwrap()`).
   - `StoppableThread` (`#[derive(Default)]`) holds `Mutex<Option<(StopSignal, JoinHandle<()>)>>`. `replace()` acquires the mutex, stops+joins any existing worker first (guarding `handle.thread().id() != std::thread::current().id()` to prevent self-join deadlock), spawns the new named thread while holding the mutex, and stores it. `stop()` and `Drop` signal and join. Keep all Wave-2 methods `pub`.
2. Refactor `src-tauri/src/core/audit.rs`:
   - `AuditLogInner { ring: Option<VecDeque<AuditEntry>> }` inside `Mutex<AuditLogInner>` (cap `AUDIT_RING_CAPACITY = 500`).
   - Short-circuit `limit == 0` before hydration; cap returned entries at `500`. Do **not** short-circuit on `!self.path.exists()` (since `audit.1.jsonl` may hold history).
   - Lazy hydration reads tail chunks backwards from `audit.jsonl`, splitting raw `Vec<u8>` bytes on ASCII `b'\n'` **before** UTF-8 decoding (preventing multi-byte UTF-8 boundary corruption), stripping `\r`/whitespace, skipping invalid UTF-8/JSON lines with `tracing::warn!`, and continuing backwards into `audit.1.jsonl` if fewer than 500 valid entries were found.
   - `record()` formats `let payload = format!("{line}\n");`, writes via single `file.write_all(payload.as_bytes())` + `file.sync_data()`, rotates only when `current_len > 0 && current_len + u64::try_from(payload.len()).unwrap_or(u64::MAX) > max_bytes`, rotates via safe `core::atomic_io::rename_with_retry(&self.path, &rotated, ErrorCode::AuditIo)` (removing the pre-delete `fs::remove_file(&rotated)` call — zero `unsafe` needed since Rust std Windows `fs::rename` replaces existing targets atomically), and updates `ring` if hydrated. Track `active_file_entries: usize` inside `AuditLogInner` so rotating (`audit.jsonl -> audit.1.jsonl`, overwriting any prior `audit.1.jsonl`) truncates `ring` to `active_file_entries.min(AUDIT_RING_CAPACITY)` and resets `active_file_entries = 0` — keeping in-memory `recent()` strictly identical to disk across any number of rotations!
   - Prefix `AuditEntry.id` with `OnceLock<String>` process-unique boot nonce (`pid-boot_ms-seq`). Remove unused `AuditLog::path()`.
   - Update existing `rotates_when_exceeding_max_bytes` test to assert `recent.len() == 2` (`["second", "first"]`) plus 1 entry in each file on disk.
3. Update `src-tauri/src/core/module.rs`:
   - Add `ModuleContext::record_audit(&self, entry: AuditEntry)` that logs `tracing::warn!(error = %err, ...)` if `audit_log.record` fails and publishes `CoreEvent::AuditEntryRecorded` on success.
   - Add `ModuleLifecycle` struct (`#[derive(Default)]`) encapsulating `RwLock<Option<ModuleContext>>` as single source of truth for module active state.
   - Add `transition_lock: Mutex<()>` and `shutting_down: AtomicBool` to `ModuleRegistry`. Extract private `set_enabled_locked(&self, _guard: &MutexGuard<'_, ()>, id, enabled, ctx)` called by both `set_enabled` and `sync_with_config` (eliminating non-reentrant mutex self-deadlock). Set `shutting_down = true` under `transition_lock` in `stop_all_reverse()` and reject `enabled == true` once shutting down.
   - On failed `module.stop()`: store `enabled = false, active = true, last_error = Some(...)`; add an `else if enabled` branch in `set_enabled_locked` so re-enabling an already-active module clears `last_error` and sets `enabled = true`; in `status_for()`: check `state.last_error` BEFORE `!state.enabled` so `ModuleHealth::Error` is never hidden.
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
- Modify: `src-tauri/src/runtime/state.rs`, `src-tauri/src/runtime/windows.rs`, `src-tauri/src/runtime/hotkeys.rs`, `src-tauri/src/runtime/tray.rs`, `src-tauri/src/ipc/commands.rs`, `src-tauri/src/lib.rs`, `src-tauri/tauri.conf.json`, `src-tauri/capabilities/palette-window.json`

**Interfaces:**
- Consumes: `core::atomic_io`, `core::module::{ModuleContext::record_audit, ModuleRegistry}`, `core::event_bus::CoreEvent`
- Produces:
  - `#[derive(Clone)] pub struct AppRuntime(Arc<AppRuntimeInner>)` (acyclic lock order `hotkey_update_lock -> config_write_lock -> transition_lock -> {states, config, hotkey_status} -> AuditLog/EventBus`, transactional `set_module_enabled`/`persist_hygiene_config`/`persist_palette_shortcut`, `mutate_config_if_changed`, `shutdown()` `AtomicBool` once-guard)
  - `runtime::windows::hide_window(app: &AppHandle, label: WindowLabel) -> Result<(), AppError>`
  - `runtime::windows::toggle_window(app: &AppHandle, label: WindowLabel) -> Result<bool, AppError>` (deadlock-free lazy `mini` serialized under `MINI_WINDOW_LOCK`, restores minimized `main`, debounces Palette blur-hide within 200ms using `0 = none` monotonic clock)
  - `ipc::commands::toggle_window` converted to `pub async fn` off-main-thread (prevents Windows WebView2 builder deadlock)
  - `runtime::windows::navigate_main_view` using `Event::emit_to(app, WindowLabel::Main.as_str())` and erroring if `main` is missing *(keeps existing `&str` signature until Task 4 switches the IPC contract to `MainSection` atomically)*
  - `runtime::hotkeys::parse_and_validate_shortcut` (explicit formatter from `(parsed.mods, parsed.key)` e.g. `"Ctrl+Alt+P"`, idempotent round-trip)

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
//   (asserts "  ctrl+alt+p  " -> Some("Ctrl+Alt+P"), "alt+space" -> Some("Alt+Space"), "shift+ctrl+digit1" -> canonical order, and re-parsing yields identical string)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml runtime::`
Expected: FAIL on concurrent `mutate_config`, `persist_hygiene_config` failure rollback, and canonical hotkey casing.

- [ ] **Step 3: Implement transactional `AppRuntime`, deadlock-free lazy `mini`, non-destructive `Alt+F4`, `hide_window`, and canonical hotkeys**

1. `src-tauri/src/runtime/state.rs`:
   - Wrap fields inside `struct AppRuntimeInner` held by `#[derive(Clone)] pub struct AppRuntime(Arc<AppRuntimeInner>)`.
   - Enforce acyclic lock hierarchy: `hotkey_update_lock` → `config_write_lock` → `ModuleRegistry.transition_lock` → `{states, config, hotkey_status}` → `AuditLog` / `EventBus`.
   - Hold `config_write_lock: Mutex<()>` across read → apply → `config_store.save(&updated)` → `config.write()` inside `mutate_config` and `mutate_config_if_changed` (move `persist_keep_display_preference`'s no-op check inside `mutate_config_if_changed`). Do **not** acquire `config_write_lock` in `bootstrap()` (keep fast read locks so UI thread never stalls behind `sync_all()`).
   - Hold `config_write_lock` in `set_module_enabled` across `registry.set_enabled` → `mutate_config_locked` → rollback `registry.set_enabled` (drop before `publish` & `record_audit`); make `persist_hygiene_config` persist to disk first, then update `self.hygiene.update_config(sanitized)`.
   - Add `shutdown_done: AtomicBool` once-guard in `AppRuntime::shutdown()`, and expose `hotkey_update_lock()` for Task 4's serialized `update_palette_shortcut`.
   - Delegate all `record_audit` calls to `self.context.record_audit(entry)`.
2. `src-tauri/src/runtime/hotkeys.rs` & `src-tauri/src/ipc/commands.rs`:
   - Implement explicit canonical formatter from `(parsed.mods, parsed.key)` (`Ctrl`/`Alt`/`Shift`/`Super` + stripped `"Key"`/`"Digit"` prefix from `Code::to_string()`; do **not** use `HotKey::into_string()` which emits `"control+alt+KeyP"`).
   - In `update_registered_hotkey`: short-circuit cleanly without unregistering when `prev_sc == next_sc && manager.is_registered(prev_sc)`; if unregistering `prev_sc` fails return `Err` instead of registering a second active shortcut; if registering `next_sc` fails and rollback `register(prev_sc)` also fails, return structured rollback failure state so `commands::update_palette_shortcut` updates `hotkey_status` to `Disabled`/`Conflict` instead of stale `Registered`.
   - Update `ipc::commands::toggle_window` to `pub async fn` running `runtime_toggle_window` via `tauri::async_runtime::spawn_blocking` (required on Windows so lazy `WebviewWindowBuilder` never deadlocks the UI thread!) and update `commands::update_palette_shortcut` for the new return shape so Task 3 compiles cleanly on its own.
3. `src-tauri/tauri.conf.json`, `src-tauri/capabilities/palette-window.json`, `src-tauri/src/runtime/tray.rs`, & `src-tauri/src/runtime/windows.rs`:
   - Remove static `mini` entry from `tauri.conf.json` and set `main.visible = false` (zero flash on `start_minimized`).
   - Add `"core:window:allow-is-visible"` to `src-tauri/capabilities/palette-window.json` (enabling Wave 3's `PaletteShell` first-open guard).
   - In `runtime/tray.rs` `TRAY_MINI_ID`, dispatch `toggle_window(Mini)` via `tauri::async_runtime::spawn_blocking` with a cloned `AppHandle` (prevents Windows WebView2 deadlock inside tray menu callback).
   - Add `ensure_mini_window(app: &AppHandle) -> Result<WebviewWindow, AppError>` serialized behind `static MINI_WINDOW_LOCK: Mutex<()>` (never locked on main thread or inside `CloseRequested`) using `WebviewWindowBuilder::new(app, "mini", WebviewUrl::App("index.html?window=mini".into()))` with `.title("Caliber Mini")`, `.inner_size(560.0, 64.0)`, `.min_inner_size(420.0, 56.0)`, `.max_inner_size(820.0, 140.0)`, `.resizable(true)`, `.position(24.0, 24.0)`, `.decorations(false)`, `.transparent(true)`, `.shadow(false)`, `.always_on_top(true)`, `.skip_taskbar(true)`, `.visible(false)`, attaching `WindowEvent::CloseRequested => { api.prevent_close(); let _ = win.hide(); }`.
   - Attach `WindowEvent::CloseRequested => { api.prevent_close(); let _ = win.hide(); }` to `palette` as well as `main` and `mini`.
   - Track `LAST_PALETTE_BLUR_MS: AtomicU64` (`0` = none; monotonic `OnceLock<Instant>` elapsed ms `+ 1` so the first 200ms after boot never suppress `Alt+Space`), recording it in `Focused(false)` ONLY when `palette_clone.is_visible().unwrap_or(false)` was `true`, and clearing to `0` on show/`hide_window`. In `toggle_window(Palette)`, if `!is_visible` and `< 200ms` elapsed since a non-zero `LAST_PALETTE_BLUR_MS`, return `Ok(false)` (cures Tray/Titlebar toggle bounce).
   - Fix `toggle_window(Main)`: check `window.is_minimized().unwrap_or(false)` before `is_visible`; if minimized, unminimize + show + focus and return `Ok(true)` (Review Focus #2).
   - Add `pub fn hide_window(app: &AppHandle, label: WindowLabel) -> Result<(), AppError>` (returns `Ok(())` cleanly if `mini` hasn't been created yet, resets `LAST_PALETTE_BLUR_MS` to `0` for `Palette`).
   - Emit `MainNavigateEvent` via `.emit_to(app, WindowLabel::Main.as_str())` and `PaletteOpenedEvent` via `.emit_to(app, WindowLabel::Palette.as_str())` (note `tauri_specta::Event::emit_to(handle, target)` argument order!); return `Err(AppError::unavailable(...))` if `main` is missing.
4. `src-tauri/src/lib.rs`:
   - Subscribe `let mut rx = event_bus.subscribe()` and spawn the event bridge **BEFORE** calling `register_initial_hotkey` + `runtime.set_hotkey_status` so boot-time `HotkeyStatusChanged` is never dropped.
   - Show `main` via `show_and_focus_main(&handle)` in `.setup()` only when `!start_minimized`.
   - On `RecvError::Lagged`, resync `ConfigUpdatedEvent`, per-module `ModuleHealthEvent`, and `PowerStateEvent` (if cached) from cloned snapshots without holding locks across `.emit()`.

- [ ] **Step 4: Run Rust tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml runtime::; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/runtime/ src-tauri/src/ipc/commands.rs src-tauri/src/lib.rs src-tauri/tauri.conf.json src-tauri/capabilities/palette-window.json
git commit -m "fix(runtime,windows): add serialized config mutations, deadlock-free lazy mini window, Alt+F4 hide, and hide_window"
```

---

### Task 4: Unified `tauri-specta` Contract (`disable_serde_phases`, `MainSection`, `run_blocking`) & Cargo Cleanup

**Files:**
- Modify: `src-tauri/src/core/event_bus.rs`, `src-tauri/src/runtime/{hotkeys,state,windows}.rs`, `src-tauri/src/modules/power/mod.rs`, `src-tauri/src/ipc/{mod,commands,events}.rs`, `src-tauri/src/lib.rs`, `src-tauri/Cargo.toml`, `src/shared/ipc/bindings.ts` (regenerated), `src/shared/ipc/index.ts`, `src/app/AppShell.tsx`, `src/app/AppShell.test.tsx`, `src/app/palette/commandParser.ts`, `src/app/windows/PaletteShell.tsx`

**Interfaces:**
- Consumes: `runtime::windows::hide_window`, `runtime::state::AppRuntime` (`Clone`)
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
   - Convert all blocking disk/OS commands (`set_module_enabled`, `update_shell_settings`, `list_audit_entries`, `update_hygiene_config`, `update_palette_shortcut`, `toggle_window`, plus all existing async commands) to use `run_blocking` via cloned `let runtime = state.inner().clone();`:
     - In `start_keep_awake`: start Keep Awake FIRST (validates module enabled, duration bounds, and Win32 execution state), then call `persist_keep_display_preference` inside the same `run_blocking` closure (stopping Keep Awake if disk persistence fails so disabled/invalid calls never mutate `config.json`).
     - In `update_smart_idle`: verify `PowerModule` is active first (via `PowerModule::update_smart_idle_with_persist`), persist `sanitized` config to disk before updating `SmartIdleEngine`/watcher (rolling back persisted config if watcher spawn fails), and write exactly one `AuditEntry` (zero duplicate audit entries, zero config mutation when disabled).
     - In `update_palette_shortcut` (`pub async fn`): acquire `runtime.hotkey_update_lock()` inside `run_blocking` across reading `previous` → OS `update_registered_hotkey` → `persist_palette_shortcut` → OS rollback if disk save fails.
   - Add `#[tauri::command] #[specta::specta] pub fn hide_window(label: WindowLabel, app: tauri::AppHandle) -> Result<(), AppError>`.
   - Update `navigate_main_view` signature to take `section: MainSection`.
2. `src-tauri/src/runtime/{hotkeys,windows,state}.rs`, `src-tauri/src/core/event_bus.rs`, `src-tauri/src/lib.rs`, `src-tauri/src/ipc/events.rs` & `src-tauri/src/ipc/mod.rs`:
   - Add `MainSection` enum in `runtime/windows.rs` and switch `navigate_main_view` + `MainNavigateEvent.section` to `MainSection`.
   - Switch `PaletteOpenedEvent` to `{ pub seq: u32 }` driven by an `AtomicU32` counter in `runtime/windows.rs`.
   - Move `HotkeyStatus` enum into `core/event_bus.rs` (re-exported by `runtime/hotkeys.rs`) so `core/` never imports `crate::runtime::*` (`docs/ARCHITECTURE.md` layering preserved!). Add `CoreEvent::HotkeyStatusChanged { status: HotkeyStatus }`, publish it from `AppRuntime::set_hotkey_status`, emit `HotkeyStatusUpdatedEvent` from `lib.rs`'s event bridge (and resync it on `RecvError::Lagged`), and register `HotkeyStatusUpdatedEvent` + `commands::hide_window` in `ipc/mod.rs`.
   - Enable `.disable_serde_phases()` on `Builder::<tauri::Wry>::new()` in `build_specta_builder()`.
   - In `export_bindings_if_changed(builder: &Builder<tauri::Wry>, path: &Path)` (reusing the existing `specta_builder` in `lib.rs` debug boot), export to a unique RAII-guarded temp path in `std::env::temp_dir()` (`caliber-bindings-<pid>-<seq>.ts` — keeping `tempfile` in `[dev-dependencies]` and avoiding Vite HMR churn inside `src/`), read + LF-normalize, and only write `path` when contents differ from disk.
3. `src-tauri/Cargo.toml`: set `crate-type = ["rlib"]` and prune unused `tokio` `"time"` feature (`features = ["sync", "rt-multi-thread"]`).
4. Regenerate bindings (`$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS`).
5. Update `src/shared/ipc/index.ts` (remove all `*_Serialize as ...` aliases, export `MainSection`, `HotkeyStatusUpdatedEvent`), switch `PaletteAction.navigate.section` in `src/app/palette/commandParser.ts` and `NavSection` in `src/app/AppShell.tsx` to `MainSection`, update `src/app/windows/PaletteShell.tsx` for `PaletteOpenedEvent`, and add `hotkeyStatusUpdatedEvent` to `mockEvents` in `src/app/AppShell.test.tsx` if subscribed.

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
git add src-tauri/Cargo.toml src-tauri/src/core/event_bus.rs src-tauri/src/runtime/ src-tauri/src/modules/power/mod.rs src-tauri/src/ipc/ src-tauri/src/lib.rs src/shared/ipc/ src/app/
git commit -m "refactor(ipc): unify specta types via disable_serde_phases, add MainSection/hide_window, and offload blocking commands"
```

---

## Wave 2 — Win32 Engines (`processes`, `hygiene`, `power`)

### Task 5: Native Win32 `processes` Collector, Pinned Single-Handle Mutations & Fast Single-Port Lookup

**Files:**
- Modify: `src-tauri/Cargo.toml`, `src-tauri/src/core/platform/mod.rs`, `src-tauri/src/core/platform/processes.rs`, `src-tauri/src/modules/processes/{mod,guard,types}.rs`, `src-tauri/src/ipc/commands.rs`, `src/shared/ipc/bindings.ts` (regenerated), `src/shared/ipc/index.ts`, `src/modules/processes/{useProcessesState.ts,ProcessesView.tsx,ProcessExplorerTab.tsx,PortsTab.tsx,TerminateDialog.tsx,processTree.test.ts,ProcessesView.test.tsx}` (pass & expect `creationTime`)

**Interfaces:**
- Consumes: `core::module::{ModuleContext::record_audit, ModuleLifecycle}`, `core::platform::{strip_verbatim_prefix, to_wide_null}`
- Produces:
  - `ProcessInfo.creation_time: Option<String>` and `PortBinding.creation_time: Option<String>`
  - `terminate_process(pid: u32, expected_name: String, expected_creation_time: Option<String>) -> Result<TerminateResult, AppError>`
  - `set_process_priority(pid: u32, expected_name: String, expected_creation_time: Option<String>, priority: ProcessPriority) -> Result<(), AppError>`
  - `ProcessesPlatform` methods: `list_processes`, `inspect_process(pid)` (with ToolHelp PPL fallback), `list_port_bindings`, `terminate_process_verified(pid, validator) -> Result<String, AppError>`, `set_process_priority_verified(pid, priority, validator) -> Result<(String, Option<ProcessPriority>), AppError>`, `reveal_path_in_explorer`, `reset_cache`
  - `guard::validate_mutation_target(pid, actual_name, exe_path, actual_creation_time, expected_name, expected_creation_time, self_pid, is_self_descendant) -> Result<(), AppError>`

- [ ] **Step 1: Write failing unit tests in `modules/processes/guard.rs`, `modules/processes/mod.rs`, and `core/platform/processes.rs`**

```rust
// In modules/processes/guard.rs tests:
// - protects_self_descendants_and_expanded_critical_system_names
//   (asserts is_self_descendant=true -> Err(ProtectedProcess); asserts "msmpeng.exe", "sihost.exe", "Secure System" -> protected=true)
// - exe_path_fallback_catches_systemroot_critical_binary_when_name_is_pid_fallback
//   (asserts name="PID 612", exe_path=Some("<SystemRoot>\\System32\\lsass.exe") -> protected=true; asserts name="cmd.exe", exe_path=Some("<SystemRoot>\\System32\\cmd.exe") -> protected=false)
// - rejects_same_name_pid_reuse_and_missing_actual_creation_time_when_expected_supplied
//   (asserts actual=Some("200"), expected=Some("100") -> Err(ProcessNotFound); actual=None, expected=Some("100") -> Err(ProcessNotFound))

// In modules/processes/mod.rs tests:
// - find_port_bindings_uses_single_pid_inspect_without_calling_list_processes
//   (MockProcessesPlatform counts list_processes calls; asserts find_port_bindings(3000) returns binding with list_processes_calls == 0)
// - terminate_and_priority_do_not_call_list_processes_and_verify_pinned_identity
//   (asserts terminate_process and set_process_priority succeed with list_processes_calls == 0 and record previous priority undo hint)
// - elevated_access_denied_process_degrades_gracefully_in_snapshot_and_ports (Review Focus #1)
//   (mock process with access_limited=true, exe_path=None, creation_time=None, priority=None; asserts snapshot and find_port_bindings succeed, preserve process name & protected flag, and mark access_limited=true)

// In core/platform/processes.rs tests:
// - cpu_delta_computes_exact_interval_percentage_and_preserves_baseline_on_zero_sys_delta
//   (pure math test: first tick -> 0; second tick 100ms proc / 1000ms sys -> 100 tenths = 10.0%; zero delta_sys -> keeps previous 100 tenths without wiping baseline)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml processes`
Expected: FAIL on missing `creation_time`, `list_processes_calls > 0`, and missing `self_descendant` / `exe_path` tests.

- [ ] **Step 3: Implement native Win32 process collector, pinned single-handle mutations, generic IP table parser, and updated IPC**

1. Add `"Win32_System_Diagnostics_ToolHelp"`, `"Win32_System_ProcessStatus"`, `"Win32_System_Kernel"` (required by `PROCESS_BASIC_INFORMATION`), and `"Wdk_System_Threading"` to `windows` features in `src-tauri/Cargo.toml`.
2. Move shared `strip_verbatim_prefix` and `to_wide_null` into `src-tauri/src/core/platform/mod.rs` (unifying `core/platform/{processes,hygiene}.rs`).
3. Replace `sysinfo` inside `src-tauri/src/core/platform/processes.rs` with native Win32 collection (all `unsafe` blocks documented with `// SAFETY:`, and keep `#[cfg(not(windows))]` stub updated):
   - Enumerate via `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)` + `Process32FirstW`/`Process32NextW`. Convert `th32ParentProcessID == 0 || == pid` to `None`, and normalize PID 0 `"[System Process]"` to `"System Idle Process"`.
   - Read system times once via `GetSystemTimes`; compute interval CPU% via `(delta_proc_100ns / delta_sys_100ns) * 100.0` (clamped `0.0..=100.0` → `cpu_tenths: u16`; tick 1 records baseline and returns `0`; when `delta_sys_100ns == 0` within a 15.625ms tick, preserve baselines and emit cached `last_cpu_tenths` or `0`).
   - Per PID (skipping handle open on PID 0/4): open ONE `HANDLE` (`PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION | PROCESS_TERMINATE`, fallback `PROCESS_QUERY_LIMITED_INFORMATION`), mark `access_limited = !can_modify || exe_path.is_none()`, read `GetProcessTimes` (`creation_time`, `kernel+user`), `K32GetProcessMemoryInfo` (check `BOOL::as_bool()`), `GetPriorityClass`, and on `(pid, creation_time)` cache miss read `QueryFullProcessImageNameW` (double `Vec<u16>` up to `32_768` on `ERROR_INSUFFICIENT_BUFFER`, resetting `size = buf.len() as u32` each retry) + `NtQueryInformationProcess(ProcessCommandLineInformation)` using an 8-byte-aligned `Vec<u64>` buffer (probe size accepting `STATUS_INFO_LENGTH_MISMATCH | STATUS_BUFFER_OVERFLOW | STATUS_BUFFER_TOO_SMALL`, cap `<= 64 KiB`, validate `ret_len >= size_of::<UNICODE_STRING>()`, `!Buffer.is_null()`, `Length > 0`, `Length % 2 == 0`, and `Buffer..Buffer+Length` within slice). Close handle before continuing (**0 handles retained between ticks**); prune exited keys each tick and clear on `reset_cache()`.
   - Implement `inspect_process(pid)` (handle PID 0/4 directly; on `ERROR_ACCESS_DENIED` for elevated/PPL PIDs, run a single `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)` lookup to recover `szExeFile` & `parent_pid` with `access_limited = true`, `creation_time = None`, `exe_path = None`, `priority = None`).
   - Implement pinned single-handle `terminate_process_verified(pid, validator) -> Result<String, AppError>` and `set_process_priority_verified(pid, priority, validator) -> Result<(String, Option<ProcessPriority>), AppError>`:
     - Run static guards first in `ProcessesModule` (`expected_name.trim().is_empty()` → `InvalidInput`; `pid == 0 || pid == 4 || pid == self_pid` → `ProtectedProcess`).
     - Open ONE handle (`PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE` or `PROCESS_SET_INFORMATION`). On `ERROR_ACCESS_DENIED`, fall back to read-only `inspect_process(pid)` + `validator` so protected processes always return `ProtectedProcess` and recycled mismatched PIDs return `ProcessNotFound`, returning `PermissionDenied` only for unprotected identity-matched elevated targets.
     - Read `QueryFullProcessImageNameW` + `GetProcessTimes` + previous `GetPriorityClass` + bounded loop-guarded parent-chain self-descendant check (max depth 6 via `NtQueryInformationProcess(ProcessBasicInformation)`, comparing against `GetProcessTimes(GetCurrentProcess(), ...)` and enforcing `ancestor.creation_time <= child.creation_time`; fail closed if `child_creation_time` is `None` and `parent_pid == self_pid`), invoke `validator(PinnedProcessIdentity) -> Result<(), AppError>`, then call `TerminateProcess` / `SetPriorityClass` on that exact pinned handle.
   - Run `SHOpenFolderAndSelectItems` inside `reveal_path_in_explorer` on a fresh STA `std::thread::spawn` (avoiding MTA `RPC_E_CHANGED_MODE`).
   - Collapse all 4 IP table functions into one generic `collect_mib_table<Row, F>` using `bOrder = false`, reusable cached `Vec<u32>` scratch buffer (cleared/shrunk in `reset_cache()`), explicit `written_bytes = (actual_size as usize).min(scratch.len() * 4)` truncation retry/error when `required > written_bytes`, and link-local IPv6 scope formatting (`%<u32::from_be(row.dwLocalScopeId)>` when `dwLocalScopeId != 0 && addr.is_unicast_link_local()`).
4. Update `modules/processes/guard.rs` and `modules/processes/mod.rs`:
   - Compute `self_descendants` via BFS in `build_snapshot` enforcing `parent.creation_time <= child.creation_time` when both `Some` (covering WebView2 Browser → Renderer/GPU tree).
   - Strip `\\?\`, normalize slashes, and resolve `%SystemRoot%` dynamically (fallback `%WINDIR%`, then `\windows\system32\` / `\windows\syswow64\`) for the `exe_path` fallback check; add `"secure system"`, `"msmpeng.exe"`, `"sihost.exe"`.
   - In `validate_mutation_target`: fail closed with `ProcessNotFound` if `expected_creation_time` is `Some` and `actual_creation_time` is `None`.
   - Migrate `ProcessesModule` to `ModuleLifecycle` + add `snapshot_gate: RwLock<()>` (read-locked around `list_processes` in `snapshot()`, write-locked in `stop()` around `lifecycle.stop()` + `reset_cache()`); remove `O(N log N)` `.to_ascii_lowercase()` allocations in `sort_by`. Update existing test `terminate_refuses_protected_pid_and_pid_reuse_and_audits_success` (`modules/processes/mod.rs:588`) to reflect consistent auditing of `ProcessNotFound` failures alongside `ProtectedProcess` and `Success`.
5. Update `ipc/commands.rs`, regenerate `bindings.ts`, and wire `creationTime` through `useProcessesState.ts`, `ProcessesView.tsx`, `ProcessExplorerTab.tsx`, `PortsTab.tsx`, `TerminateDialog.tsx`, `processTree.test.ts`, and `ProcessesView.test.tsx`.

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
  - `path_guard::validate_destination_under_root(root: &Path, dest: &Path) -> Result<PathBuf, AppError>` (for non-existent restore targets in Task 7)
  - `HygienePlatform::delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus>` (chunked `trash::delete_all` on dedicated fresh STA thread + vanished-file filter retry + per-survivor HRESULT classification)
  - Hardened `delete_permanently(&self, path: &Path) -> DeleteStatus` (iterative post-order non-reparse removal, clears `FILE_ATTRIBUTE_READONLY` on verified non-reparse files & directories, preserves `Locked` on `ERROR_DIR_NOT_EMPTY` caused by locked children)

- [ ] **Step 1: Write failing unit tests in `modules/hygiene/path_guard.rs`, `modules/hygiene/cache.rs`, and `core/platform/hygiene.rs`**

```rust
// In modules/hygiene/path_guard.rs tests:
// - rejects_self_referencing_and_bounce_back_ancestor_junctions (Windows mklink /J)
//   (creates root\loop -> root and root\out -> outside + outside\back -> root\sub; asserts validate_candidate_under_root rejects both!)
// - forbids_subtree_os_roots_and_exact_profile_roots_while_allowing_temp_and_appdata_caches
//   (asserts is_forbidden_root rejects C:\Users, C:\ProgramData, %ProgramFiles%\Common Files, %UserProfile%\Documents, %UserProfile%\AppData, \\?\UNC\server\share, drive-relative "C:"; asserts %TEMP% and %LOCALAPPDATA%\D3DSCache are NOT forbidden!)
// - normalize_comparable_handles_unc_and_mixed_case_drive_letters (Review Focus #4)

// In modules/hygiene/cache.rs tests:
// - discover_stale_artifacts_never_recurses_into_unmarked_node_modules_or_target
//   (creates node_modules/nested_pkg/package.json + node_modules/nested_pkg/node_modules without root package.json; asserts 0 artifacts found)
// - clean_caches_uses_batch_recycle_bin_and_tolerates_locked_siblings (Review Focus #4)
//   (mock platform verifying delete_batch_to_recycle_bin called once per target batch, locked sibling recorded without aborting unlocked deletions)

// In core/platform/hygiene.rs tests:
// - delete_permanently_clears_readonly_file_and_dir_and_refuses_junction_without_deleting_outside_target (Review Focus #4)
//   (creates TempDir with read-only file + read-only subdir + NTFS junction pointing to outside_dir\keep.txt; asserts read-only file/dir deleted, junction refused, outside_dir\keep.txt untouched)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene`
Expected: FAIL on ancestor junction bypass, forbidden roots, read-only permanent delete, and batch recycle bin.

- [ ] **Step 3: Implement `path_guard`, bounded-parallel `DirEntry` scan, STA batch Recycle Bin, and safe permanent delete**

1. `src-tauri/src/modules/hygiene/path_guard.rs`:
   - Call `is_reparse_or_symlink` (`fs::symlink_metadata`) BEFORE `exists()` so broken symlinks are rejected as reparse points.
   - In ancestor loop: invoke `is_reparse_or_symlink(ancestor)?` **BEFORE** comparing `canon_anc == canon_root`, and **fail closed** (`Err(PathNotAllowed)`) if `fs::canonicalize(ancestor)` fails, if `!canon_anc.starts_with(&canon_root)`, or if the loop ends without ever matching `canon_anc == canon_root`.
   - Fix `normalize_comparable` for `\\?\UNC\host\share` → `\\host\share`; perform Windows case-insensitive component prefix checks consistently; reject drive-relative paths (`Component::Prefix(Prefix::Disk(_))` without `RootDir`).
   - Remove dead `ends_with(":\\")` line; split `is_forbidden_root` into **subtree-forbidden** (`%WINDIR%`, `%SYSTEMROOT%`, `%PROGRAMFILES%`, `%PROGRAMFILES(X86)%` — failing closed when `WINDIR`/`SYSTEMROOT` are unset) vs **exact-root-only** (drive roots, UNC share roots, `%SystemDrive%\Users` constructed with explicit `format!("{drive}\\Users")` since `$env:SystemDrive` is `"C:"` without `\`, `%ProgramData%`, `%USERPROFILE%`, `%USERPROFILE%\Documents`, `%USERPROFILE%\Desktop`, `%USERPROFILE%\AppData`, `%APPDATA%`, `%LOCALAPPDATA%`) so `%TEMP%`, `%LOCALAPPDATA%\D3DSCache`, and Startup folders remain allowed. When `fs::canonicalize(&env_path)` returns `Err(NotFound)` (e.g., OneDrive-redirected `Documents`/`Desktop`), fall back to `normalize_comparable(&env_path)` instead of silently skipping the guard.
   - Export `validate_candidate_under_canonical_root(canon_root: &Path, candidate: &Path)` and `validate_destination_under_root(root: &Path, dest: &Path)` (rejects `..`, validates `root`, confirms `dest.parent()` canonicalizes equal to `canon_root` with single normal filename != `desktop.ini`, and if `dest` exists confirms `!is_reparse_or_symlink`).
2. `src-tauri/src/modules/hygiene/cache.rs`:
   - Replace double `fs::symlink_metadata` calls in `walk_dir_safe` and `discover_stale_artifacts_in_dir` with single `entry.metadata()` (verified zero extra syscalls on Windows via `WIN32_FIND_DATAW`; check both `FILE_ATTRIBUTE_REPARSE_POINT` and `is_symlink()`).
   - Parallelize `scan_known_target` across targets and `discover_stale_artifacts_in_dir` across project scan roots using `std::thread::scope` with a bounded worker count (`available_parallelism().unwrap_or(4).clamp(2, 6)` pulling items via `AtomicUsize`).
   - Never recurse into `node_modules`, `target`, `.git`, `.hg`, `.svn`, `.venv`, `dist`, `build`, `.next`, `vendor`, `__pycache__`, `.gradle`, `.vs` regardless of sibling manifests.
   - Include `package-lock.json`, `yarn.lock`, and top-level `src` directory mtime in `project_activity_days`.
   - In `clean_caches`: measure candidate sizes first, then re-validate every candidate via `validate_candidate_under_canonical_root` immediately before dispatching `platform.delete_batch_to_recycle_bin(&batch)` (for non-permanent) or `platform.delete_permanently(&path)` (for permanent).
3. `src-tauri/src/core/platform/hygiene.rs` & `src-tauri/src/modules/hygiene/mod.rs`:
   - Implement `delete_batch_to_recycle_bin(&self, paths: &[PathBuf]) -> Vec<DeleteStatus>` and route single-path `delete_to_recycle_bin(&self, path)` through it so zero code paths ever call `trash` on an MTA thread (keep `#[cfg(not(windows))]` stub + update `MockHygienePlatform` and `modules/hygiene/mod.rs:453` `recycle_calls` assertions): short-circuit `paths.is_empty()` without spawning a thread; otherwise spawn one fresh STA `std::thread::spawn` (handling `join()` error without panicking), process chunks of 256–512 items via `trash::delete_all(&chunk)`, and if a chunk fails during path resolution (e.g. concurrently vanished temp file), re-filter existing paths via `fs::symlink_metadata(p).is_ok()` and retry `trash::delete_all` once before running individual `trash::delete(p)` on remaining survivors.
   - Update `classify_trash_err` to match `trash::Error::Os { code, .. }` HRESULTs (`0x8027000C`, `0x8027000D`, `0x80070020`, `0x80070021` → `Locked`; `0x80270007`, `0x80070005` → `Failed`).
   - Rewrite `delete_permanently` using an iterative post-order walk (`fs::symlink_metadata`): refuse reparse points; clear `readonly(false)` on verified non-reparse **files and directories** before removal; track child failure kinds (`had_locked`, `had_other_failure`) so `ERROR_DIR_NOT_EMPTY` (`145`) caused solely by locked children (`32`/`33`) reports `DeleteStatus::Locked` rather than `DeleteStatus::Failed` (reserved for ACL `5` and other I/O errors).

- [ ] **Step 4: Run Rust tests & clippy**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
Expected: PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src-tauri/src/modules/hygiene/path_guard.rs src-tauri/src/modules/hygiene/cache.rs src-tauri/src/modules/hygiene/mod.rs src-tauri/src/core/platform/hygiene.rs
git commit -m "fix(hygiene): close path_guard junction/TOCTOU gaps, parallelize DirEntry scan, and batch Recycle Bin on STA thread"
```

---

### Task 7: `hygiene` Startup Concurrency, Corrupt-Backup Preservation & `RegQueryInfoKeyW` Fix

**Files:**
- Modify: `src-tauri/src/modules/hygiene/startup.rs`, `src-tauri/src/modules/hygiene/mod.rs`, `src-tauri/src/core/platform/hygiene.rs`

**Interfaces:**
- Consumes: `core::atomic_io::atomic_write_json`, `core::module::ModuleLifecycle`, `modules::hygiene::path_guard::{validate_candidate_under_root, validate_destination_under_root}`
- Produces:
  - Mutex-serialized `HygieneModule::set_startup_entry_enabled` with corrupt backup rename preservation (`startup-backup.json.corrupt.<ms>-<seq>`), rollback on backup-save failure, and `path_guard`-validated folder restore
  - `Win32HygienePlatform`: `RegQueryInfoKeyW`-sized + `ERROR_MORE_DATA`-retried `enumerate_run_key`, first-NUL `decode_reg_string`, `CoTaskMemFree`-guarded `SHGetKnownFolderPath` Startup folders, strict `ERROR_FILE_NOT_FOUND` reporting on `delete_hkcu_run_value`

- [ ] **Step 1: Write failing unit tests in `modules/hygiene/startup.rs` and `core/platform/hygiene.rs`**

```rust
// In modules/hygiene/startup.rs tests:
// - corrupt_backup_json_is_renamed_and_returns_error_without_stranding_startup_file
//   (writes "{broken" to startup-backup.json, calls set_startup_entry_enabled on both registry & folder entries; asserts Err, backup renamed to *.corrupt.*, startup file NOT moved, and subsequent refresh recovers cleanly)
// - restore_folder_entry_rejects_backup_paths_outside_allowed_directories_and_restores_valid_destination
//   (crafts startup-backup.json pointing original_file_path outside startup dir -> asserts Err(PathNotAllowed) and file not moved; valid non-existent original_file_path inside startup dir succeeds)
// - decode_reg_string_stops_at_first_nul_and_ignores_trailing_garbage
//   (passes UTF-16LE bytes for "app.exe\0garbage\0"; asserts decoded == "app.exe")
// - distinct_whitespace_names_do_not_collide_in_entry_id
//   (asserts make_entry_id(HkcuRun, "MyApp") != make_entry_id(HkcuRun, " MyApp "))
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml hygiene::startup; cargo test --manifest-path src-tauri/Cargo.toml core::platform::hygiene`
Expected: FAIL on corrupt backup wipe, unvalidated restore path, NUL trailing bytes, and ID collision.

- [ ] **Step 3: Implement serialized startup store, validation, rollback, and Win32 registry/folder fixes**

1. `src-tauri/src/modules/hygiene/mod.rs`: migrate to `ModuleLifecycle` and add `startup_lock: Mutex<()>` held across `list_startup_entries` / `set_startup_entry_enabled` (release `startup_lock` before calling `ctx.record_audit(...)` using the cloned `ModuleContext`).
2. `src-tauri/src/modules/hygiene/startup.rs`:
   - Replace custom temp write in `save_backup_store` with `core::atomic_io::atomic_write_json`.
   - On corrupt `startup-backup.json`, **rename (move)** it to `startup-backup.json.corrupt.<%Y%m%dT%H%M%S%3fZ>-<seq>` and return `AppError::internal(ErrorCode::Internal, ...)` instead of `unwrap_or_default()` (so subsequent refreshes recover cleanly without duplicating `.corrupt.*` files).
   - In `disable_folder_entry`, call `load_backup_store(data_dir)?` BEFORE moving the startup file out of Startup, and delete any superseded old disabled-startup file only AFTER `save_backup_store` succeeds.
   - Validate `backup_file_path` (under `data_dir/disabled-startup`) via `path_guard::validate_candidate_under_root` and `original_file_path` (under user Startup folder — non-existent on disk while disabled!) via `path_guard::validate_destination_under_root` before moving; use `fs::symlink_metadata` in `read_folder_entries` and reject symlinks during cross-volume fallback move.
   - Roll back OS registry/file mutation if `save_backup_store` fails; add atomic counter nonce to backup filenames; carry `expand_env` from the first registry lookup so disabling HKCU entries does not enumerate registry keys twice.
   - Stop trimming value names in `make_entry_id` (case-fold only), and normalize legacy `startup-backup.json` entries on load/merge by recomputing `make_entry_id(disabled.source, &disabled.name)` for registry sources and deriving from `original_file_path`'s `.file_name()` (including extension such as `.lnk`, fallback `disabled.id`) for `UserStartupFolder` entries so reinstalled apps never produce duplicate rows and `.lnk` restore lookups keep matching.
3. `src-tauri/src/core/platform/hygiene.rs`:
   - Query `RegQueryInfoKeyW` once before `RegEnumValueW` (capped at `<= 16_384` UTF-16 code units for name `+ 1` and `<= 1 MiB` bytes for data `+ 2`) while **retaining a bounded `ERROR_MORE_DATA` retry loop** that grows `name_buf` (up to `16_384`) as well as `data_buf` (since `RegEnumValueW` updates `data_len` but does not update `name_len` on `ERROR_MORE_DATA`).
   - Extract `open_hkcu_run_write()` helper; stop `decode_reg_string` at the first `0u16`; skip empty `name.is_empty()` (`(Default)` value) while preserving whitespace-only names; return `Err` instead of `Ok(())` when `RegDeleteValueW` hits `ERROR_FILE_NOT_FOUND`; resolve user/common Startup folders via `SHGetKnownFolderPath(FOLDERID_Startup / FOLDERID_CommonStartup)` wrapped in an RAII `CoTaskMemFree` guard, with `%APPDATA%`/`%ProgramData%` fallback.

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
  - Deadlock-free `KeepAwakeController` (`op_lock` + `session_id`-tagged `RwLock`, RAII `ExecutionStateGuard`) and `SmartIdleController` backed by `StoppableThread`
  - `SmartIdleEngine`: strict `Triggered` lock until `user_idle_seconds < required_idle_seconds`, exact `tick_seconds` (no `.max(1)`), cancel cooldown watermark (cleared on `update_config`), shared `evaluate_thresholds`
  - `PowerPlatform::sample_idle_metrics_dry_run(&self)` (default delegates to `sample_idle_metrics`, isolated baseline in `Win32PowerPlatform`), `PowerPlatform::reset_baselines(&self)`, hardware-only per-LUID `sample_net_kbps` with VM fallback, `SendNotifyMessageW` `DisplayOff`, cross-platform strict `parse_guid`

- [ ] **Step 1: Write failing unit tests in `modules/power/smart_idle.rs`, `modules/power/keep_awake.rs`, `modules/power/mod.rs`, and `core/platform/power.rs`**

```rust
// In modules/power/smart_idle.rs tests:
// - triggered_phase_does_not_retrigger_after_background_cpu_or_net_spike_without_user_input
//   (triggers SmartIdle -> phase=Triggered; feeds high CPU spike with user_idle_seconds still > required -> asserts phase stays Triggered; drops CPU low again for 60s -> asserts zero second Trigger; feeds user_idle_seconds=0 -> asserts phase returns to Monitoring)
// - cancel_countdown_does_not_immediately_rearm_without_user_input
//   (cancels during CountingDown; feeds idle samples with same high user_idle_seconds; asserts does not re-enter CountingDown until user input or full reset interval; asserts update_config clears cancel watermark)
// - zero_tick_seconds_does_not_decrement_countdown

// In modules/power/keep_awake.rs tests:
// - concurrent_start_calls_never_orphan_execution_state_thread
//   (spawns 4 threads calling start() concurrently, then stop(); asserts every thread_id that called set(true) called set(false) and active_threads == 0)
// - timed_expiry_racing_with_stop_never_deadlocks

// In core/platform/power.rs tests:
// - parse_guid_rejects_plus_sign_and_unbalanced_braces
//   (asserts "+0000001-+002-+003-+004-+00000000005" and "{{381b4222-f694-41f0-9685-ff5bb260df2e" return Err(InvalidInput))
// - per_interface_luid_delta_ignores_disconnected_nic_drop
//   (pure helper test: NIC A drops from 10MB->removed while NIC B increases 1MB->2MB -> reports 1MB delta, not 0)
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `cargo test --manifest-path src-tauri/Cargo.toml power`
Expected: FAIL on `Triggered` re-fire, `parse_guid("+...")`, zero-tick decrement, and cancel watermark.

- [ ] **Step 3: Implement `StoppableThread` migration, `SmartIdleEngine` invariants, and `Win32PowerPlatform` accuracy fixes**

1. `modules/power/keep_awake.rs`: replace manual session thread with `StoppableThread` and a deadlock-free two-lock hierarchy: `op_lock: Mutex<()>` (serializes `start`/`stop`/`StoppableThread` replace+join; **never** acquired by the worker thread) + `state: Arc<RwLock<(u64, KeepAwakeState)>>` (monotonically tagged with `session_id`; never held across `join()` or `on_expired()`). Wrap `set_thread_execution_state(true, ...)` inside a stack RAII `ExecutionStateGuard` on the worker guaranteeing `set_thread_execution_state(false, false)` on unwind; write `(my_id, active)` before `init_tx.send(Ok(()))`, call `worker.stop()` if `init_rx.recv()` fails, and use `signal.wait()` for indefinite mode / `signal.wait_timeout(rem)` for timed mode.
2. `modules/power/smart_idle.rs`:
   - Replace manual watcher handle with `StoppableThread` and measure actual `Instant::now()` elapsed seconds (accumulating sub-second remainders); remove `.max(1)` on `tick_seconds` inside `evaluate()`.
   - Extract `evaluate_thresholds(cfg, sample)` shared by live tick and dry-run.
   - In `SmartIdleEngine::evaluate`: perform all idle-second comparisons in `u64` (`sample.user_idle_seconds` vs `u64::from(required_idle)`, saturating to `u32` only for IPC `last_idle_seconds`). Track `triggered_until_input: bool` (set on `Trigger`, cleared ONLY when `sample.user_idle_seconds < u64::from(required_idle)` or `update_config()`): while `triggered_until_input` is true, neither CPU/network spikes NOR `keep_awake_active` `false → true → false` toggles may re-enter `CountingDown` or fire a second `Trigger`.
   - Store `canceled_at_idle_secs: Option<u64>` in `cancel_countdown()` (cleared in `update_config`) so re-arming requires user input (`sample.user_idle_seconds < canceled_at`) or `sample.user_idle_seconds >= canceled_at.saturating_add(u64::from(required_idle))`.
3. `modules/power/mod.rs`: migrate to `ModuleLifecycle`, pass `ctx: &ModuleContext` explicitly into `start_smart_idle_watcher(&self, ctx)` so `PowerModule::start` spawns the watcher first and commits `self.lifecycle.start(ctx)` only after success (fixing both half-active rollback and silent event/audit loss); roll back `SmartIdleEngine` config in `update_smart_idle` if watcher spawn fails; call `self.platform.reset_baselines()` in `stop()`; stop calling `list_power_plans()` on Keep Awake / Smart Idle actions; read `prev_active`/`target_name` from `cached_snapshot` first inside `switch_power_plan` and normalize GUIDs before comparing.
4. `core/platform/power.rs`:
   - Add default trait methods `sample_idle_metrics_dry_run(&self)` (delegating to `sample_idle_metrics`) and `reset_baselines(&self)` (`{}`), overridden in `Win32PowerPlatform` with isolated `watcher` vs `dry_run` baselines; when `total == 0` or `elapsed_ms == 0` returns `Ok(None)`, do **not** overwrite `prev_slot`.
   - In `read_user_idle_seconds`: clamp negative multi-core skew `(elapsed_ms as i32) < 0` to `0`.
   - In `sample_net_kbps`: inspect `MIB_IF_ROW2.InterfaceAndOperStatusFlags._bitfield` via exact MSVC LSB-first masks (`HardwareInterface = 0x01`, `FilterInterface = 0x02`, falling back to `FilterInterface == 0` non-loopback non-tunnel UP interfaces if zero hardware interfaces are UP), reading `unsafe { row.InterfaceLuid.Value }` with `// SAFETY:` into per-LUID `HashMap<u64, u64>` deltas.
   - Move `parse_guid` / `normalize_guid` outside `#[cfg(windows)]` with exact paired `{...}` check and `.bytes().all(|b| b.is_ascii_hexdigit())`; switch `DisplayOff` to `SendNotifyMessageW(HWND_BROADCAST, WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2))` returning `Result<()>` directly (non-blocking on hung windows, zero false `ERROR_TIMEOUT` audit failures).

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
- Create: `src/shared/format.ts`, `src/shared/format.test.ts`, `src/shared/hooks/useTauriEvent.ts`, `src/shared/ui/ModuleHeader.tsx`, `src/shared/ui/moduleState.ts`, `src/shared/ui/ErrorBanner.tsx`, `src/shared/ui/ConfirmDialog.tsx`
- Modify: `src/shared/ui/SegmentedControl.tsx`, `src/shared/ui/ToastNotice.tsx`, `src/shared/ui/ToastNotice.test.tsx`, `src/shared/ui/tokens.css`, `src/shared/hooks/useThemeSync.ts`, `src/shared/hooks/useWindowControls.ts`, `src/modules/hygiene/HygieneView.tsx`, `src/modules/hygiene/CacheCleanerTab.tsx`, `src/modules/processes/processTree.ts`, `src/modules/processes/ProcessExplorerTab.tsx`
- Delete: `src/modules/hygiene/formatBytes.ts`

**Interfaces:**
- Consumes: `src/shared/ipc` (`AppError`, `ModuleStatus`, `ThemeMode`), `src/shared/ui/{StatusDot,cn}`
- Produces:
  - `src/shared/format.ts`: `formatBytes(bytes: number | null | undefined): string`, `formatMemoryKb(memoryKb: number): string` (scales KB → MB → GB; formats `>= 100 MB && < 1024 MB` as whole MB e.g. `"300 MB"`), `formatCpuTenths(cpuTenths: number): string`
  - `src/shared/hooks/useTauriEvent.ts`: `useTauriEvent<T>(eventSource: { listen: (cb: (event: { payload: T }) => void) => Promise<() => void> }, handler: (payload: T) => void, enabled?: boolean)` (stable singleton event source, `handlerRef` synced in `useEffect` for `eslint-plugin-react-hooks@7.1.1`)
  - `src/shared/ui/ModuleHeader.tsx`: `<ModuleHeader title status actions? />` (exports component + TS types only — keeps `react-refresh/only-export-components` warning-free)
  - `src/shared/ui/moduleState.ts`: `resolveModuleUiState(status, opts)` (separate `.ts` module!)
  - `src/shared/ui/ErrorBanner.tsx`: `<ErrorBanner error onDismiss />`
  - `src/shared/ui/ConfirmDialog.tsx`: `<ConfirmDialog open title description confirmLabel busyLabel? confirmTone? icon? busy onConfirm onCancel>{children}</ConfirmDialog>` (jsdom 31 `showModal === undefined` fallback + `useId()`)
  - `SegmentedControl`: supports `value: T | null` (omits sliding thumb when `activeIndex < 0`)
  - `ToastNotice`: accepts optional `noticeKey?: number` with independent `hoveredRef` / `focusedRef` reset in `useEffect`

- [ ] **Step 1: Write failing Vitest tests in `src/shared/ui/ToastNotice.test.tsx` and `src/shared/format.test.ts`**

```ts
// In src/shared/ui/ToastNotice.test.tsx:
// - hover then manual close does NOT lock out auto-dismiss on subsequent toasts
//   (renders toast 1, mouseEnter, clicks Dismiss, renders toast 2 with fake timers, advances autoDismissMs -> asserts onDismiss called!)
// - mouseLeave does NOT prematurely dismiss while Dismiss button retains keyboard focus
// - repeated identical message with incremented noticeKey restarts auto-dismiss timer

// In src/shared/format.test.ts:
// - formatMemoryKb scales 512 -> "512 KB", 12800 -> "12.5 MB", 307200 -> "300 MB", 4404019 -> "4.20 GB"
// - formatBytes handles null/undefined/0 cleanly as "0 B"
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `pnpm vitest run src/shared/ui/ToastNotice.test.tsx src/shared/format.test.ts`
Expected: FAIL on hover+close lockout and missing `src/shared/format.ts`.

- [ ] **Step 3: Implement shared primitives, `useTauriEvent`, and fix `ToastNotice` / `SegmentedControl` / `useThemeSync` / `useWindowControls` / `tokens.css`**

1. Create `src/shared/format.ts` (`formatBytes`, `formatMemoryKb` formatting `>= 100 MB && < 1024 MB` as whole MB to preserve `ProcessesView.test.tsx`, `formatCpuTenths`); delete `src/modules/hygiene/formatBytes.ts` and update imports in `HygieneView.tsx`, `CacheCleanerTab.tsx`, `processTree.ts` (re-exporting `formatMemoryKb` / `formatCpuTenths`), and `ProcessExplorerTab.tsx` so Task 9 commits green!
2. Create `src/shared/hooks/useTauriEvent.ts` accepting `{ listen: (cb: (event: { payload: T }) => void) => Promise<() => void> }` (callers pass `events.fooEvent` directly so deps `[eventSource, enabled]` are stable), updating `handlerRef.current = handler` inside `useEffect(() => { handlerRef.current = handler; }, [handler])` (compliant with `react-hooks/refs`), and guarding late-resolving `listen()` promises with `let active = true; ... if (!active) unlisten();`.
3. Create `src/shared/ui/ModuleHeader.tsx` (component + types only), `src/shared/ui/moduleState.ts` (`resolveModuleUiState` checking `status.health.state === "error"` **before** `!status.enabled` so failed `module.stop()` errors are never masked as `"Disabled · Zero Cost"`!), `src/shared/ui/ErrorBanner.tsx`, and `src/shared/ui/ConfirmDialog.tsx` matching `DESIGN.md` tokens (preserving jsdom 31 `showModal === undefined` `setAttribute("open", "")` fallback, `useId()` for `aria-labelledby`, `busyLabel`/`confirmTone`/`icon`, without conflicting `backdrop:bg-black/55` classes or backdrop-click handlers on padded `<dialog>`).
4. Update `src/shared/ui/SegmentedControl.tsx` to accept `value: T | null` and omit the sliding thumb when `activeIndex < 0` (fixes Keep Awake custom durations in Task 12).
5. Fix `ToastNotice.tsx`: separate `hoveredRef` and `focusedRef`, check `!event.currentTarget.contains(event.relatedTarget as Node | null)` in `onBlur`, reset both refs inside `useEffect([message, noticeKey, autoDismissMs])` (never during render — `react-hooks/refs`), include `noticeKey` in both popover/announce and timer effects, honor `autoDismissMs` on resume, and keep `onDismiss` in a ref.
6. Fix `useWindowControls.ts`: share a monotonic sequence ref across initial `isMaximized()`, `onResized`, and `toggleMaximize()`, with an `activeRef` unmount guard, and remove dead `startDragging` export.
7. Fix `useThemeSync.ts`: change parameter to `ThemeMode | null | undefined` (no-op until theme resolves) and remove unused `dataset.theme` write.
8. Update `src/shared/ui/tokens.css`: remove global `text-rendering: optimizeLegibility` so dense 1s-updating tables stay on Chromium's fast text path.

- [ ] **Step 4: Run frontend checks**

Run: `pnpm typecheck; if ($LASTEXITCODE -eq 0) { pnpm lint }; if ($LASTEXITCODE -eq 0) { pnpm test }`
Expected: All PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src/shared/ src/modules/hygiene/ src/modules/processes/processTree.ts src/modules/processes/ProcessExplorerTab.tsx
git commit -m "refactor(ui): add shared module primitives, formatters, useTauriEvent, and fix ToastNotice lockout"
```

---

### Task 10: Code-Split `WindowRouter`, CSP-Safe Zero-FOWT & Command Palette Fixes

**Files:**
- Create: `public/window-init.js`
- Modify: `index.html`, `eslint.config.js`, `src/shared/ui/tokens.css`, `src/app/WindowRouter.tsx`, `src/app/palette/commandParser.ts`, `src/app/palette/commandParser.test.ts`, `src/app/windows/PaletteShell.tsx`, `src/app/windows/MiniShell.tsx`, `src/app/AppShell.tsx`, `src/app/AppShell.test.tsx`, `src/app/views/AuditLogView.tsx`, `src/app/views/SettingsView.tsx`, `src/modules/processes/ProcessesView.tsx`, `src/modules/hygiene/HygieneView.tsx`

**Interfaces:**
- Consumes: `commands.hideWindow`, `events.hotkeyStatusUpdatedEvent`, `MainSection`, `useTauriEvent`, `ErrorBanner`, `useThemeSync(ThemeMode | null | undefined)`
- Produces:
  - Code-split `WindowRouter` (`React.lazy` chunks for `AppShell`, `MiniShell`, `PaletteShell`; `AppShell` child views remain synchronous for View Transitions & `<h1>` focus routing)
  - CSP-compliant static `public/window-init.js` pre-paint transparency initializer (with `eslint.config.js` browser globals + `tokens.css` `html.window-transparent` cascade onto `body` and `#root`)
  - Priority-boosted `buildPaletteCommands` guaranteed to rank all parsed dynamic queries at index `0` (`:8080`, `port :5173`, `kill :3000`, `awake 1.5h`, `awake 60m`, `awake 120m`, `awake 2 hours`, disabled `awake off` / `power high`)
  - Nonce-based `NavigationRequest { section: MainSection; query: string | null; nonce: number }` forwarded via optional `initialQueryNonce?: number` to `ProcessesView` & `HygieneView` (100% backwards-compatible with existing tests)

- [ ] **Step 1: Write failing tests in `src/app/palette/commandParser.test.ts` and `src/app/AppShell.test.tsx`**

```ts
// In src/app/palette/commandParser.test.ts:
// - dynamic queries with shorthand/unit rewrites always match at index 0 when modules are enabled
//   (asserts ":8080", "port :5173", "kill :3000", "port 00080", "awake 1.5h", "awake 60m", "awake 120m", "awake 2 hours", "awake 30 mins", "awake 45min" all return non-empty results with expected action at index 0; asserts "awake 1m" uses singular "1 minute")
// - disabled power fallback still surfaces enable action for "awake off" and "power high"

// In src/app/AppShell.test.tsx:
// - deduplicates audit entries when auditLogUpdatedEvent races with initial load (both live and initial merge)
// - routes mainNavigateEvent (including same-section deep-links) and Ctrl+1..6 through navigateTo with fresh nonce
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `pnpm vitest run src/app/palette/commandParser.test.ts src/app/AppShell.test.tsx`
Expected: FAIL on `:8080`, `awake 1.5h`, `awake 120m`, and audit dedup.

- [ ] **Step 3: Implement code splitting, CSP-safe zero-FOWT, Command Palette fixes, and Shell/Audit/Settings fixes**

1. Create `public/window-init.js`, add `<script src="/window-init.js"></script>` in `index.html` `<head>` (allowed by `tauri.conf.json` `default-src 'self'` — never an inline `<script>`!), add a config block for `public/**/*.js` in `eslint.config.js` declaring readonly browser globals (`window`, `document`, `URLSearchParams`) so `pnpm lint` passes cleanly, update `src/shared/ui/tokens.css` so `html.window-transparent, html.window-transparent body, html.window-transparent #root, body.window-transparent { background-color: transparent; }`, and remove `classList.remove("window-transparent")` cleanups from `PaletteShell.tsx` and `MiniShell.tsx` (eliminates React 19 StrictMode flash and rounded-corner halo).
2. `src/app/WindowRouter.tsx`: switch to `React.lazy` for `AppShell`, `MiniShell`, and `PaletteShell` wrapped in `<Suspense fallback={null}>` (keep `AppShell`'s lightweight M0–M2 child views synchronous so `document.startViewTransition()`, `<h1>` focus routing, and `AppShell.test.tsx` stay instant and reliable).
3. `src/app/palette/commandParser.ts`: include raw `normalized` query string inside `keywords` for all dynamic command builders (`:port`, `port`, `kill`, `awake`, `clean`), add an explicit dynamic-match priority boost (`priorityMatch: true` → `+200` score) so parsed dynamic commands mathematically guarantee index `0`, fix `"1 minute"` singular grammar, and add `"off"` / `"high"` / `"balanced"` / `"saver"` aliases to disabled-Power fallback keywords.
4. `src/app/windows/PaletteShell.tsx`:
   - Replace every dismissal `commands.toggleWindow("palette")` with `commands.hideWindow("palette")`.
   - Pass nullable `config?.theme` to `useThemeSync` (no `?? "dark"` flash).
   - Defer boot-time IPC hydration until first open (`paletteOpenedEvent`), AND guard the first-open lazy-chunk race: on mount right after registering listeners, **only when `"__TAURI_INTERNALS__" in window`**, check `getCurrentWindow().isVisible()` (permitted via Task 3's `palette-window.json`; do **not** OR with `document.hasFocus()` since jsdom 31 returns `true` for hidden test mounts!) plus a one-shot `window` `"focus"` listener fallback if `!hydratedRef.current` — if already visible, call `hydrate()` and focus `inputRef.current` immediately. Subscribe via `useTauriEvent` (`configUpdatedEvent`, `powerStateEvent`, `hotkeyStatusUpdatedEvent`, `paletteOpenedEvent`), store `hotkeyStatus` (falling back to `"Ctrl+K"` when not `"registered"`), and remove duplicated `hydrate`/`reloadPaletteContext` code.
   - Wrap `buildPaletteCommands` in `useMemo`; remove no-op `backdrop-blur-xl`; fix ARIA `role="combobox"`, `aria-activedescendant`, remove nested `<button>` inside `role="option"`, land initial/clamped selection on the first non-disabled item when `filtered[0]?.disabled` is true, skip disabled items on `ArrowUp`/`ArrowDown`, and call `el?.scrollIntoView?.({ block: "nearest" })` (jsdom-safe).
5. `src/app/windows/MiniShell.tsx`: replace `toggleWindow("mini")` close button with `hideWindow("mini")`, pass nullable `theme` (`useState<ThemeMode | null>(null)`) to `useThemeSync`, subscribe via `useTauriEvent`, remove no-op `backdrop-blur-xl`.
6. `src/app/AppShell.tsx`, `AppShell.test.tsx`, `AuditLogView.tsx`, `SettingsView.tsx`, `ProcessesView.tsx`, `HygieneView.tsx`:
   - Pass nullable `bootstrap?.config.theme` to `useThemeSync`.
   - Fix `resolveHealthTone` in `AppShell.tsx` and module status badge in `SettingsView.tsx` to check `mod.health.state === "error"` **before** `!mod.enabled` (matching Task 2 failed-stop visibility).
   - Subscribe to all Tauri events via `useTauriEvent` (including `hotkeyStatusUpdatedEvent`; update `mockEvents` in `AppShell.test.tsx`); deduplicate/merge `auditEntries` by `id` on BOTH initial `listAuditEntries` load and live `auditLogUpdatedEvent`, and remove redundant `loadAuditEntries()` calls after actions.
   - Use `{ section: MainSection, query: string | null, nonce: number }` for deep-link navigation: set `navRequest` unconditionally BEFORE the `if (next === active) return` view-transition guard so same-section deep-links (`port:3000` while already on `processes`) always trigger; pass optional `initialQueryNonce?: number` to `ProcessesView` and `HygieneView` (comparing `(initialQuery, initialQueryNonce)` so repeated identical deep-links re-run while keeping existing test calls unchanged); route `mainNavigateEvent` and `Ctrl+1..6` through `navigateTo()`.
   - Hoist `WORKBENCH_ITEMS` / `SYSTEM_ITEMS` constants, extract one nav item renderer, avoid layout-thrashing sidebar transitions where unneeded, and replace inline danger alert banner with `<ErrorBanner>`.
   - Memoize `AuditLogView` filtering + single-pass outcome counts; change `onUpdatePaletteShortcut` to return `Promise<boolean>` so `SettingsView` clears `shortcutOverride` ONLY when the save succeeds (`true`) and preserves the typed draft on rejected/conflicting saves.

- [ ] **Step 4: Run frontend checks**

Run: `pnpm typecheck; if ($LASTEXITCODE -eq 0) { pnpm lint }; if ($LASTEXITCODE -eq 0) { pnpm test }; if ($LASTEXITCODE -eq 0) { pnpm build }`
Expected: All PASS with 0 warnings; `dist/assets/` contains split chunks for `MiniShell` and `PaletteShell`.

- [ ] **Step 5: Commit**

```powershell
git add public/window-init.js index.html eslint.config.js src/shared/ui/tokens.css src/app/ src/modules/processes/ProcessesView.tsx src/modules/hygiene/HygieneView.tsx
git commit -m "perf(shell,palette): code-split windows, add CSP-safe transparency, fix dynamic command ranking, hideWindow race, and ARIA combobox"
```

---

### Task 11: `processTree.ts` Spanning-Forest Fix & 60fps Windowed `ProcessExplorerTab` / `useProcessesState`

**Files:**
- Create: `src/modules/processes/useTableWindow.ts`
- Modify: `src/modules/processes/processTree.ts`, `src/modules/processes/processTree.test.ts`, `src/modules/processes/useProcessesState.ts`, `src/modules/processes/ProcessExplorerTab.tsx`, `src/modules/processes/PortsTab.tsx`, `src/modules/processes/TerminateDialog.tsx`, `src/modules/processes/ProcessesView.tsx`, `src/modules/processes/ProcessesView.test.tsx`

**Interfaces:**
- Consumes: `src/shared/format.ts`, `src/shared/ui/{ModuleHeader,moduleState,ErrorBanner,ConfirmDialog}`, `ProcessInfo.creationTime`
- Produces:
  - Iterative, shuffle-invariant, cycle-free `buildCollapsibleTreeRows` / `buildFlatRows` in `processTree.ts`
  - jsdom-safe, React-Hooks-v7 compliant `useTableWindow({ itemCount, rowHeight, overscan, scrollRef })` returning `{ startIndex, endIndex, topSpacerPx, bottomSpacerPx }`
  - Generation-guarded, React-Hooks-v7 compliant `useProcessesState`

- [ ] **Step 1: Write failing Vitest tests in `src/modules/processes/processTree.test.ts` and `src/modules/processes/ProcessesView.test.tsx`**

```ts
// In src/modules/processes/processTree.test.ts:
// - two_node_cycle_never_double_counts_cpu_memory_or_descendants
//   ([{pid:1,parentPid:2,cpuTenths:10,memoryKb:100},{pid:2,parentPid:1,cpuTenths:20,memoryKb:200}] -> collapsed root displayCpuTenths==30, displayMemoryKb==300, descendantCount==1; expanded child has hasChildren==false)
// - deep_chain_beyond_depth_8_never_teleports_nodes_to_depth_0_or_vanishes_on_collapse
//   (14-node chain P0..P13 -> expanded emits all 14 under P0 with visual depth clamped <= 8; collapsed P0 emits 1 row with descendantCount==13)
// - search_reports_visible_descendant_count_matching_rendered_children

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
   - Build strictly from deduplicated `byPid.values()`. Break cycles via an $O(N)$ iterative 3-color (`0=unvisited, 1=visiting, 2=done`) functional-graph pass walking `parentPid` and selecting `Math.min(...cycle)` as root (detaching its parent edge) BEFORE rolling up `SubtreeStats` — 100% shuffle-invariant, zero stack overflow on deep chains, zero double-counting, and zero phantom chevrons.
   - Walk full tree depth while clamping only visual `depth = Math.min(realDepth, 8)` (`MAX_VISUAL_DEPTH = 8`); set `descendantCount` in search mode to `visibleDescendantCount` (number of descendants with `hasMatchInSubtree === true`, matching rendered children and `{descendantCount + 1}` badge); guard orphan fallback loop with `if (visited.size < byPid.size)`.
2. `src/modules/processes/useTableWindow.ts`: ~40-line scroll-listener hook over a bounded container ref calculating visible `[startIndex, endIndex)` + top/bottom spacer pixel heights:
   - Guard `typeof ResizeObserver !== "undefined"` and default `viewportHeight` to `560` when `clientHeight === 0` (so jsdom 31 tests render rows cleanly without throwing).
   - Never read `scrollRef.current` during render and never call `setState` synchronously inside `useEffect` (update strictly inside `ResizeObserver`, `scroll`, or `requestAnimationFrame` callbacks — compliant with `eslint-plugin-react-hooks@7.1.1`).
   - Clamp `scrollTop`, `startIndex`, and `endIndex` against `itemCount` so filtering from 400 rows to 3 rows never leaves a blank table.
3. `src/modules/processes/ProcessExplorerTab.tsx` & `PortsTab.tsx`:
   - Wrap tree/flat builds and `totalCpuTenths` in `useMemo`; place process table in a dedicated bounded `max-h-[min(62vh,560px)] overflow-y-auto` scroll container with an **opaque** sticky `<thead>` (remove `content-visibility: auto` on the windowed container), enforce a true `52px` fixed row height via `py-1.5` `<td>` cells wrapping content in `h-[40px] flex flex-col justify-center overflow-hidden` (because HTML `<tr>` height is only a minimum and cannot clip overflowing 2-line cells!), omit 0px spacer `<tr>` rows (`border-0 p-0` `<td colSpan={6} />`), display accurate `{orderedRows.length} rows` counter, and use a `React.memo` row component with stable callbacks (eliminates `INITIAL_VISIBLE_ROWS` cliff).
   - Reset `interactionPaused` to `false` when visible row count hits `0` (via render-time adjustment or event handler, never sync `setState` in `useEffect` — Review Focus #5); add `onFocusCapture`/`onBlurCapture` to `PortsTab` too.
   - Fix `"1 child process"` singular grammar (and update `ProcessesView.test.tsx:205` expectation); add `<caption>` and `scope="col"` on both tables; make `PortsTab` row keys stable without raw array index `${idx}` (use `${protocol}-${localAddr}-${localPort}-${pid}-${state}` with per-tuple occurrence count only if duplicates appear).
4. `src/modules/processes/useProcessesState.ts`, `TerminateDialog.tsx`, `ProcessesView.tsx`:
   - Add monotonic `requestSeqRef` ignoring stale snapshots (and bump `requestSeqRef` on optimistic `setProcessPriority` so an older in-flight poll cannot revert the dropdown); clear `settled`/`rawSnapshot` when `active` flips `false` using the render-time `prevActive` adjustment pattern (`react-hooks/set-state-in-effect` compliant); surface polling errors in degraded/error state; keep `busyAction` active through forced post-terminate refresh inside `try/finally` (bypassing poll `inFlightRef` suppression); pass `noticeKey` to `ToastNotice`.
   - Adopt `<ModuleHeader>`, `resolveModuleUiState`, `<ErrorBanner>`, and `<ConfirmDialog>` (in `TerminateDialog.tsx`).

- [ ] **Step 4: Run frontend checks**

Run: `pnpm typecheck; if ($LASTEXITCODE -eq 0) { pnpm lint }; if ($LASTEXITCODE -eq 0) { pnpm test }`
Expected: All PASS with 0 warnings.

- [ ] **Step 5: Commit**

```powershell
git add src/modules/processes/
git commit -m "perf(processes): fix processTree cycles/depth, add windowed table rendering, and eliminate polling races"
```

---

### Task 12: `Hygiene` & `Power` Async Race Fixes, Lifted Tab/Report State Retention & Shared Primitive Adoption

**Files:**
- Modify: `src/modules/hygiene/{useHygieneState.ts,HygieneView.tsx,CacheCleanerTab.tsx,StartupManagerTab.tsx,CleanConfirmDialog.tsx,HygieneView.test.tsx}`, `src/modules/power/{usePowerState.ts,PowerView.tsx,KeepAwakeSection.tsx,PowerPlansSection.tsx,SmartIdleSection.tsx,PowerView.test.tsx}`, `src/modules/monitor/MonitorView.tsx`, `src/modules/processes/ProcessesView.tsx`, `src/app/AppShell.tsx`

**Interfaces:**
- Consumes: `src/shared/ui/{ModuleHeader,moduleState,ErrorBanner,ConfirmDialog,SegmentedControl}`, `src/shared/format.ts`, `src/shared/hooks/useTauriEvent.ts`
- Produces:
  - Race-free, React-Hooks-v7 compliant `useHygieneState` (lazy startup tab fetch, monotonic scan/startup seq IDs, `cleaning` active through post-clean refresh, preserved `includeProjects`, cleared cleaned selections) and `usePowerState` (loading skeleton on disable→enable via render-time `prevEnabled` check, `useTauriEvent`, monotonic seq IDs)
  - Preserved `Hygiene` `scanReport` / `lastCleanResult` / `lastIncludeProjects` and `Processes`/`Hygiene` active sub-tab state lifted into `AppShell` so inactive views truly unmount (zero stray `Ctrl` listeners, zero hidden `<h1>` collisions, zero background polling)

- [ ] **Step 1: Write failing Vitest tests in `HygieneView.test.tsx` and `PowerView.test.tsx`**

```ts
// In src/modules/hygiene/HygieneView.test.tsx:
// - keeps cleaning busy until post-clean rescan completes and preserves includeProjects flag
// - does not eagerly call listStartupEntries while on default Caches tab; loads on switching to Startup tab
// - prevents adding duplicate project scan roots (case/slash-insensitive), preserves root input on failed save, and allows backspacing staleDays input cleanly

// In src/modules/power/PowerView.test.tsx:
// - renders loading skeleton (not blank ready state) when Power transitions from disabled to enabled
// - highlights custom duration cleanly (no falsely active preset thumb for 45m Keep Awake, shows Custom badge)
// - PowerPlansSection supports keyboard arrow navigation across radio group without firing redundant IPC on active plan
```

- [ ] **Step 2: Run targeted tests to verify they fail**

Run: `pnpm vitest run src/modules/hygiene/HygieneView.test.tsx src/modules/power/PowerView.test.tsx`
Expected: FAIL on re-enable blank state, eager startup fetch, `cleaning` timing, and custom preset highlight.

- [ ] **Step 3: Implement Hygiene, Power, Monitor & Shell state retention upgrades**

1. `src/modules/hygiene/*`:
   - Add monotonic sequence counters to `runDryRunScan` and `refreshStartup`; defer `listStartupEntries()` until Startup tab is opened.
   - Keep `cleaning = true` until post-clean `scanHygieneCaches` completes; preserve `lastIncludeProjects` on post-clean rescan; lift `selectedTargetIds` / `selectedArtifacts` into `HygieneView` (or pass an `onCleanComplete` reset callback from `CacheCleanerTab`) so cleaned selections clear inside the async `cleanSelected` completion callback (never sync `setState` in `useEffect`); keep `CleanConfirmDialog` `permanent` checkbox stable while `busy` (reset via render-time `prevOpen` check or unmounting body on close).
   - Use nullable draft overrides (`staleDaysDraft ?? String(config.staleDays)` and `includeProjectsOverride ?? ...`, matching `SettingsView.tsx` & `react-hooks/set-state-in-effect`) so inputs sync cleanly with `config` updates while allowing backspacing; change `onSaveConfig` to return `Promise<boolean>` so `handleAddRoot` clears input ONLY on `true` and deduplicates roots case-insensitively with trimmed slashes/backslashes; guard `clean:` deep-link scanning with `lastConsumedNonceRef` (prevents StrictMode double-scan) and don't consume/discard while Hygiene is disabled.
   - Adopt `<ModuleHeader>`, `resolveModuleUiState`, `<ErrorBanner>`, `<ConfirmDialog>`, and `formatBytes` from `@/shared/format`.
2. `src/modules/power/*`:
   - In `usePowerState`: reset `loading = true` when `enabled` flips `false -> true` via render-time `prevEnabled` check (never sync `setState` in `useEffect`), add monotonic request seq counter, migrate event subscription to `useTauriEvent(events.powerStateEvent, ...)`, add `ToastNotice` feedback parity.
   - In `KeepAwakeSection`: pass `null` to `SegmentedControl` for custom non-preset durations (no falsely highlighted preset thumb) and show an inline `Custom (${durationMinutes}m)` badge when active.
   - In `SmartIdleSection`: fix numeric input backspacing/upper-clamping (`240` / `90` / `100000`) via nullable string drafts + shared `parseAndClampThresholds` used on blur, submit, toggle, and action change; do **not** clear `draftOverrides` before Sleep confirmation resolves; adopt `<ConfirmDialog>` for Sleep confirmation.
   - In `PowerPlansSection`: remove `disabled={plan.isActive}` for proper roving `tabIndex` + ArrowUp/ArrowDown/ArrowLeft/ArrowRight radio group navigation, guarding click/arrow handlers with `if (!isBusy && !plan.isActive)` so activating the current plan never fires redundant IPC/audit entries.
   - Adopt `<ModuleHeader>`, `resolveModuleUiState`, and `<ErrorBanner>` in `PowerView.tsx` and `MonitorView.tsx`.
3. `src/app/AppShell.tsx` & `ProcessesView.tsx` & `HygieneView.tsx`: lift lightweight UI cache into `AppShell` (`processesTab`, `hygieneTab`, `hygieneCacheState: { scanReport, lastCleanResult, lastIncludeProjects }` — cleared automatically whenever `hygiene` transitions to disabled in `handleToggleModule` or `configUpdatedEvent` so re-enable starts fresh) passed as controlled/initial state to `ProcessesView` and `HygieneView` so inactive views truly unmount cleanly (zero stray `Ctrl` listeners, zero hidden `<h1>` focus collisions, zero background polling) while retaining active sub-tabs and Hygiene scan results across sidebar switches.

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
git add src/modules/hygiene/ src/modules/power/ src/modules/monitor/ src/modules/processes/ProcessesView.tsx src/app/AppShell.tsx
git commit -m "fix(hygiene,power,ui): fix async races, lift tab/scan state retention, and adopt shared UI primitives"
```

---

## Wave 4 — Property-Based Testing Fortress & Runtime Smoke Verification

### Task 13: Rust `proptest` Suites (4 Suites)

**Files:**
- Modify: `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/src/modules/hygiene/path_guard.rs`, `src-tauri/src/modules/processes/guard.rs`, `src-tauri/src/core/platform/power.rs`, `src-tauri/src/core/platform/hygiene.rs`, `src-tauri/src/modules/hygiene/startup.rs`, `src-tauri/src/modules/power/smart_idle.rs`, `src-tauri/src/modules/power/keep_awake.rs`, `src-tauri/src/core/config.rs`, `src-tauri/src/core/audit.rs`

**Interfaces:**
- Consumes: All hardened Rust modules from Waves 1–2
- Produces: 4 `proptest!` suites executing inside default `cargo test` in ≤15s total with zero `proptest-regressions/` pollution

- [ ] **Step 1: Add lean `proptest` under `[dev-dependencies]` in `src-tauri/Cargo.toml`**

Add:
```toml
proptest = { version = "1", default-features = false, features = ["std"] }
```
Verify lockfile resolves cleanly and all new transitive crates (`rand`, `regex-syntax`, `num-traits`) carry `MIT OR Apache-2.0` matching `src-tauri/deny.toml` (avoiding unused `rusty-fork`/`wait-timeout`/`bit-set` deps). Note: `src-tauri/clippy.toml` enables `allow-{unwrap,expect,panic}-in-tests = true`, so `proptest!` passes `clippy --all-targets -- -D warnings` cleanly (still avoid `println!`/`eprintln!`).

- [ ] **Step 2: Write the 4 `proptest` suites**

Configure every `proptest!` block with `ProptestConfig { failure_persistence: None, cases: ... }` so test runs never create untracked `src-tauri/proptest-regressions/` files. Use `cases: 256` for pure in-memory properties and `cases: 32..=48` (with shared `TempDir` + `mklink /J` setup where applicable) for OS/I/O/thread-spawn properties so the entire `cargo test` suite finishes well under `≤15s`:

1. **`path_guard` (`modules/hygiene/path_guard.rs`):**
   - `prop_zero_escape_and_reparse_rejection`: creates the `TempDir` + `mklink /J` fixture once outside `proptest!` (or caps cases at 32), generates random nested paths, `..` segments, sibling prefix traps (`foo` vs `foobar`), and mixed case; proves every `Ok(p)` is strictly inside `canon_root` with zero reparse points along the path.
   - `prop_forbidden_root_closure`: generates random casing/slash variants and subpaths of subtree-forbidden roots; proves closure while leaving temp/cache subdirs allowed.
2. **Process Guard, GUID & Startup (`guard.rs`, `platform/power.rs`, `platform/hygiene.rs`, `startup.rs`):**
   - `prop_protection_totality_and_identity_soundness`: arbitrary `(pid, name, exe_path, creation_time, is_self_descendant)` proves protected targets always return `Err(ProtectedProcess)` and `Ok(())` requires exact name + creation_time match.
   - `prop_guid_roundtrip_and_strict_hex_rejection`: arbitrary 16 bytes roundtrip losslessly; arbitrary strings with `'+'` or unbalanced braces return `Err(InvalidInput)`.
   - `prop_decode_reg_string_stops_at_first_nul` & `prop_startup_disable_restore_roundtrip`: arbitrary UTF-16LE + trailing bytes; randomized `(name, command, expand_env)` disable→restore roundtrip leaves identical registry state and empty backup.
3. **`SmartIdleEngine` & `KeepAwakeController` (`smart_idle.rs`, `keep_awake.rs`):**
   - `prop_smart_idle_trigger_safety_and_single_fire`: arbitrary sequences of `(IdleMetricsSample, keep_awake_active, tick_secs, cancel)` prove never triggers when Keep Awake active, respects hysteresis + grace period, and never triggers twice without `user_idle_seconds < required_idle_seconds`.
   - `prop_keep_awake_thread_affinity_and_zero_leak` (`cases: 32`): randomized start/stop/drop sequences prove every `set(true)` pairs with `set(false)` on the exact same `ThreadId` and 0 threads remain after `stop()`.
4. **`ConfigStore` & `AuditLog` (`config.rs`, `audit.rs`):**
   - `prop_config_load_never_panics_and_always_sanitizes` (`cases: 48`): arbitrary byte strings (including non-UTF-8!) and JSON `Value`s with random `schemaVersion` prove panic-freedom, `schemaVersion == 0` / invalid UTF-8 recovery, exact corrupt byte preservation, and post-load bounds (`1..=240`, `1..=365`, `roots <= 20`).
   - `prop_audit_log_preserves_integrity_across_rotations` (`cases: 48`): arbitrary UTF-8 `AuditEntry` payloads + random `max_bytes` prove newest-first ordering, JSONL integrity, and cross-rotation `recent(limit)` continuity.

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
   - Verifies no IPC calls fire before `paletteOpenedEvent` when hidden, verifies immediate hydration if already visible on mount, verifies `hideWindow("palette")` (never `toggleWindow`) is called on Escape and after `navigateMainView`, verifies ARIA `combobox` / `aria-activedescendant`, initial landing on first enabled item, and arrow-key skipping of disabled items.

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
