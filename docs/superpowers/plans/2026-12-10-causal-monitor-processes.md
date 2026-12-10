# Wave 1 — Causal `Monitor` → `Processes` Diagnostics Bridge Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Connect `Monitor` and `Processes` into a single causal diagnostic loop with on-demand `Top Active` process-tree attribution in `FocusLens` (`CPU`/`Memory`), symmetric `7 OS_HOST_LAUNCHERS` tree rollup, clickable `FPS` game jump, contextual sorting + non-destructive row spotlighting in `Processes`, and `top cpu` / `top ram` Command Palette shortcuts.

**Architecture:** Extract the shared `CpuDeltaTracker` into `core/platform/cpu_tracker.rs` with a `10s` stale-baseline guard and `cpu_ready` tracking, expose an isolated read-only `ProcessUsageReader` Win32 adapter in `core/platform/monitor.rs`, implement pure deterministic tree rollup in `modules/monitor/culprits.rs`, surface `get_monitor_top_consumers` through `tauri-specta`, unify deep-link parsing in `src/shared/navigation.ts`, align `processTree.ts` to the same 7 OS host launchers, and wire `ProcessesView`/`ProcessExplorerTab`, `MonitorView`/`FocusLens`, `AppShell`, and `commandParser` with zero cross-module imports and zero background tray polling.

**Tech Stack:** Rust (Edition 2024, `windows 0.62`, `tauri 2`, `specta =2.0.0-rc.28`, `tauri-specta =2.0.0-rc.29`, `proptest 1`), React 19, TypeScript `~5.9.3`, Tailwind CSS v4 (OKLCH tokens), Vitest, `fast-check 4`, `pnpm`.

**Spec:** [docs/superpowers/specs/2026-12-10-causal-monitor-processes-design.md](../specs/2026-12-10-causal-monitor-processes-design.md) & [docs/adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md](../../adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md)

## Global Constraints

- **Module isolation:** Zero imports between `modules/monitor` and `modules/processes` in Rust or TypeScript (`eslint.config.js` enforces this). Shared Win32 sampling lives strictly in `src-tauri/src/core/platform/`; shared navigation encoding/parsing lives strictly in `src/shared/navigation.ts`.
- **Zero-cost & zero background polling:** `HardwareCollector`'s background thread is untouched. `Win32ProcessUsageReader` is invoked strictly on demand while `Monitor` is active, visible, unpaused, and on the `CPU` or `Memory` channel. `MonitorModule::stop()` and `set_ui_consumers_visible(false)` immediately reset and shrink the usage tracker cache.
- **Standard User & isolated `unsafe`:** Crate-wide `unsafe_code = "deny"` and `clippy::{unwrap_used, expect_used, panic, todo, dbg_macro, print_stdout, print_stderr} = "deny"` outside `#[cfg(test)]`. `Win32ProcessUsageReader` uses `PROCESS_QUERY_LIMITED_INFORMATION` only (no PEB command lines, no port tables, no icons) with explicit `// SAFETY:` comments inside `core/platform/`.
- **Contract-first IPC (`tauri-specta =2.0.0-rc.29`):** New DTOs use `#[serde(rename_all = "camelCase")]`, remain strictly serde-symmetric (no `#[serde(default)]` or `skip_serializing_if`), use `f64` for bytes/timestamps, `u32` for PIDs/counts, `f32` for percentages, never name a command argument `options`, never hand-edit `src/shared/ipc/bindings.ts`, and never call raw `invoke()` in feature modules.
- **UI craft (`DESIGN.md` + `craft-floor.md`):** Read `%USERPROFILE%\.agents\skills\impeccable\reference\craft-floor.md` before Tasks 5–6. Zero nested bordered cards inside `FocusLens`, zero uppercase eyebrow labels above headings, zero one-sided accent borders (`border-l-*`) on spotlighted rows, `tabular-nums` on every numeric readout, zero Win32 jargon in user copy, and run `& "$env:USERPROFILE\.agents\skills\impeccable\scripts\impeccable.cmd" detect --json --changed` after UI edits.
- **Shell & validation:** Windows PowerShell 5.1 (`;` + `$LASTEXITCODE`, never `&&`/`||`); `pnpm` only; prefix Cargo with `$env:RUSTC_WRAPPER=''` if local `sccache` hits `os error 10054`; run all 9 Frontend + Rust gates sequentially before final completion.

## Review Focus

1. **`ZeroDelta` tick before first real CPU delta (`core/platform/cpu_tracker.rs`):** Two calls within the same 15.625ms Windows timer tick right after cold start or `> 10s` stale reset must keep `is_cpu_ready() == false` (never claiming warm `0.0%` culprits); once a real `Delta` tick completes, subsequent `ZeroDelta` ticks preserve `is_cpu_ready() == true` until reset or staleness. *(Pinned in Task 1)*
2. **Malformed percent-encoding, colons in process names, and invalid PIDs in `focus:` links (`src/shared/navigation.ts`):** `parseProcessesDeepLink` must never throw `URIError` on invalid `%` sequences, must fall back to `raw_search` on `pid <= 0`, non-integer PID, or unknown metric, and must round-trip arbitrary Unicode/colon/space names losslessly. *(Pinned in Task 3)*
3. **Cold `cpuReady: false` prime-loop cap and error non-clobbering (`src/modules/monitor/useTopConsumers.ts`):** `useTopConsumers` must fire at most one fast `400ms` prime follow-up per cold stretch before backing off to `2000ms`, and transient query errors must never populate `MonitorView`'s main `actionError` banner or wipe already-rendered chips. *(Pinned in Task 6)*
4. **User interaction cancelling pending `400ms` cold-CPU scroll re-center (`src/modules/processes/ProcessExplorerTab.tsx`):** If the user manually scrolls, changes sort, types in search, or clicks another row after landing on an all-zero cold CPU snapshot, the follow-up primed snapshot must not yank the scroll position or keep the old spotlight. *(Pinned in Task 5)*
5. **Deferred deep-link preservation across disabled `Processes` and cleanup on navigation away (`src/modules/processes/ProcessesView.tsx`, `src/app/AppShell.tsx`):** Navigating to `Processes` with `focus:`/`top:` while disabled must not consume `initialQuery` until `isModuleActive` flips `true`; navigating away before enabling must clear the pending query so a later enable opens normally. *(Pinned in Task 5 & Task 6)*

---

## File Structure Map

| Area | Files | Responsibility |
| :--- | :--- | :--- |
| Shared Platform CPU Tracker & Usage Reader | `src-tauri/src/core/platform/cpu_tracker.rs` *(new)*, `src-tauri/src/core/platform/mod.rs`, `src-tauri/src/core/platform/processes.rs`, `src-tauri/src/core/platform/monitor.rs` | Shared `CpuDeltaTracker` with `10s` stale guard & `is_cpu_ready()`, shared `pub(super)` ToolHelp/times/memory helpers, and isolated `ProcessUsageReader` / `Win32ProcessUsageReader`. |
| Monitor Rollup, Lifecycle & IPC | `src-tauri/src/modules/monitor/culprits.rs` *(new)*, `src-tauri/src/modules/monitor/types.rs`, `src-tauri/src/modules/monitor/mod.rs`, `src-tauri/src/ipc/commands.rs`, `src-tauri/src/ipc/mod.rs`, `src/shared/ipc/{bindings.ts, index.ts}` | `7 OS_HOST_LAUNCHERS` pure spanning-forest rollup + `proptest`, `TopConsumerEntry`/`MonitorTopConsumers` DTOs, `MonitorModule::top_consumers()` + reset hooks, `get_monitor_top_consumers` IPC command & regenerated bindings. |
| Navigation & Palette | `src/shared/navigation.ts` *(new)*, `src/shared/navigation.test.ts` *(new)*, `src/app/palette/commandParser.ts`, `src/app/palette/commandParser.test.ts` | Canonical `port:` / `top:` / `focus:` encoders & safe parsers (`fast-check`), plus `top cpu` / `top ram` (`top mem` / `top memory`) palette commands in enabled and disabled states. |
| Process Tree Parity | `src/modules/processes/processTree.ts`, `src/modules/processes/processTree.test.ts` | Align detached launchers to the canonical 7 `OS_HOST_LAUNCHERS`, expose `effectiveParent` on `buildCollapsibleTreeRows` + `collectAncestorPids` helper, expand `fast-check` & unit tests. |
| Processes Receiver UX | `src/modules/processes/useProcessesState.ts`, `src/modules/processes/ProcessesView.tsx`, `src/modules/processes/ProcessExplorerTab.tsx`, `src/modules/processes/ProcessesView.test.tsx` | Expose `emitNotice`, defer `initialQuery` consumption until active, one-shot `400ms` cold-CPU prime, external sort sync, ancestor auto-expand, virtual scroll centering + one-shot cold re-center, 6s non-destructive spotlight, exited-PID toast. |
| Monitor Sender UX & Shell Wiring | `src/modules/monitor/useTopConsumers.ts` *(new)*, `src/modules/monitor/components/FocusLens.tsx`, `src/modules/monitor/MonitorView.tsx`, `src/modules/monitor/MonitorView.test.tsx`, `src/app/AppShell.tsx`, `src/app/AppShell.test.tsx` | On-demand `useTopConsumers` (`400ms` cold prime / `2000ms` steady / `0%` when paused, hidden, or `GPU`/`FPS`), inline `Top Active` strip + `Inspect CPU`/`Inspect Memory` + clickable FPS badge, `AppShell` `parseProcessesDeepLink` routing & end-to-end tests. |

---

### Task 1: Shared `CpuDeltaTracker` (`10s` Stale Guard) & `Win32ProcessUsageReader`

**Files:**
- Create: `src-tauri/src/core/platform/cpu_tracker.rs`
- Modify: `src-tauri/src/core/platform/mod.rs:1-16`
- Modify: `src-tauri/src/core/platform/processes.rs:89-197, 349-415, 988-1141, 1631-1655`
- Modify: `src-tauri/src/core/platform/monitor.rs:155-195, 710-785, 965-987`

**Interfaces:**
- Produces in `src-tauri/src/core/platform/cpu_tracker.rs`:
  - `pub const STALE_BASELINE_TIMEOUT: Duration = Duration::from_secs(10);`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)] pub struct ProcessCacheKey { pub pid: u32, pub creation_time: u64 }`
  - `#[derive(Debug, Clone, Copy, PartialEq, Eq)] pub enum CpuTickContext { Initial, ZeroDelta, Delta(u64) }`
  - `#[derive(Debug, Default)] pub struct CpuDeltaTracker` with:
    - `pub fn begin_tick(&mut self, current_sys_100ns: u64) -> CpuTickContext`
    - `pub fn begin_tick_at(&mut self, current_sys_100ns: u64, now: Instant) -> CpuTickContext`
    - `pub fn is_cpu_ready(&self) -> bool`
    - `pub fn sample_process(&mut self, tick: &CpuTickContext, key: ProcessCacheKey, current_proc_100ns: u64) -> u16`
    - `pub fn prune(&mut self, live_keys: &HashSet<ProcessCacheKey>)`
    - `pub fn clear(&mut self)`
- Produces in `src-tauri/src/core/platform/monitor.rs`:
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct RawProcessUsage { pub pid: u32, pub parent_pid: Option<u32>, pub name: String, pub cpu_tenths: u16, pub memory_kb: u32 }`
  - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct RawProcessUsageBatch { pub cpu_ready: bool, pub processes: Vec<RawProcessUsage> }`
  - `pub trait ProcessUsageReader: Send + Sync { fn sample_usage(&self) -> Result<RawProcessUsageBatch, AppError>; fn reset(&self); }`
  - `pub struct Win32ProcessUsageReader` (`new()`, `Default`, `impl ProcessUsageReader`)

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/core/platform/cpu_tracker.rs` and `monitor.rs`**
  - In `cpu_tracker.rs` (`#[cfg(test)] mod tests`):
    - `cpu_delta_computes_exact_interval_percentage_and_preserves_baseline_on_zero_sys_delta`: port the existing 4-tick test from `processes.rs` using `begin_tick_at`, asserting `is_cpu_ready()` is `false` after Tick 1 (`Initial`), `true` after Tick 2 (`Delta`), and stays `true` on Tick 3 (`ZeroDelta`).
    - `zero_delta_immediately_after_initial_keeps_cpu_ready_false` *(Review Focus #1)*: Tick 1 at `t0` (`sys = 10_000_000`) returns `Initial` and `is_cpu_ready() == false`; Tick 2 at `t0 + 5ms` (`sys = 10_000_000`) returns `ZeroDelta`, `sample_process` returns `0`, and `is_cpu_ready()` MUST remain `false`; Tick 3 at `t0 + 400ms` (`sys = 20_000_000`) returns `Delta(10_000_000)` and flips `is_cpu_ready() == true`.
    - `stale_gap_over_10s_clears_baselines_and_primes_fresh_initial_tick`: Tick 1 (`t0`) + Tick 2 (`t0 + 1s`, `100` tenths, `is_cpu_ready() == true`); Tick 3 at `t0 + 11s` (exactly `10s` elapsed) is NOT stale (`Delta`); Tick 4 at `t0 + 21s + 1ms` (`> 10s` elapsed) clears `per_process`, returns `CpuTickContext::Initial`, emits `0` tenths, and flips `is_cpu_ready() == false`.
    - `clear_resets_ready_flag_and_releases_capacity`: verifies `clear()` sets `is_cpu_ready() == false` and empties `per_process`.
  - In `monitor.rs` (`#[cfg(all(test, windows))]`):
    - `win32_process_usage_reader_samples_self_excludes_pid_zero_and_resets_cold_baseline`: constructs `Win32ProcessUsageReader::new()`, asserts first `sample_usage()` returns `cpu_ready == false`, contains `std::process::id()` with `memory_kb > 0`, and never emits `pid == 0`; sleeps `40ms`, asserts second `sample_usage()` returns `cpu_ready == true`; calls `reset()`, asserts next `sample_usage()` returns `cpu_ready == false`.

- [ ] **Step 2: Run platform tests to verify failure**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml core::platform::`
  - Expected: FAIL (compile error: `cpu_tracker` module and `Win32ProcessUsageReader` undefined).

- [ ] **Step 3: Implement `cpu_tracker.rs` and wire into `core/platform/processes.rs`**
  - Declare `pub(crate) mod cpu_tracker;` in `src-tauri/src/core/platform/mod.rs`.
  - Implement `CpuDeltaTracker` in `src-tauri/src/core/platform/cpu_tracker.rs` (zero `unsafe`): track `last_sys_100ns: Option<u64>`, `last_tick_at: Option<Instant>`, `has_computed_delta: bool`, and `per_process: HashMap<ProcessCacheKey, CpuBaseline>`. In `begin_tick_at(current_sys_100ns, now)`: if `last_tick_at.is_some_and(|prev| now.saturating_duration_since(prev) > STALE_BASELINE_TIMEOUT)`, call `self.clear()` before transitioning. Update `last_tick_at = Some(now)` on `Initial` and `Delta` (not `ZeroDelta`), and set `has_computed_delta = true` only on `Delta`.
  - In `src-tauri/src/core/platform/processes.rs`: replace private `CpuDeltaTracker`/`CpuTickContext`/`ProcessCacheKey` with imports from `crate::core::platform::cpu_tracker`; make `ToolhelpEntry`, `enumerate_toolhelp_processes()`, `query_system_time_100ns()`, `query_process_times(handle: HANDLE)`, and `query_process_memory_kb(handle: HANDLE)` `pub(super)` inside `win32_impl` and re-export them as `#[cfg(windows)] pub(crate) use win32_impl::{...};` so `core/platform/monitor.rs` reuses the exact tested Win32 helpers without duplicating FFI.

- [ ] **Step 4: Implement `ProcessUsageReader` and `Win32ProcessUsageReader` in `src-tauri/src/core/platform/monitor.rs`**
  - Add `RawProcessUsage`, `RawProcessUsageBatch`, `ProcessUsageReader`, and `Win32ProcessUsageReader` (holding `Mutex<CpuDeltaTracker>`).
  - In `#[cfg(windows)] impl ProcessUsageReader for Win32ProcessUsageReader`:
    1. Call `enumerate_toolhelp_processes()?` and `query_system_time_100ns()`.
    2. Lock `CpuDeltaTracker`, run `begin_tick`, build `live_keys: HashSet<ProcessCacheKey>` and `processes: Vec<RawProcessUsage>`.
    3. Skip `pid == 0`. For `pid == 4`, emit `cpu_tenths: 0, memory_kb: 0` without calling `OpenProcess`.
    4. For all other PIDs, open `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)` directly with `// SAFETY:` and wrap in `ProcessHandleGuard`: skip on `ERROR_INVALID_PARAMETER`, emit `0`/`0` on `AccessDenied` or other error, otherwise read `query_process_times` + `query_process_memory_kb`, sample `CpuDeltaTracker` when `creation_time` is `Some`, and drop handle immediately before the next PID.
    5. Call `tracker.prune(&live_keys)` and return `RawProcessUsageBatch { cpu_ready: tracker.is_cpu_ready(), processes }`.
    6. `reset()` locks and calls `tracker.clear()`.
  - Add `#[cfg(not(windows))]` stub returning `AppError::unavailable("Process usage sampling requires Windows")` and no-op `reset()`.

- [ ] **Step 5: Run platform tests & Clippy to verify pass**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml core::platform::; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
  - Expected: All `core::platform` tests PASS, zero Clippy warnings.

- [ ] **Step 6: Commit Task 1**
  - Run: `git add src-tauri/src/core/platform/cpu_tracker.rs src-tauri/src/core/platform/mod.rs src-tauri/src/core/platform/processes.rs src-tauri/src/core/platform/monitor.rs; git commit -m "feat(platform): share CpuDeltaTracker stale guard and add Win32ProcessUsageReader"`

---

### Task 2: Pure Process-Tree Rollup (`culprits.rs`), Monitor IPC DTOs, `MonitorModule::top_consumers()`, & Binding Regeneration

**Files:**
- Create: `src-tauri/src/modules/monitor/culprits.rs`
- Modify: `src-tauri/src/modules/monitor/types.rs:225-447`
- Modify: `src-tauri/src/modules/monitor/mod.rs:1-25, 260-360, 1076-1125, 1127-1577`
- Modify: `src-tauri/src/ipc/commands.rs:10-20, 408-455`
- Modify: `src-tauri/src/ipc/mod.rs:60-78`
- Regenerate: `src/shared/ipc/bindings.ts`
- Modify: `src/shared/ipc/index.ts:40-82`

**Interfaces:**
- Consumes from Task 1: `RawProcessUsage`, `RawProcessUsageBatch`, `ProcessUsageReader`, `Win32ProcessUsageReader`.
- Produces in `src-tauri/src/modules/monitor/types.rs`:
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)] #[serde(rename_all = "camelCase")] pub struct TopConsumerEntry { pub pid: u32, pub name: String, pub process_count: u32, pub cpu_usage_percent: f32, pub memory_bytes: f64 }`
  - `#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)] #[serde(rename_all = "camelCase")] pub struct MonitorTopConsumers { pub cpu_ready: bool, pub top_cpu: Vec<TopConsumerEntry>, pub top_memory: Vec<TopConsumerEntry>, pub captured_at_ms: f64 }`
- Produces in `src-tauri/src/modules/monitor/culprits.rs`:
  - `pub const MAX_TOP_CONSUMERS: usize = 3;`
  - `pub const OS_HOST_LAUNCHERS: [&str; 7] = ["explorer.exe", "wininit.exe", "services.exe", "svchost.exe", "winlogon.exe", "sihost.exe", "userinit.exe"];`
  - `pub fn rollup_top_consumers(batch: &RawProcessUsageBatch, captured_at_ms: f64) -> MonitorTopConsumers`
- Produces in `src-tauri/src/modules/monitor/mod.rs` & `src-tauri/src/ipc/commands.rs`:
  - `MonitorModule::top_consumers(&self) -> Result<MonitorTopConsumers, AppError>`
  - `pub async fn get_monitor_top_consumers(state: State<'_, AppRuntime>) -> Result<MonitorTopConsumers, AppError>` (TS: `commands.getMonitorTopConsumers()`)

- [ ] **Step 1: Write failing unit & `proptest` tests in `culprits.rs`, `types.rs`, and `modules/monitor/mod.rs`**
  - In `culprits.rs` (`#[cfg(test)] mod tests`):
    - `detaches_all_seven_os_host_launchers_while_keeping_same_name_children_and_app_subtrees`: builds `wininit.exe (500)` → `services.exe (600)` → `svchost.exe (700)` → `WindowsTerminal.exe (800)` → `pwsh.exe (801)` → `cargo.exe (802)` plus `services.exe (600)` → `MsMpEng.exe (900)` plus `Explorer.EXE (1000)` → `explorer.exe (1001)` and `Explorer.EXE (1000)` → `Code.exe (1100)` → `node.exe (1101)`; asserts `WindowsTerminal.exe` rolls up `process_count == 3`, `Code.exe` rolls up `process_count == 2`, `Explorer.EXE` keeps same-name child (`process_count == 2`), `MsMpEng.exe` is an independent root, and `wininit.exe`/`services.exe`/`svchost.exe` do NOT swallow their children.
    - `excludes_pid_zero_clamps_cpu_at_100_and_breaks_ties_deterministically`: verifies `pid == 0` with huge CPU/RAM is ignored, multi-child CPU summing to `1400` tenths clamps to `100.0`, `top_cpu` excludes `0` tenths, `top_memory` excludes `0` KB, at most 3 entries returned, and ties break by secondary metric desc → ASCII case-insensitive `name` asc → `pid` asc.
    - `cold_cpu_tick_returns_empty_top_cpu_with_populated_top_memory`: asserts `cpu_ready == false` yields `top_cpu.is_empty()` while `top_memory` is populated and sorted.
    - `proptest` (`rollup_is_shuffle_invariant_cycle_safe_and_bounded`): generates arbitrary directed graphs of `RawProcessUsage` (with self-loops, multi-node cycles, orphan parents, and all 7 `OS_HOST_LAUNCHERS`), asserts identical `MonitorTopConsumers` output across input permutations, `top_cpu.len() <= 3`, `top_memory.len() <= 3`, every `cpu_usage_percent` in `0.0..=100.0`, and `process_count >= 1`.
  - In `types.rs`: extend `monitor_ipc_types_round_trip_serde_json` and `monitor_ipc_types_export_clean_specta_typescript` to include `MonitorTopConsumers` and `TopConsumerEntry` (asserting camelCase keys `cpuReady`, `topCpu`, `topMemory`, `capturedAtMs`, `processCount`, `cpuUsagePercent`, `memoryBytes` and zero `_Serialize`/`_Deserialize` suffixes).
  - In `modules/monitor/mod.rs`:
    - `top_consumers_requires_active_module_and_resets_usage_reader_on_stop_and_hide`: uses an injected mock `ProcessUsageReader` tracking `sample_calls` and `reset_calls`; asserts `ErrorCode::ModuleDisabled` when stopped, returns rolled-up `MonitorTopConsumers` when active, invokes `reset()` when `set_ui_consumers_visible(false)` is called, and invokes `reset()` on `stop()`.

- [ ] **Step 2: Run monitor tests to verify failure**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml modules::monitor::`
  - Expected: FAIL (compile error: `culprits`, `MonitorTopConsumers`, `top_consumers` undefined).

- [ ] **Step 3: Implement `types.rs`, `culprits.rs`, `MonitorModule::top_consumers()`, and IPC registration**
  - Add `TopConsumerEntry` and `MonitorTopConsumers` to `src-tauri/src/modules/monitor/types.rs`.
  - Implement `rollup_top_consumers` in `src-tauri/src/modules/monitor/culprits.rs`: deduplicate by `pid` excluding `0`, attach parents unless `parent_pid == pid`, parent missing, or `is_detached_os_host_child` (trimmed ASCII case-insensitive match against `OS_HOST_LAUNCHERS` with different trimmed ASCII case-insensitive child name), run iterative 3-color cycle break detaching `min_pid` in each cycle, aggregate each root's subtree iteratively (`process_count`, `clamped_cpu_tenths = sum_cpu_tenths.min(1000)`, `sum_memory_kb`), and sort/slice top 3 for `top_cpu` and `top_memory`.
  - Wire `usage_reader: Arc<dyn ProcessUsageReader>` (default `Arc::new(Win32ProcessUsageReader::new())`) into `MonitorModule` via a private constructor `with_config_fps_and_usage_reader(config, fps_engine, usage_reader)` (delegated by `with_config_and_fps_engine`), implement `top_consumers(&self)` acquiring `self.read_op_gate()` + `self.lifecycle.ensure_active("Monitor")?`, and call `self.usage_reader.reset()` inside `set_ui_consumers_visible(false)` and `MonitorModule::stop()`.
  - Register `commands::get_monitor_top_consumers` in `src-tauri/src/ipc/commands.rs` (via `run_blocking`, read-only, zero `AuditLog`) and `src-tauri/src/ipc/mod.rs`.

- [ ] **Step 4: Regenerate IPC bindings, re-export types, and verify Rust & TS compilation**
  - Regenerate `src/shared/ipc/bindings.ts` (PowerShell):
    `$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS`
  - Re-export `MonitorTopConsumers` and `TopConsumerEntry` in `src/shared/ipc/index.ts`.
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml modules::monitor::; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings; pnpm typecheck`
  - Expected: All tests PASS, zero Clippy warnings, `pnpm typecheck` exits 0.

- [ ] **Step 5: Commit Task 2**
  - Run: `git add src-tauri/src/modules/monitor/culprits.rs src-tauri/src/modules/monitor/types.rs src-tauri/src/modules/monitor/mod.rs src-tauri/src/ipc/commands.rs src-tauri/src/ipc/mod.rs src/shared/ipc/bindings.ts src/shared/ipc/index.ts; git commit -m "feat(monitor): add top active process rollup and get_monitor_top_consumers IPC"`

---

### Task 3: Unified Deep-Link Grammar (`src/shared/navigation.ts`) & Command Palette (`top cpu` / `top ram`)

**Files:**
- Create: `src/shared/navigation.ts`
- Create: `src/shared/navigation.test.ts`
- Modify: `src/app/palette/commandParser.ts:1-10, 395-438`
- Modify: `src/app/palette/commandParser.test.ts:103-210`

**Interfaces:**
- Produces in `src/shared/navigation.ts`:
  - `export type ProcessesFocusMetric = "cpu" | "memory";`
  - `export type ProcessesDeepLink = { kind: "port"; portQuery: string } | { kind: "top"; metric: ProcessesFocusMetric } | { kind: "focus"; metric: ProcessesFocusMetric; pid: number; processName: string } | { kind: "raw_search"; query: string };`
  - `export function encodeProcessesPortLink(portQuery: string): string` (`"port:" + portQuery`)
  - `export function encodeProcessesTopLink(metric: ProcessesFocusMetric): string` (`"top:cpu"` | `"top:memory"`)
  - `export function encodeProcessesFocusLink(metric: ProcessesFocusMetric, pid: number, processName: string): string` (`focus:${metric}:${pid}:${encodeURIComponent(processName)}`)
  - `export function parseProcessesDeepLink(rawQuery: string | null | undefined): ProcessesDeepLink | null`

- [ ] **Step 1: Write failing unit & `fast-check` tests in `navigation.test.ts` and `commandParser.test.ts`**
  - In `src/shared/navigation.test.ts`:
    - Unit tests for `null`/`undefined`/`""` → `null`, `port:3000` → `{ kind: "port", portQuery: "3000" }`, `port:` → `{ kind: "port", portQuery: "" }`, `top:cpu`, `top:memory`, `focus:cpu:8820:cargo.exe`, `focus:memory:4100:Code.exe`, and arbitrary raw search fallback (`"node"` → `{ kind: "raw_search", query: "node" }`).
    - Malformed input resilience *(Review Focus #2)*: `focus:cpu:8820:bad%E0%A4%A.exe` does NOT throw `URIError` and preserves raw undecoded tail; `focus:cpu:0:System`, `focus:cpu:-5:foo`, `focus:cpu:abc:foo`, and `focus:gpu:100:foo` fall back safely to `{ kind: "raw_search", query }`; empty name `focus:cpu:8820:` defaults `processName` to `"PID 8820"`.
    - `fast-check` property test: for arbitrary `metric` (`"cpu" | "memory"`), `pid` (`1..=999_999`), and arbitrary non-empty Unicode/special/colon/percent `processName`, `parseProcessesDeepLink(encodeProcessesFocusLink(metric, pid, processName))` round-trips identically, and `encodeProcessesPortLink` / `encodeProcessesTopLink` round-trip identically.
  - In `src/app/palette/commandParser.test.ts`:
    - `ranks top cpu and top ram/mem/memory commands when Processes is enabled`: asserts `buildPaletteCommands("top cpu", allEnabledCtx)[0]` has `id: "processes-top-cpu"`, `action: { type: "navigate", section: "processes", query: "top:cpu" }`; and queries `"top ram"`, `"top mem"`, `"top memory"` all rank `id: "processes-top-ram"` first with `action: { type: "navigate", section: "processes", query: "top:memory" }`.
    - `surfaces Enable Processes module first for top cpu and top ram when Processes is disabled`: asserts `buildPaletteCommands("top cpu", disabledProcCtx)[0]?.id === "processes-enable"` and `buildPaletteCommands("top memory", disabledProcCtx)[0]?.id === "processes-enable"`.

- [ ] **Step 2: Run navigation & palette tests to verify failure**
  - Run: `pnpm test src/shared/navigation.test.ts src/app/palette/commandParser.test.ts`
  - Expected: FAIL (`navigation.ts` missing, `top cpu` / `top ram` assertions fail).

- [ ] **Step 3: Implement `src/shared/navigation.ts` and update `src/app/palette/commandParser.ts`**
  - Implement all encoders and `parseProcessesDeepLink` in `src/shared/navigation.ts` using regex `/^focus:(cpu|memory):(\d+):(.*)$/` with `Number.isSafeInteger(pid) && pid > 0`, `try { decodeURIComponent(rawName) } catch { rawName }`, and `"PID " + pid` fallback for empty decoded name.
  - In `src/app/palette/commandParser.ts`:
    - When `ctx.processesEnabled` is `true`, push `processes-top-cpu` (`label: "top cpu"`, `description: "Open Processes ranked by highest CPU usage"`, `keywords: "top cpu high processor culprit spike usage processes"`, `priorityMatch: /^top\s+cpu\b/.test(normalized)`, `action: { type: "navigate", section: "processes", query: encodeProcessesTopLink("cpu") }`) and `processes-top-ram` (`label: "top ram"`, `description: "Open Processes ranked by highest memory usage"`, `keywords: "top ram memory high culprit leak usage processes"`, `priorityMatch: /^top\s+(?:ram|mem|memory)\b/.test(normalized)`, `action: { type: "navigate", section: "processes", query: encodeProcessesTopLink("memory") }`).
    - When `ctx.processesEnabled` is `false`, extend `processes-enable` `keywords` with `top cpu ram memory culprit` and set `priorityMatch: Boolean(dynPort) || /^top\s+(?:cpu|ram|mem|memory)\b/.test(normalized)`.

- [ ] **Step 4: Run tests, typecheck, and lint**
  - Run: `pnpm test src/shared/navigation.test.ts src/app/palette/commandParser.test.ts; pnpm typecheck; pnpm lint`
  - Expected: All tests PASS, zero type/lint errors.

- [ ] **Step 5: Commit Task 3**
  - Run: `git add src/shared/navigation.ts src/shared/navigation.test.ts src/app/palette/commandParser.ts src/app/palette/commandParser.test.ts; git commit -m "feat(navigation): add unified Processes deep-link grammar and top cpu/ram palette commands"`

---

### Task 4: `7 OS_HOST_LAUNCHERS` Parity & Ancestor Lookup in `processTree.ts`

**Files:**
- Modify: `src/modules/processes/processTree.ts:21-38, 143-205, 405-410`
- Modify: `src/modules/processes/processTree.test.ts:330-415`

**Interfaces:**
- Produces in `src/modules/processes/processTree.ts`:
  - `export const OS_HOST_LAUNCHERS: ReadonlySet<string>` (exact 7 lowercase names: `explorer.exe`, `wininit.exe`, `services.exe`, `svchost.exe`, `winlogon.exe`, `sihost.exe`, `userinit.exe`)
  - Updated `buildCollapsibleTreeRows(...)` return type: `{ rows: DisplayProcessRow[]; parentPids: number[]; effectiveParent: ReadonlyMap<number, number | null> }`
  - `export function collectAncestorPids(effectiveParent: ReadonlyMap<number, number | null>, targetPid: number): number[]` (returns ordered `[parent, grandparent, ...]` stopping safely if missing or visited)

- [ ] **Step 1: Write failing parity and ancestor-walk tests in `src/modules/processes/processTree.test.ts`**
  - Add `detaches all 7 Windows OS host launchers so services and DCOM-launched apps stay independent roots`: models `wininit.exe (500)` → `services.exe (600)` → `svchost.exe (700)` → `WindowsTerminal.exe (800)` → `pwsh.exe (801)` → `cargo.exe (802)`, `services.exe (600)` → `MsMpEng.exe (900)`, `winlogon.exe (400)` → `userinit.exe (410)` → `sihost.exe (420)` → `ShellExperienceHost.exe (430)`, plus same-name `svchost.exe (700)` → `svchost.exe (701)`; asserts collapsed roots include `WindowsTerminal.exe` (2 descendants, rolled-up subtree metrics), `MsMpEng.exe`, `ShellExperienceHost.exe`, and `svchost.exe (700)` (1 descendant `701`), while `wininit.exe` has 0 descendants.
  - Add `collectAncestorPids walks post-detachment acyclic ancestors without crossing OS host launchers`: asserts `collectAncestorPids(result.effectiveParent, 802)` equals `[801, 800]` (stopping at `WindowsTerminal.exe`, never including `svchost.exe`), and returns `[]` for unknown PID or root PID.
  - Add `"wininit.exe"`, `"services.exe"`, `"winlogon.exe"`, `"sihost.exe"`, `"userinit.exe"` to `PROCESS_NAMES` so all existing `fast-check` graph properties fuzz all 7 launchers.

- [ ] **Step 2: Run `processTree` tests to verify failure**
  - Run: `pnpm test src/modules/processes/processTree.test.ts`
  - Expected: FAIL (`collectAncestorPids` undefined and `wininit.exe` swallows `services.exe`/`svchost.exe`/`WindowsTerminal.exe`).

- [ ] **Step 3: Implement `OS_HOST_LAUNCHERS`, `effectiveParent` return field, and `collectAncestorPids` in `src/modules/processes/processTree.ts`**
  - Export `OS_HOST_LAUNCHERS` with the exact 7 launcher names and update `isDetachedShellChild` → `isDetachedOsHostChild`.
  - Include `effectiveParent` in the return object of `buildCollapsibleTreeRows` and export `collectAncestorPids(effectiveParent, targetPid)` with a `visited` cycle guard.

- [ ] **Step 4: Run `processTree` tests, typecheck, and lint**
  - Run: `pnpm test src/modules/processes/processTree.test.ts; pnpm typecheck; pnpm lint`
  - Expected: All unit + `fast-check` properties PASS.

- [ ] **Step 5: Commit Task 4**
  - Run: `git add src/modules/processes/processTree.ts src/modules/processes/processTree.test.ts; git commit -m "feat(processes): align processTree with 7 OS_HOST_LAUNCHERS and expose ancestor lookup"`

---

### Task 5: Contextual Sort, Deferred Disabled Handoff, Cold-CPU Prime, & Non-Destructive Row Spotlight (`ProcessesView` & `ProcessExplorerTab`)

*(Read `%USERPROFILE%\.agents\skills\impeccable\reference\craft-floor.md` before editing UI files in this task.)*

**Files:**
- Modify: `src/modules/processes/useProcessesState.ts:12-45, 475-503`
- Modify: `src/modules/processes/ProcessesView.tsx:1-145, 375-420`
- Modify: `src/modules/processes/ProcessExplorerTab.tsx:1-30, 70-175, 368-595, 710-740`
- Modify: `src/modules/processes/ProcessesView.test.tsx`

**Interfaces:**
- Consumes from Task 3 & Task 4: `parseProcessesDeepLink`, `buildCollapsibleTreeRows().effectiveParent`, `collectAncestorPids`.
- Produces in `src/modules/processes/useProcessesState.ts`: adds `emitNotice: (message: string) => void` to `UseProcessesStateResult`.
- Produces in `src/modules/processes/ProcessExplorerTab.tsx`:
  - `export interface ExternalSortRequest { sortKey: ProcessSortKey; sortDir: SortDirection; nonce: number }`
  - `export interface SpotlightRequest { pid: number; processName: string; metric: "cpu" | "memory"; nonce: number }`
  - Optional props on `ProcessExplorerTabProps`: `externalSort?: ExternalSortRequest | null`, `spotlightRequest?: SpotlightRequest | null`, `onTargetExited?: (processName: string, pid: number) => void`.
  - Spotlighted `<tr>` carries `data-spotlight="true"`, full-row tint `bg-[color-mix(in_oklab,var(--accent)_12%,transparent)] shadow-[inset_0_0_0_1px_color-mix(in_oklab,var(--accent)_35%,transparent)] forced-colors:outline forced-colors:outline-1 forced-colors:-outline-offset-1 forced-colors:outline-[Highlight]` (zero `border-l-*` bars).

- [ ] **Step 1: Write failing component tests in `src/modules/processes/ProcessesView.test.tsx`**
  - `applies top:cpu and top:memory deep-links to Processes tab with unfiltered contextual sort`: asserts `initialQuery="top:cpu"` opens `"processes"` tab, leaves filter input empty, sets CPU `aria-sort="descending"`; `initialQuery="top:memory"` sets Memory `aria-sort="descending"`.
  - `focus deep-link expands collapsed ancestor branch, spotlights nested target row without filtering, and auto-clears after 6s`: renders nested `Code.exe (1000) -> node.exe (3120)` with `initialQuery="focus:cpu:3120:node.exe"`, asserts `Code.exe` expands automatically, `node.exe` row has `data-spotlight="true"`, sibling rows remain visible (search input empty), and advancing timers by `6000ms` clears `data-spotlight`.
  - `shows calm toast notice when spotlight target PID already exited while keeping ranked table visible`: renders `initialQuery="focus:cpu:9999:rustc.exe"`, asserts toast `"rustc.exe (PID 9999) has already exited."`, no row has `data-spotlight="true"`, and table stays sorted by `CPU ↓`.
  - `schedules one-shot 400ms cold-CPU prime and re-centers scroll on primed snapshot unless user interacted` *(Review Focus #4)*:
    - Case A (no user interaction): first snapshot has all `cpuTenths: 0` with target PID 3120; verifies `getProcessesSnapshot` is called a second time at `400ms` (not waiting `2000ms`), second snapshot gives PID 3120 highest CPU, and scroll re-centers cleanly.
    - Case B (user interaction before 400ms): user manually changes sort or scrolls or clicks another row before the `400ms` snapshot resolves; verifies spotlight clears on sort/row-click and scroll is NOT yanked back when the second snapshot arrives.
  - `preserves pending deep-link while disabled and executes immediately upon enabling` *(Review Focus #5)*: renders `ProcessesView` with `status={disabledStatus}` and `initialQuery="focus:cpu:3120:node.exe"`; asserts `onConsumeInitialQuery` is NOT called while disabled; rerenders with `status={runningStatus}` and same `initialQuery`; asserts `onConsumeInitialQuery` IS called, `"processes"` tab opens sorted `CPU ↓`, and PID 3120 is spotlighted.

- [ ] **Step 2: Run `ProcessesView` tests to verify failure**
  - Run: `pnpm test src/modules/processes/ProcessesView.test.tsx`
  - Expected: FAIL (deep-link grammar, spotlight, cold prime, and deferred disabled handoff not implemented).

- [ ] **Step 3: Implement `emitNotice` export, `ProcessesView.tsx` deep-link & cold-CPU prime, and `ProcessExplorerTab.tsx` spotlight**
  - Export `emitNotice` from `useProcessesState.ts`.
  - Update `ProcessesView.tsx`:
    - Parse `initialQuery` via `parseProcessesDeepLink`.
    - Gate render-time deep-link application AND `useEffect` consumption (`lastConsumedKeyRef` pattern matching `HygieneView.tsx:120-166`) strictly on `isModuleActive` so disabled state preserves intent.
    - On `top` / `focus`: switch uncontrolled tab to `"processes"`, clear `query` to `""`, set `externalSort` (`{ sortKey: link.metric, sortDir: "desc", nonce }`), set `spotlightRequest` (`focus` only, else `null`), and arm `pendingCpuPrimeNonce` when `link.metric === "cpu"`.
    - Implement one-shot `400ms` cold-CPU prime effect: when `isModuleActive && pendingCpuPrimeNonce !== null && snapshot && snapshot.processes.length > 0 && pauseMode !== "manual" && pendingTerminate === null`, if every process has `cpuTenths === 0` and this nonce has not been primed yet, schedule one `400ms` timer calling `void refresh()`.
    - Wire `onTargetExited={(name, pid) => emitNotice(\`${name} (PID ${pid}) has already exited.\`)}`.
  - Update `ProcessExplorerTab.tsx`:
    - Render-time state sync for `externalSort` and `spotlightRequest` (when `processes.length > 0`): if target PID exists, expand collapsed ancestors via `collectAncestorPids(treeResult.effectiveParent, pid)` into `toggledPids`, set `spotlightPid`, and arm scroll + optional `awaitCpuRecenter`; if absent, clear `spotlightPid` and emit `onTargetExited` via `useEffect`.
    - Center target row in `scrollRef.current` (`targetIdx * ROW_HEIGHT_PX - (viewportHeight - ROW_HEIGHT_PX) / 2`, clamped to `[0, maxScrollTop]`, respecting `prefers-reduced-motion` and falling back to `el.scrollTop = desiredTop` + `scroll` event when `scrollTo` is absent in jsdom). Guard programmatic scroll with a ref so genuine user scroll cancels `awaitCpuRecenter`.
    - Clear `spotlightPid` and cancel `awaitCpuRecenter` after `6000ms`, or immediately on manual sort, non-empty search change, or clicking another `ProcessRow`.
    - Style spotlighted `ProcessRow` with full-row tint + inset ring + Forced Colors outline (zero `border-l-*`).

- [ ] **Step 4: Run `Processes` tests, typecheck, and lint**
  - Run: `pnpm test src/modules/processes/; pnpm typecheck; pnpm lint`
  - Expected: All `Processes` tests PASS, zero ESLint/React-Hooks warnings.

- [ ] **Step 5: Commit Task 5**
  - Run: `git add src/modules/processes/useProcessesState.ts src/modules/processes/ProcessesView.tsx src/modules/processes/ProcessExplorerTab.tsx src/modules/processes/ProcessesView.test.tsx; git commit -m "feat(processes): add contextual deep-link sorting, cold-CPU prime, and row spotlighting"`

---

### Task 6: Monitor On-Demand `Top Active` Strip, Clickable FPS Badge, & `AppShell` Integration

*(Read `%USERPROFILE%\.agents\skills\impeccable\reference\craft-floor.md` before editing UI files in this task.)*

**Files:**
- Create: `src/modules/monitor/useTopConsumers.ts`
- Modify: `src/modules/monitor/components/FocusLens.tsx:1-50, 124-335, 474-530`
- Modify: `src/modules/monitor/MonitorView.tsx:30-45, 102-120, 398-415`
- Modify: `src/modules/monitor/MonitorView.test.tsx:20-38, 213-360` (plus new `Top Active` & FPS jump tests)
- Modify: `src/app/AppShell.tsx:34-42, 327-341, 959-970`
- Modify: `src/app/AppShell.test.tsx:12-35, 226-260` (plus end-to-end Monitor→Processes & disabled-cleanup tests)

**Interfaces:**
- Consumes from Task 2, Task 3, Task 5: `commands.getMonitorTopConsumers`, `MonitorTopConsumers`, `TopConsumerEntry`, `encodeProcessesTopLink`, `encodeProcessesFocusLink`, `parseProcessesDeepLink`, `formatBytes`.
- Produces in `src/modules/monitor/useTopConsumers.ts`:
  - `export interface TopConsumersState { data: MonitorTopConsumers | null; loading: boolean; unavailable: boolean }`
  - `export function useTopConsumers(enabled: boolean, paused: boolean, channel: MonitorChannel): TopConsumersState`
- Updates `MonitorViewProps` & `FocusLensProps`: replaces `onOpenProcesses?: () => void` with `onInspectProcesses?: (deepLinkQuery: string) => void`; passes `topConsumers: TopConsumersState` into `FocusLens`.

- [ ] **Step 1: Write failing tests in `MonitorView.test.tsx` and `AppShell.test.tsx`**
  - Add `getMonitorTopConsumers: vi.fn()` to `mockCommands` (returning an empty/ready default in `beforeEach`) in both `MonitorView.test.tsx` and `AppShell.test.tsx`, and update the existing `MonitorView.test.tsx` `onOpenProcesses` / `Inspect Processes` assertion to `onInspectProcesses` / `Inspect CPU` expecting `"top:cpu"`.
  - Add tests in `src/modules/monitor/MonitorView.test.tsx`:
    - `renders Top Active chips on CPU and Memory channels, emits focus deep-links on click, and polls 400ms once when cpuReady is false` *(Review Focus #3)*:
      - First response `{ cpuReady: false, topCpu: [], topMemory: [Code.exe], capturedAtMs }` renders `"Sampling active processes..."` on `CPU` and schedules a follow-up at `400ms`.
      - If second response STILL returns `cpuReady: false`, verifies next poll backs off to `2000ms` (not `400ms`).
      - When `cpuReady: true` with `cargo.exe (3) 41.2%`, renders chip with `aria-label="Inspect cargo.exe (41.2% CPU) in Processes"`; clicking emits `"focus:cpu:8820:cargo.exe"`.
      - Switching to `Memory` shows `Inspect Memory` (clicking emits `"top:memory"`) and Memory `Top Active` chip (`Code.exe (14)` + formatted bytes); clicking emits `"focus:memory:4100:Code.exe"`.
      - Quiet idle state renders `"No active processes above 0.1% CPU"`.
      - Transient IPC error with no prior data renders `"Process attribution unavailable"` without rendering `ErrorBanner`; error after prior data keeps cached chips intact without rendering `ErrorBanner`.
    - `stops polling getMonitorTopConsumers when paused, hidden, disabled, or viewing GPU/FPS`: verifies zero additional IPC calls while paused, when `document.visibilityState` is `"hidden"`, or after switching to `GPU` or `FPS` tabs.
    - `upgrades active FPS game badge to clickable button emitting focus:cpu deep-link`: renders running FPS sample (`cyberpunk2077.exe`, PID `4242`), clicks `Inspect cyberpunk2077.exe (PID 4242) in Processes`, asserts `onInspectProcesses` called with `"focus:cpu:4242:cyberpunk2077.exe"`.
  - Add end-to-end tests in `src/app/AppShell.test.tsx`:
    - `clicking Inspect CPU or a Top Active chip in Monitor opens Processes tab sorted by CPU with row spotlight (never Port Finder)`.
    - `navigating away from disabled Processes clears pending deep-link so later enable opens normally` *(Review Focus #5)*: disables `Processes`, clicks a `Top Active` chip in `Monitor`, navigates to `Power` without enabling `Processes`, navigates back to `Processes`, enables `Processes`, and verifies no stale spotlight or exited-PID toast fires.

- [ ] **Step 2: Run `MonitorView` and `AppShell` tests to verify failure**
  - Run: `pnpm test src/modules/monitor/MonitorView.test.tsx src/app/AppShell.test.tsx`
  - Expected: FAIL (`useTopConsumers` missing, `Top Active` strip & `AppShell` deep-link routing not implemented).

- [ ] **Step 3: Implement `useTopConsumers.ts`, update `FocusLens.tsx`, `MonitorView.tsx`, and `AppShell.tsx`**
  - Implement `src/modules/monitor/useTopConsumers.ts`:
    - Track `docHidden` via `visibilitychange`; reset state during render when `!enabled`.
    - Poll non-overlapping only when `enabled && !paused && !docHidden && (channel === "cpu" || channel === "memory")`.
    - Cap fast `400ms` prime at 1 follow-up per cold stretch (`fastPrimesUsed < 1`), resetting `fastPrimesUsed = 0` once `cpuReady` becomes `true`; otherwise wait `2000ms`.
    - On IPC error: preserve existing `data` if present, else set `unavailable: true`; never surface to `MonitorView`'s `actionError`.
  - Update `src/modules/monitor/components/FocusLens.tsx`:
    - Header buttons: `Inspect CPU` → `onInspectProcesses(encodeProcessesTopLink("cpu"))`; `Inspect Memory` → `onInspectProcesses(encodeProcessesTopLink("memory"))`.
    - Add inline hairline-separated `Top Active` strip (`border-t border-[var(--border-subtle)] pt-3`, `min-h-7`, inline `Top Active` label, zero nested cards, `tabular-nums`, exact Spec 5.5 copy & accessible `aria-label`s) below `<dl>` on `CPU` and `Memory` lenses only.
    - Upgrade active `FPS` game badge to clickable `<button type="button">` with trailing `ArrowUpRight` invoking `onInspectProcesses(encodeProcessesFocusLink("cpu", fps.sample.processId, fps.sample.processName))`.
  - Update `src/modules/monitor/MonitorView.tsx`: call `useTopConsumers(isModuleActive, monitor.paused, selectedChannel)` and pass `topConsumers` and `onInspectProcesses` to `FocusLens`.
  - Update `src/app/AppShell.tsx`:
    - In `navigateTo`: when `next === "processes"`, parse via `parseProcessesDeepLink(query)`; set `processesTab("ports")` for `kind === "port"`, and `processesTab("processes")` for `kind === "top"` or `kind === "focus"`.
    - Wire `MonitorView`'s `onInspectProcesses={(deepLinkQuery) => navigateTo("processes", deepLinkQuery)}`.

- [ ] **Step 4: Run Impeccable craft check + all 9 sequential validation gates**
  - Run UI craft detector (PowerShell):
    `& "$env:USERPROFILE\.agents\skills\impeccable\scripts\impeccable.cmd" detect --json --changed`
    Expected: Zero craft-floor violations on changed UI files (fix any finding before proceeding).
  - Run all 9 Frontend + Rust gates sequentially (PowerShell, checking `$LASTEXITCODE` after each; prefix Cargo with `$env:RUSTC_WRAPPER=''` if `sccache` fails):
    1. `pnpm typecheck`
    2. `pnpm lint`
    3. `pnpm test`
    4. `pnpm build`
    5. `cargo fmt --manifest-path src-tauri/Cargo.toml --check`
    6. `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
    7. `cargo test --manifest-path src-tauri/Cargo.toml`
    8. `cargo build --manifest-path src-tauri/Cargo.toml`
    9. `pnpm verify:safe-bundle`
  - Expected: All 9 gates exit `0` with zero warnings or suppressions.

- [ ] **Step 5: Commit Task 6**
  - Run: `git add src/modules/monitor/useTopConsumers.ts src/modules/monitor/components/FocusLens.tsx src/modules/monitor/MonitorView.tsx src/modules/monitor/MonitorView.test.tsx src/app/AppShell.tsx src/app/AppShell.test.tsx; git commit -m "feat(monitor): add Top Active process strip, FPS jump, and AppShell deep-link routing"`
