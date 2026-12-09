# Milestone 3 — Hardware & FPS Monitor (`monitor`) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver Caliber's native Rust `monitor` module (CPU/RAM/GPU + PDH boost clock + NVML, read-only HWiNFO64 SHM + filtered ACPI thermal fallback, zero-`.NET` in-process Rust FPS engine with RTSS SHM & Win32 Job Object-contained PresentMon + ETW teardown, localhost Prometheus exporter, core Self-Footprint Diagnostics, live `MiniShell`, and Swiss Precision Foundry `MonitorView`).

**Architecture:** Extend `AppConfig` to schema v5 (`MonitorConfig`), isolate all Win32 FFI (`Win32JobObject`, bounded `OpenFileMappingW`/`MapViewOfFile`, PDH CPU performance & ACPI thermal zones, `GetTickCount`, `ControlTraceW` ETW teardown) in `core/platform/{job_object.rs, monitor.rs}`, promote self-footprint process-tree diagnostics to `core/diagnostics.rs`, implement `modules/monitor/` cleanly behind `Module` + `StoppableThread`, bridge telemetry/FPS events strictly to visible windows via `EventBus`, and build an Impeccable `Operate`-mode + Modern Web Guidance UI in `src/modules/monitor/`, `MiniShell`, `SettingsView`, and Command Palette.

**Tech Stack:** Rust 1.94 (Edition 2024, `windows 0.62`, `sysinfo 0.38`, `nvml-wrapper 0.10`, `httparse 1.10`, `tauri 2`, `specta =2.0.0-rc.28`, `tauri-specta =2.0.0-rc.29`, `proptest 1`), Intel `PresentMon-2.4.1-x64.exe` (905 KB, MIT, staged via Tauri `bundle.resources`), React 19, TypeScript `~5.9.3`, Tailwind CSS v4 (OKLCH tokens, `@container workspace`, native `[popover]`), Vitest, `fast-check`, `pnpm`.

**Spec:** [docs/superpowers/specs/2026-12-09-milestone-3-monitor-design.md](../specs/2026-12-09-milestone-3-monitor-design.md) & [docs/adr/0003-native-rust-monitor-and-fps-containment.md](../../adr/0003-native-rust-monitor-and-fps-containment.md)

## Global Constraints

- **Zero `.NET` & zero kernel drivers:** Zero `.NET SDK`/`Runtime`, zero `src-tauri/sidecar/`, zero Ring-0 drivers (`WinRing0`, `PawnIO`), Standard User default, read-only HWiNFO64 & RTSS shared memory.
- **Module isolation:** Zero cross-module imports between `modules/monitor` and `modules/{power,processes,hygiene}` in Rust or TypeScript.
- **Zero-cost when disabled:** `MonitorModule::stop()` joins all `StoppableThread` workers, drops NVML/PDH handles, stops any `CaliberFPS` ETW session, drops `Win32JobObject`, and closes the Prometheus listener.
- **Isolated `unsafe` & strict Rust lints:** Crate-wide `unsafe_code = "deny"`, `clippy::{unwrap_used, expect_used, panic, todo, dbg_macro, print_stdout, print_stderr} = "deny"` outside `#[cfg(test)]`. All Win32 `unsafe` lives strictly in `core/platform/{job_object.rs, monitor.rs}` with explicit `// SAFETY:` comments.
- **Lock order (strictly acyclic):** `hotkey_update_lock` -> `config_write_lock` -> `ModuleRegistry.transition_lock` -> `MonitorModule.config_update_lock` -> `MonitorModule.op_gate` -> `{inner RwLocks/Mutexes}` -> `AuditLog`/`EventBus`. `MonitorModule::stop()` acquires `op_gate.write()` only (never `config_update_lock`), and background worker callbacks only touch leaf inner locks / `EventBus` (never `op_gate` or `config_update_lock`). Never hold locks across OS polling, SHM reads, process spawns, HTTP I/O, or sleeps.
- **Contract-first IPC (`tauri-specta =2.0.0-rc.29`):** Never name any Rust IPC command parameter `options`; keep IPC structs serde-symmetric; use `f64` for all byte counts and Unix ms timestamps (`BigIntExportBehavior::Fail`); never hand-edit `src/shared/ipc/bindings.ts`; never call raw Tauri `invoke()` inside feature modules.
- **UI/UX craft (`DESIGN.md` + Impeccable `Operate` mode + Modern Web Guidance):** Read `C:\Users\Huy Gia\.agents\skills\impeccable\reference\craft-floor.md` immediately before any UI edit (Tasks 8–9). Follow Swiss Precision Foundry OKLCH tokens (`color-mix(in oklab, ...)`), Action-Only Precision Cobalt accent, zero eyebrow kickers, zero nested bordered cards, zero Win32 jargon (`PDH`, `SHM`, `ETW`, `Job Object`, `OpenFileMappingW`), `tabular-nums`, `@container workspace` responsive layout (`720px` / `1040×640` / `1440px+`), `aria-live="off"` on 1Hz counters, WCAG 2.2.2 Pause/Live stream control, native `[popover="auto"]` toggletips with progressive `@supports (position-area: ...)` anchor positioning, compositor-only transitions (`120–180ms`), and `prefers-reduced-motion` + Windows Forced Colors support. Run Impeccable mechanical detector (`& 'C:\Users\Huy Gia\.agents\skills\impeccable\scripts\impeccable.cmd' detect --json --changed`) after UI tasks.
- **Shell & gates:** `pnpm` only (never `npm`/`npx`); PowerShell 5.1 (`;` + `$LASTEXITCODE`, never `&&`/`||`); prefix Cargo with `$env:RUSTC_WRAPPER=''` if local `sccache` stalls; run all 9 gates sequentially.

## Review Focus

1. **Corrupt, truncated, or integer-overflowing `HWiNFO_SENS_SM2` / `RTSSSharedMemoryV2` buffers and 32-bit `GetTickCount` wrap-around across the 49.7-day boundary:** Both parsers must validate headers/bounds with checked arithmetic, never allocate >16 MB or panic on arbitrary bytes, and handle wrapping `u32` tick subtraction (`current_tick < time1`). *(Pinned in Task 5 & Task 6)*
2. **Desktop motherboards exposing static ACPI BIOS dummy temperatures (`27.85°C` / `301 K`, `26.85°C`, `25.85°C`) or frozen thermal zones across CPU load swings:** `AcpiThermalFilter` must reject known BIOS stub values unless dynamic variation `>= 1.5°C` was observed, and suppress frozen zones (`delta < 0.05°C` for `>= 30` samples while CPU load varies `>= 15%`) so desktop users never see fake temperatures. *(Pinned in Task 5)*
3. **Orphaned `CaliberFPS` ETW kernel session or hanging `PresentMon` pipe reader on graceful stop / 120s idle pause / app exit:** Graceful teardown must invoke `EtwSessionController::stop_session("CaliberFPS")` before bounded 150ms wait and `Win32JobObject` drop, unblocking pipe readers cleanly within `<= 200ms` with zero residual process or ETW session. *(Pinned in Task 3 & Task 6)*
4. **Disabled-module zero-cost boundary and rollback on disk persistence failure:** `update_monitor_config` while Monitor is disabled must save `AppConfig` v5 and store sanitized config with zero spawned threads/listeners; disk save failure while active must leave in-memory config and live FPS/Prometheus workers untouched; `get_monitor_snapshot`, `set_fps_tracking`, and `resume_fps_tracking` must return `ErrorCode::ModuleDisabled` when Monitor is off. *(Pinned in Task 7)*
5. **Duplicate degraded banners, hidden-window WebView wakeups, and noisy screen-reader live regions:** `MonitorView` must suppress its inline sensor degraded banner when `ModuleStateView` already displays a module-level degraded banner, keep `aria-live="off"` on 1Hz counters, expose a Pause/Live control (swapping label without `aria-pressed`), reset state when Monitor is disabled, and `lib.rs` must skip emitting telemetry/FPS events to hidden `main`/`mini` windows. *(Pinned in Task 7, Task 8 & Task 9)*

---

## File Structure Map

| Area | Files | Responsibility |
| :--- | :--- | :--- |
| Cargo, Bundle & Provenance | `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/vendor/presentmon/{PresentMon-2.4.1-x64.exe, LICENSE-PresentMon.txt, README.md}`, `THIRD_PARTY_NOTICES.md` | Add `nvml-wrapper 0.10`, `httparse 1.10`, `windows` features (`Win32_System_Diagnostics_Etw`, `Win32_System_JobObjects`, `Win32_System_Performance`); stage MIT PresentMon via `bundle.resources`; verify SHA-256 & crate licenses. |
| Config v5 | `src-tauri/src/core/config.rs` | Bump `CONFIG_SCHEMA_VERSION = 5`, add `MonitorConfig` with `sanitized()`, deterministic `v1..v4 -> v5` migration & `proptest` invariants. |
| Core Diagnostics | `src-tauri/src/core/diagnostics.rs`, `src-tauri/src/core/mod.rs` | On-demand Caliber process-tree working set & CPU snapshot (`CaliberHost`, `WebView`, `PresentMon`) against 50 MB Rust budget. |
| Win32 Platform | `src-tauri/src/core/platform/{job_object.rs, monitor.rs, mod.rs}` | Isolated `unsafe`: `Win32JobObject`, bounded `read_shared_memory_bounded` (16 MB cap), `PdhCpuFrequencyReader`, `PdhAcpiThermalReader`, `monotonic_tick_count_ms`, `Win32EtwSessionController`. |
| Monitor Domain | `src-tauri/src/modules/monitor/{types.rs, collector.rs, sensors.rs, prometheus.rs, mod.rs}` and `src-tauri/src/modules/monitor/fps/{mod.rs, rtss.rs, presentmon.rs}` | Specta DTOs, CPU/RAM/NVML collector, HWiNFO64 SHM + ACPI anti-stub chain, native Rust RTSS/PresentMon FPS engine, localhost-only `127.0.0.1` Prometheus exporter, `MonitorModule` lifecycle & health aggregation. |
| Runtime & IPC | `src-tauri/src/core/event_bus.rs`, `src-tauri/src/modules/mod.rs`, `src-tauri/src/runtime/{state.rs, windows.rs}`, `src-tauri/src/lib.rs`, `src-tauri/src/ipc/{commands.rs, events.rs, mod.rs}`, `src/shared/ipc/{bindings.ts, index.ts}` | Wire `MonitorModule`, window visibility tracking, visible-window-only event bridge, thin IPC commands/events, regenerate `tauri-specta` bindings. |
| Monitor Frontend | `src/modules/monitor/{monitorFormatting.ts, monitorFormatting.test.ts, useMonitorState.ts, MonitorView.tsx, MonitorView.test.tsx}`, `src/modules/monitor/components/{TelemetrySparkline.tsx, CoreUsageStrip.tsx, FpsStrip.tsx, HardwareFooter.tsx}`, `src/shared/ui/tokens.css`, `src/app/{AppShell.tsx, AppShell.test.tsx}` | Swiss Precision Foundry `Operate`-mode telemetry workbench (`@container workspace`, Pause/Live, 5 UI states, native `[popover="auto"]` toggletips, accessible SVGs/meters) wired into `AppShell` with updated mocks. |
| Shell, Mini, Settings & Palette | `src/app/windows/{MiniShell.tsx, MiniShell.test.tsx, PaletteShell.tsx, PaletteShell.test.tsx}`, `src/app/views/SettingsView.tsx`, `src/app/palette/{commandParser.ts, commandParser.test.ts}`, `src/app/{AppShell.tsx, AppShell.test.tsx}` | Live `MiniShell` telemetry pill, Monitor & Exporter + Self-Footprint Diagnostics in `SettingsView`, `fps on/off` & `metrics on/off` Command Palette commands and tests. |
| Docs | `docs/ARCHITECTURE.md`, `docs/ENGINEERING_RULES.md`, `AGENTS.md` | Remove obsolete `.NET` sidecar references; record Milestone 3 architecture and completion. |

---

### Task 1: Config Schema v5 (`MonitorConfig`), Crate Dependencies, & Vendored PresentMon Provenance

**Files:**
- Modify: `src-tauri/Cargo.toml`
- Modify: `src-tauri/tauri.conf.json`
- Create: `src-tauri/vendor/presentmon/PresentMon-2.4.1-x64.exe`, `src-tauri/vendor/presentmon/LICENSE-PresentMon.txt`, `src-tauri/vendor/presentmon/README.md`, `THIRD_PARTY_NOTICES.md`
- Modify: `src-tauri/src/core/config.rs`
- Regenerate: `src/shared/ipc/bindings.ts`; Modify: `src/shared/ipc/index.ts`, `src/app/AppShell.test.tsx`, `src/app/windows/PaletteShell.test.tsx`, `src/modules/hygiene/HygieneView.test.tsx` *(keeps full `cargo test` / `ts_bindings_are_up_to_date` and `pnpm typecheck` green at every commit)*

**Interfaces:**
- Produces in `src-tauri/src/core/config.rs`:
  - `pub const CONFIG_SCHEMA_VERSION: u32 = 5;`
  - `pub const DEFAULT_MONITOR_INTERVAL_MS: u32 = 1_000;`
  - `pub const MIN_MONITOR_INTERVAL_MS: u32 = 500;`
  - `pub const MAX_MONITOR_INTERVAL_MS: u32 = 5_000;`
  - `pub const DEFAULT_PROMETHEUS_PORT: u16 = 9464;`
  - `pub const MIN_PROMETHEUS_PORT: u16 = 1024;`
  - `pub struct MonitorConfig { pub sample_interval_ms: u32, pub sensors_enabled: bool, pub acpi_thermal_fallback: bool, pub fps_enabled: bool, pub prometheus_enabled: bool, pub prometheus_port: u16 }` with `Default` (`1000, true, true, false, false, 9464`) and `pub fn sanitized(&self) -> Self`
  - `AppConfig.monitor: MonitorConfig`

- [ ] **Step 1: Add crates & Windows features to `src-tauri/Cargo.toml` and verify licenses**
  - Add `httparse = "1.10"` and `nvml-wrapper = "0.10"` under `[dependencies]`.
  - Add `"Win32_System_Diagnostics_Etw"`, `"Win32_System_JobObjects"`, `"Win32_System_Performance"` in alphabetical order under `[target.'cfg(windows)'.dependencies].windows.features`.
  - Verify all new transitive licenses via `cargo metadata --manifest-path src-tauri/Cargo.toml --format-version 1` against the `allow` list in `src-tauri/deny.toml` (all must be MIT / Apache-2.0 / BSD / ISC / Zlib / Unicode / MPL-2.0 / CC0 / BSL).

- [ ] **Step 2: Vendor verified Intel `PresentMon-2.4.1-x64.exe`, configure `bundle.resources`, and write `THIRD_PARTY_NOTICES.md`**
  - Copy `PresentMon-2.4.1-x64.exe`, `LICENSE-PresentMon.txt`, and `README.md` from `../hardware-monitoring/src-tauri/vendor/presentmon/` into `src-tauri/vendor/presentmon/` (updating `README.md` branding from Pulse to Caliber).
  - Verify SHA-256 via PowerShell `Get-FileHash -Algorithm SHA256 src-tauri/vendor/presentmon/PresentMon-2.4.1-x64.exe` equals `D74183E7AE630F72CD3690BE0373ECBFDC6CBB86578148AAB8FA2A7166068F34`.
  - Add `"resources"` map under `"bundle"` in `src-tauri/tauri.conf.json` for `vendor/presentmon/PresentMon-2.4.1-x64.exe` and `vendor/presentmon/LICENSE-PresentMon.txt`.
  - Create root `THIRD_PARTY_NOTICES.md` recording Intel PresentMon v2.4.1 (MIT License, upstream URL, SHA-256).
  - Run `pnpm verify:safe-bundle` — Expected: `Safe bundle check passed: zero forbidden kernel drivers found.`

- [ ] **Step 3: Write failing config v4→v5 migration, sanitization, and `proptest` tests in `src-tauri/src/core/config.rs`**
  - Add unit tests:
    - `migrates_v4_config_to_v5_adding_default_monitor_config`: loads a `schemaVersion: 4` fixture (preserving `theme`, `modules`, `power`, `hygiene`), asserts `loaded.notice.is_none()`, `config.schema_version == 5`, and `config.monitor == MonitorConfig::default()` (`fps_enabled == false`, `prometheus_enabled == false`, `prometheus_port == 9464`, `sample_interval_ms == 1000`, `sensors_enabled == true`, `acpi_thermal_fallback == true`).
    - `monitor_config_sanitized_clamps_interval_and_port`: asserts `sample_interval_ms` `0` → `500`, `99_999` → `5_000`, `prometheus_port` `80` → `1024`, `0` → `1024`, `65535` → `65535`.
    - Update existing hardcoded `schema_version` assertion (`assert_eq!(loaded.config.schema_version, 4)` at line 750 → `CONFIG_SCHEMA_VERSION`).
  - Update existing `config.rs` `proptest` strategies (`schema_version_value_strategy` adding `Just(json!(5))` and bumping future range to `6_u32..=100`, `json_config_strategy`, `expected_valid_config_fields`, and `assert_config_sanitized`) to generate/validate `monitor` bounds (`500..=5_000` and `1024..=65535`) alongside a dedicated `MonitorConfig` round-trip property.

- [ ] **Step 4: Run config tests to verify they fail**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml core::config::`
  - Expected: FAIL (compile error: `MonitorConfig` / `config.monitor` undefined).

- [ ] **Step 5: Implement `MonitorConfig` and `v4 -> v5` migration in `src-tauri/src/core/config.rs`**
  - Bump `CONFIG_SCHEMA_VERSION` to `5`, add strictly serde-symmetric `MonitorConfig` (no `#[serde(default)]`) + `sanitized()` + `AppConfig.monitor`, update `sanitize_app_config` to call `config.monitor = config.monitor.sanitized()`, and add the `4 =>` branch in `migrate_value` so `v1..=v4` inject `MonitorConfig::default()` when missing/null and migrate forward cleanly to `v5`.

- [ ] **Step 6: Regenerate IPC bindings for `AppConfig` v5, update frontend config fixtures, and verify pass**
  - Regenerate `bindings.ts` so `AppConfig` includes `monitor: MonitorConfig` and `ts_bindings_are_up_to_date` stays green from Task 1 onward:
    `$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS`
  - Re-export `MonitorConfig` in `src/shared/ipc/index.ts` and update `AppConfig` fixtures (`schemaVersion: 5` + `monitor: { ... }`) in `src/app/AppShell.test.tsx`, `src/app/windows/PaletteShell.test.tsx`, and `src/modules/hygiene/HygieneView.test.tsx`.
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml core::config::; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; pnpm typecheck`
  - Expected: PASS (all config unit & `proptest` cases, IPC drift check, and frontend typecheck green).

- [ ] **Step 7: Commit**
  - Commit `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `src-tauri/vendor/presentmon/`, `THIRD_PARTY_NOTICES.md`, `src-tauri/src/core/config.rs`, `src/shared/ipc/{bindings.ts, index.ts}`, and the 3 updated frontend config test fixtures with `feat(monitor): add config v5, monitor crates, and vendored PresentMon provenance`.

---

### Task 2: Core Self-Footprint Diagnostics (`core/diagnostics.rs`)

**Files:**
- Create: `src-tauri/src/core/diagnostics.rs`
- Modify: `src-tauri/src/core/mod.rs`

**Interfaces:**
- Produces in `src-tauri/src/core/diagnostics.rs`:
  - `pub const RUST_WORKING_SET_BUDGET_BYTES: f64 = 50.0 * 1024.0 * 1024.0;`
  - `pub enum DiagnosticProcessRole { CaliberHost, WebView, PresentMon }`
  - `pub struct DiagnosticProcessEntry { pub pid: u32, pub name: String, pub role: DiagnosticProcessRole, pub memory_bytes: f64, pub cpu_usage_percent: f32 }`
  - `pub struct SelfDiagnosticsSnapshot { pub processes: Vec<DiagnosticProcessEntry>, pub host_memory_bytes: f64, pub webview_memory_bytes: f64, pub child_memory_bytes: f64, pub total_memory_bytes: f64, pub rust_budget_bytes: f64, pub captured_at: String }`
  - `pub fn collect_self_diagnostics() -> SelfDiagnosticsSnapshot`

- [ ] **Step 1: Write failing unit tests in `src-tauri/src/core/diagnostics.rs`**
  - `classifies_caliber_process_tree_roles`: asserts `caliber.exe` → `CaliberHost`, `msedgewebview2.exe` → `WebView`, `PresentMon-2.4.1-x64.exe` → `PresentMon`, `notepad.exe` → excluded.
  - `builds_snapshot_strictly_within_root_process_tree_with_role_totals`: verifies descendant `WebView` & `PresentMon` are included and summed by role (`host_memory_bytes`, `webview_memory_bytes`, `child_memory_bytes`, `total_memory_bytes`), sorted descending by `memory_bytes`, while unrelated `msedgewebview2.exe` / `presentmon.exe` with different parent PIDs are excluded.
  - `handles_cyclic_parent_pid_graphs_without_infinite_loop`: constructs a `pid A -> B -> A` cycle in parent map and asserts `build_self_diagnostics` terminates cleanly and excludes the cycle.

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml core::diagnostics::`
  - Expected: FAIL (`diagnostics` module not implemented).

- [ ] **Step 3: Implement `core/diagnostics.rs` and export in `core/mod.rs`**
  - Use a fresh on-demand `sysinfo::System` refreshing only `ProcessRefreshKind::nothing().with_memory().with_cpu()` in two passes separated by `sysinfo::MINIMUM_CPU_UPDATE_INTERVAL` (~200ms) so `cpu_usage_percent` reflects real live CPU usage (normalized by `logical_cpus.max(1)`, clamped `0.0..=100.0`) with zero persistent background thread or permanent `System::new_all()` memory footprint.
  - Map `root_pid` (`std::process::id()`) unambiguously to `CaliberHost` regardless of dev binary name, classify descendants via `classify_process`, cap visited ancestor chain with `HashSet`, and format `captured_at` as RFC 3339 UTC.

- [ ] **Step 4: Run tests to verify pass**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml core::diagnostics::`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - Commit `src-tauri/src/core/diagnostics.rs` and `src-tauri/src/core/mod.rs` with `feat(core): add on-demand self-footprint process-tree diagnostics`.

---

### Task 3: Win32 Platform Layer — Job Object Containment & Monitor OS Adapters

**Files:**
- Create: `src-tauri/src/core/platform/job_object.rs`
- Create: `src-tauri/src/core/platform/monitor.rs`
- Modify: `src-tauri/src/core/platform/mod.rs`

**Interfaces:**
- Produces in `src-tauri/src/core/platform/job_object.rs`:
  - `pub struct Win32JobObject` (`Send + Sync`, RAII `CloseHandle` on `Drop`)
  - `Win32JobObject::new_kill_on_close() -> Result<Self, AppError>`
  - `Win32JobObject::assign_child(&self, child: &std::process::Child) -> Result<(), AppError>`
- Produces in `src-tauri/src/core/platform/monitor.rs`:
  - `pub const MAX_SHARED_MEMORY_BYTES: usize = 16 * 1024 * 1024;`
  - `pub enum SharedMemoryError { NotFound, AccessDenied, InvalidLayout(String), OsError(String) }`
  - `pub trait SharedMemoryReader: Send + Sync { fn read_bounded(&self, name: &str, header_len: usize, compute_len: &dyn Fn(&[u8]) -> Result<usize, SharedMemoryError>) -> Result<Vec<u8>, SharedMemoryError>; }`
  - `pub struct Win32SharedMemoryReader;`
  - `pub trait CpuFrequencyReader: Send { fn refresh_performance_percent(&mut self) -> Option<f64>; }`
  - `pub struct PdhCpuFrequencyReader` (`PdhCpuFrequencyReader::new() -> Option<Self>`)
  - `pub struct AcpiZoneReading { pub instance_name: String, pub celsius: f32 }`
  - `pub trait AcpiThermalReader: Send { fn read_zones(&mut self) -> Vec<AcpiZoneReading>; }`
  - `pub struct PdhAcpiThermalReader` (`PdhAcpiThermalReader::new() -> Option<Self>`)
  - `pub fn monotonic_tick_count_ms() -> u32`
  - `pub trait EtwSessionController: Send + Sync { fn stop_session(&self, session_name: &str) -> Result<(), AppError>; }`
  - `pub struct Win32EtwSessionController;`

- [ ] **Step 1: Write failing tests for `Win32JobObject` and `core/platform/monitor.rs`**
  - In `job_object.rs`:
    - `dropping_job_object_terminates_assigned_child_process`: spawns a benign sleeping Windows child (`cmd /C ping -n 30 127.0.0.1 >nul` with `CREATE_NO_WINDOW`), assigns it via `job.assign_child(&child)`, drops `job`, and asserts `child.wait()` finishes within `< 2s` without ever calling `child.kill()`.
  - In `monitor.rs`:
    - `read_shared_memory_returns_not_found_for_missing_mapping`: calls `Win32SharedMemoryReader::default().read_bounded("Local\\CaliberNonexistentMappingTest_99999", 16, &|_| Ok(16))` and asserts `Err(SharedMemoryError::NotFound)`.
    - `read_shared_memory_rejects_oversized_length_before_mapping_body`: unit test verifying bounds guard rejects `required_len == 0` and `required_len > MAX_SHARED_MEMORY_BYTES` with `SharedMemoryError::InvalidLayout`.
    - `stop_etw_trace_session_treats_missing_session_as_ok`: calls `Win32EtwSessionController.stop_session("CaliberNonexistentEtwSession_99999")` and asserts `Ok(())` (`ERROR_WMI_INSTANCE_NOT_FOUND` / `ERROR_ACCESS_DENIED` benign handling).
    - `pdh_cpu_frequency_and_tick_count_smoke`: verifies `monotonic_tick_count_ms()` returns non-panicking `u32` and `PdhCpuFrequencyReader::new()` constructs and drops cleanly.

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml core::platform::`
  - Expected: FAIL (modules not created).

- [ ] **Step 3: Implement `core/platform/job_object.rs` and `core/platform/monitor.rs` with `#[allow(unsafe_code)]` scoped strictly inside `core/platform/` and `// SAFETY:` on every `unsafe` block**
  - `job_object.rs`: `CreateJobObjectW` → `SetInformationJobObject(JobObjectExtendedLimitInformation, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)` → `AssignProcessToJobObject(self.handle, HANDLE(child.as_raw_handle()))`; add `// SAFETY:`-documented `unsafe impl Send`/`Sync` for `Win32JobObject`.
  - `monitor.rs`:
    - `Win32SharedMemoryReader`: two-phase `OpenFileMappingW(FILE_MAP_READ)` → map `header_len` → validate via `compute_len` & `header_len..=MAX_SHARED_MEMORY_BYTES` → unmap header → map exact `required_len` → copy to `Vec<u8>` → RAII unmap/close (parsers re-validate header offsets against final copied `Vec<u8>` length against torn reads).
    - `PdhCpuFrequencyReader`: `PdhOpenQueryW` + `PdhAddEnglishCounterW("\\Processor Information(_Total)\\% Processor Performance")` + initial prime + `Drop` cleanup.
    - `PdhAcpiThermalReader`: two-call `PdhExpandWildCardPathW(None, "\\Thermal Zone Information(*)\\Temperature", ...)` (`PDH_MORE_DATA` sizing + multi-SZ decode, capped at 16 instances) → `PdhAddCounterW` → `PDH_FMT_DOUBLE` Kelvin to Celsius (`k - 273.15`) + `Drop` cleanup.
    - `Win32EtwSessionController`: use compiler-aligned `#[repr(C)] struct EventTracePropertiesBuf { props: EVENT_TRACE_PROPERTIES, logger_name: [u16; 128] }` setting `Wnode.BufferSize`, `Wnode.Flags = WNODE_FLAG_TRACED_GUID`, and `LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32`, call `ControlTraceW(CONTROLTRACE_HANDLE::default(), wide_name, &mut buf.props, EVENT_TRACE_CONTROL_STOP)`, and map `ERROR_SUCCESS` / `ERROR_WMI_INSTANCE_NOT_FOUND` (4201) / `ERROR_ACCESS_DENIED` (5) to `Ok(())`.
  - Export modules in `src-tauri/src/core/platform/mod.rs`.

- [ ] **Step 4: Run tests to verify pass**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml core::platform::`
  - Expected: PASS (including live Windows `Win32JobObject` child-termination test).

- [ ] **Step 5: Commit**
  - Commit `src-tauri/src/core/platform/{job_object.rs, monitor.rs, mod.rs}` with `feat(platform): add Win32 Job Object containment and monitor OS adapters`.

---

### Task 4: Monitor Types & Core Hardware Collector (`modules/monitor/{types.rs, collector.rs}`)

**Files:**
- Create: `src-tauri/src/modules/monitor/types.rs`
- Create: `src-tauri/src/modules/monitor/collector.rs`
- Modify: `src-tauri/src/modules/monitor/mod.rs` (expose `pub mod types; pub(crate) mod collector;`)

**Interfaces:**
- Consumes: `core::config::MonitorConfig`, `core::platform::monitor::CpuFrequencyReader`
- Produces in `modules/monitor/types.rs`: all serde-symmetric Specta structs/enums from Spec Section 5.4.1 (`TemperatureSource`, `CpuTelemetry`, `RamTelemetry`, `GpuSource`, `GpuTelemetry`, `SystemHardwareInfo`, `SensorProviderKind`, `SensorStatus`, `FpsProviderKind`, `FpsState`, `FpsSample`, `FpsSnapshot`, `PrometheusStatus`, `MonitorTelemetryTick`, `MonitorSnapshot`).
- Produces in `modules/monitor/collector.rs`:
  - `pub fn effective_cpu_frequency_mhz(base_mhz: u64, performance_percent: Option<f64>) -> u32`
  - `pub struct HardwareCollector` with `new_live()`, `with_readers(...)`, `refresh_tick(&mut self) -> (CpuTelemetry, RamTelemetry, Option<GpuTelemetry>, f64)`, `system_info(&self) -> SystemHardwareInfo`

- [ ] **Step 1: Write failing unit tests in `modules/monitor/collector.rs` and `modules/monitor/types.rs`**
  - `effective_cpu_frequency_scales_turbo_idle_and_falls_back_on_invalid`: tests `(3600, Some(135.0)) -> 4860`, `(3600, Some(50.0)) -> 1800`, `(3600, None) -> 3600`, `(3600, Some(0.0)) -> 3600`, `(3600, Some(f64::NAN)) -> 3600`, `(0, Some(120.0)) -> 0`.
  - `nvml_unit_conversions_handle_zero_and_missing_values`: `nvml_power_watts(Some(115_500)) == Some(115.5)`, `nvml_clock_mhz(Some(0)) == None`.
  - `collector_runs_without_gpu_and_populates_valid_cpu_ram_telemetry`: runs `HardwareCollector` with mock `CpuFrequencyReader` and `None` NVML, asserts `logical_cores > 0`, `ram.total_bytes > 0.0`, `gpu.is_none()`.
  - `monitor_ipc_types_round_trip_serde_json`: serializes and deserializes `MonitorSnapshot` and asserts `camelCase` / `snake_case` tagged variants match Spec Section 5.4.1.

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml modules::monitor::`
  - Expected: FAIL.

- [ ] **Step 3: Implement `modules/monitor/types.rs` and `modules/monitor/collector.rs`**
  - Ensure zero `u64`/`i64` fields in any `#[derive(Type)]` struct (use `f64` for bytes/timestamps/uptime, `u32`/`u16`/`f32` for bounded metrics).
  - Initialize `sysinfo::System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()).with_memory(MemoryRefreshKind::everything()))` (never scanning processes).
  - Initialize `nvml_wrapper::Nvml::init().ok()` lazily in `HardwareCollector::new_live()` so disabled Monitor holds zero NVML handles.

- [ ] **Step 4: Run tests to verify pass**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml modules::monitor::`
  - Expected: PASS.

- [ ] **Step 5: Commit**
  - Commit `src-tauri/src/modules/monitor/{types.rs, collector.rs, mod.rs}` with `feat(monitor): add Specta telemetry types and CPU/RAM/NVML collector`.

---

### Task 5: Read-Only Sensor Chain — HWiNFO64 SHM & Filtered ACPI Fallback (`modules/monitor/sensors.rs`)

**Files:**
- Create: `src-tauri/src/modules/monitor/sensors.rs`
- Modify: `src-tauri/src/modules/monitor/mod.rs` (add `pub(crate) mod sensors;`)

**Interfaces:**
- Consumes: `core::platform::monitor::{SharedMemoryReader, SharedMemoryError, AcpiThermalReader, AcpiZoneReading}`, `modules/monitor/types::{CpuTelemetry, GpuSource, GpuTelemetry, SensorProviderKind, SensorStatus, TemperatureSource}`
- Produces in `modules/monitor/sensors.rs`:
  - `pub struct SensorReadingBundle { pub cpu_temperature_c: Option<f32>, pub cpu_temperature_source: TemperatureSource, pub cpu_core_temperatures_c: Vec<f32>, pub cpu_power_watts: Option<f32>, pub gpu_name: Option<String>, pub gpu_temperature_c: Option<f32>, pub gpu_hotspot_c: Option<f32>, pub gpu_power_watts: Option<f32>, pub gpu_fan_percent: Option<f32>, pub gpu_core_clock_mhz: Option<u32>, pub gpu_memory_clock_mhz: Option<u32>, pub gpu_usage_percent: Option<f32> }`
  - `pub fn parse_hwinfo_memory(bytes: &[u8]) -> Result<SensorReadingBundle, HwinfoParseError>`
  - `pub struct AcpiThermalFilter` (`pub fn evaluate(&mut self, readings: &[AcpiZoneReading], cpu_usage_percent: f32) -> Option<f32>`)
  - `pub struct SensorChain` (`new_live()`, `with_readers(...)`, `poll(&mut self, sensors_enabled: bool, acpi_fallback_enabled: bool, cpu_usage_percent: f32) -> (Option<SensorReadingBundle>, SensorStatus)`)
  - `pub fn apply_sensor_bundle(cpu: &mut CpuTelemetry, gpu: &mut Option<GpuTelemetry>, bundle: &SensorReadingBundle)`

- [ ] **Step 1: Write failing unit & `proptest` tests in `modules/monitor/sensors.rs`**
  - Port Pulse's HWiNFO64 sensor parsing & selection tests (`hwinfo_sensors.rs`): valid `HWiS` (`0x53695748`) binary buffer with CPU package temp (`Tctl/Tdie`, `CPU Package`), per-core temps, CPU package power, GPU temp/hotspot/power/clocks/fan; rejected invalid signature, truncated buffer, overflowed section offsets; `Global\HWiNFO_SENS_SM2` fallback to `Local\HWiNFO_SENS_SM2` on `NotFound`.
  - **Review Focus #2 tests (`AcpiThermalFilter`):**
    - `acpi_filter_accepts_plausible_laptop_zone_and_prefers_cpu_tz0`: prefers `TZ0` / `CPU` over generic zone when both are plausible (`48.5°C` vs `42.0°C`).
    - `acpi_filter_rejects_classic_desktop_bios_stub_values`: rejects `27.85°C` (`301.0 K`), `26.85°C` (`300.0 K`), `25.85°C` (`299.0 K`), `< 20.0°C`, `> 115.0°C`, `NaN`/`Infinity`.
    - `acpi_filter_suppresses_frozen_zone_after_30_samples_with_cpu_load_swing`: feeds 30 identical `42.0°C` samples while CPU load alternates `5%` and `40%`, asserts sample 30+ returns `None`; contrasts with a real sensor varying `42.0°C -> 45.2°C` which remains accepted.
    - `apply_sensor_bundle_creates_hwinfo_only_gpu_when_nvml_absent`: verifies non-NVIDIA users with HWiNFO64 GPU readings receive `Some(GpuTelemetry { source: GpuSource::HwinfoOnly, .. })`.
  - **Review Focus #1 `proptest`:** `proptest_parse_hwinfo_memory_never_panics_on_arbitrary_bytes` over `prop::collection::vec(any::<u8>(), 0..4096)`.

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml modules::monitor::sensors::`
  - Expected: FAIL.

- [ ] **Step 3: Implement `modules/monitor/sensors.rs`**
  - Port Pulse's vetted HWiNFO64 SHM binary header/sensor/reading parser & matching heuristics into pure safe Rust (zero `unsafe`).
  - Implement `AcpiThermalFilter` and `SensorChain` with exact `SensorStatus` precedence from Spec Section 5.4.3.

- [ ] **Step 4: Run tests to verify pass**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml modules::monitor::sensors::`
  - Expected: PASS (all unit + `proptest` cases green).

- [ ] **Step 5: Commit**
  - Commit `src-tauri/src/modules/monitor/{sensors.rs, mod.rs}` with `feat(monitor): port HWiNFO64 shared-memory parser and add filtered ACPI fallback`.

---

### Task 6: Native Rust FPS Engine — RTSS SHM + PresentMon CSV Pipe & Job Object (`modules/monitor/fps/`)

**Files:**
- Create: `src-tauri/src/modules/monitor/fps/rtss.rs`
- Create: `src-tauri/src/modules/monitor/fps/presentmon.rs`
- Create: `src-tauri/src/modules/monitor/fps/mod.rs`
- Modify: `src-tauri/src/modules/monitor/mod.rs` (add `pub(crate) mod fps;`)

**Interfaces:**
- Consumes: `core::platform::{job_object::Win32JobObject, monitor::{SharedMemoryReader, EtwSessionController, monotonic_tick_count_ms}}`, `core::stoppable_thread::{StopSignal, StoppableThread}`, `modules/monitor/types::{FpsProviderKind, FpsSample, FpsSnapshot, FpsState}`
- Produces in `modules/monitor/fps/`:
  - `rtss::parse_rtss_memory(memory: &[u8], timestamp_ms: f64, current_tick: u32) -> RtssReadResult`
  - `presentmon::{find_presentmon_candidates, parse_csv_row, aggregate_frame_window, classify_stderr_line, PRESENTMON_SESSION_NAME, NO_GAME_IDLE_TIMEOUT}`
  - `FpsEngine` with `new()`, `set_resource_dir(&self, dir: Option<PathBuf>)`, `start(&self, on_update: Arc<dyn Fn(FpsSnapshot) + Send + Sync>) -> Result<(), AppError>`, `stop(&self)`, `resume(&self) -> Result<FpsSnapshot, AppError>`, `snapshot(&self) -> FpsSnapshot`, `is_running(&self) -> bool`

- [ ] **Step 1: Write failing unit & `proptest` tests in `fps/rtss.rs`, `fps/presentmon.rs`, and `fps/mod.rs`**
  - In `fps/rtss.rs` (porting Pulse's `RtssSharedMemoryReaderTests.cs` + Review Focus #1):
    - `parses_valid_v2_rtss_mapping_and_prefers_foreground_pid`
    - `handles_32bit_tick_count_wraparound_without_false_staleness`: tests `time0 = u32::MAX - 500`, `time1 = 200`, `current_tick = 400` → valid sample; `current_tick = 3_000` → stale (`NoGame`).
    - `excludes_caliber_browsers_and_system_compositors`: verifies `Caliber.exe`, `msedgewebview2.exe`, `dwm.exe`, `chrome.exe` are filtered out.
    - `rejects_invalid_signature_version_and_overflowing_array`
    - `proptest_parse_rtss_memory_never_panics_on_arbitrary_bytes` over `0..4096` random bytes.
  - In `fps/presentmon.rs`:
    - `candidate_order_prioritizes_env_override_then_bundled_then_sibling_then_installed`
    - `parses_presentmon_csv_headers_across_column_variants_and_filters_excluded_apps`
    - `aggregates_most_active_process_avg_and_low_percentiles`
    - `classifies_stderr_access_denied_as_permission_required_and_session_conflict_as_error`
    - `proptest_aggregate_frame_window_preserves_monotonic_percentile_ordering`: for arbitrary `1..200` positive finite frame times (`0.5..=200.0` ms), asserts `fps_01_percent_low <= fps_1_percent_low <= fps` (within 0.15 rounding tolerance) and all outputs finite.
  - In `fps/mod.rs` (Review Focus #3):
    - `prefers_rtss_over_presentmon_and_falls_back_when_rtss_disappears`: mocked `SharedMemoryReader` transitions from valid RTSS to `NotFound` and asserts provider switches cleanly.
    - `graceful_stop_invokes_etw_stop_session_for_caliber_fps`: mocked `EtwSessionController` records `stop_session("CaliberFPS")` on both `StopSignal` and 120s idle pause transition (`FpsState::IdlePaused { idle_seconds: 120 }`).

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml modules::monitor::fps::`
  - Expected: FAIL.

- [ ] **Step 3: Implement `fps/rtss.rs`, `fps/presentmon.rs`, and `fps/mod.rs`**
  - `rtss.rs`: exact `RTSSSharedMemoryV2` offsets (`0x52545353`, `version >> 16 == 2`, `LastForegroundProcessId` at 68 for `>= 0x00020010`, entry offsets `0/4/268/272/276/280/5024/9176/9180`), `Caliber.exe` in excluded set, re-validates all bounds against `memory.len()`.
  - `presentmon.rs`: strip `\\?\` verbatim prefix via `core::platform::strip_verbatim_prefix` on resolved candidate paths; spawn `PresentMon` with `--output_stdout --no_console_stats --stop_existing_session --session_name CaliberFPS` (`CREATE_NO_WINDOW`), attach immediately to `Win32JobObject::new_kill_on_close()` (kill & reap immediately if assign fails); spawn lightweight `caliber-presentmon-stdout` and `caliber-presentmon-stderr` reader threads forwarding lines over `mpsc::channel` so the coordinator polls `rx.recv_timeout(50ms)` (never deadlocking on Windows blocking pipe `read_line`, normalizing `Application` quotes/paths, rejecting non-finite/`<= 0` frame times, capping flush buffer at `10_000` rows, reverting `Running` → `WaitingForGame` after `3s` of no valid game rows, and firing the exact 120s no-game idle auto-stop even when zero rows arrive); run graceful stop sequence (`stop_session("CaliberFPS")` → 150ms `try_wait` poll → drop `Win32JobObject` + `wait()` + join stdout/stderr reader threads → defensive `stop_session` if hard-killed), enforce `2s -> 15s` exponential backoff, and re-check RTSS on `resume()` or before respawning PresentMon.
  - `mod.rs`: `StoppableThread` (`caliber-monitor-fps`) coordinating RTSS first → PresentMon fallback, zero threads/processes when disabled.

- [ ] **Step 4: Run tests to verify pass**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml modules::monitor::fps::`
  - Expected: PASS (all unit + `proptest` cases green).

- [ ] **Step 5: Commit**
  - Commit `src-tauri/src/modules/monitor/fps/` and `src-tauri/src/modules/monitor/mod.rs` with `feat(monitor): implement native Rust RTSS and PresentMon FPS engine with Job Object containment`.

---

### Task 7: Localhost Prometheus Exporter, `MonitorModule` Lifecycle, `AppRuntime`, & `tauri-specta` IPC

**Files:**
- Create: `src-tauri/src/modules/monitor/prometheus.rs`
- Modify: `src-tauri/src/modules/monitor/mod.rs`
- Modify: `src-tauri/src/core/event_bus.rs`
- Modify: `src-tauri/src/modules/mod.rs`
- Modify: `src-tauri/src/runtime/state.rs`
- Modify: `src-tauri/src/runtime/windows.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/src/ipc/commands.rs`, `src-tauri/src/ipc/events.rs`, `src-tauri/src/ipc/mod.rs`
- Regenerate: `src/shared/ipc/bindings.ts`; Modify: `src/shared/ipc/index.ts`

**Interfaces:**
- Produces in `modules/monitor/prometheus.rs`:
  - `PrometheusCache` (`update_telemetry`, `update_fps`, `fresh_at`)
  - `PrometheusServer` (`start(port: u16, cache: Arc<PrometheusCache>) -> Result<Self, AppError>`, `stop(&self)`, `status(&self) -> PrometheusStatus`)
  - `render_prometheus_metrics(tick: &MonitorTelemetryTick, fps: Option<&FpsSample>) -> String` (`caliber_*` gauges)
- Produces in `modules/monitor/mod.rs`:
  - `MonitorModule::with_config(config: MonitorConfig) -> Self`
  - `set_resource_dir(&self, dir: Option<PathBuf>)`, `set_ui_consumers_visible(&self, visible: bool)`
  - `cached_tick(&self) -> Option<MonitorTelemetryTick>`, `cached_fps(&self) -> FpsSnapshot`
  - `snapshot(&self) -> Result<MonitorSnapshot, AppError>`
  - `update_config(&self, config: MonitorConfig) -> Result<(), AppError>` *(stores config when disabled without spawning workers; live-reconfigures when active)*
  - `set_fps_tracking(&self, enabled: bool) -> Result<FpsSnapshot, AppError>` *(returns `ModuleDisabled` when disabled)*
  - `resume_fps_tracking(&self) -> Result<FpsSnapshot, AppError>` *(returns `ModuleDisabled` when disabled)*
- Produces in `ipc/commands.rs` & `ipc/events.rs` (zero parameter named `options`):
  - Commands: `get_monitor_snapshot()`, `update_monitor_config(monitor_config: MonitorConfig)`, `set_fps_tracking(enabled: bool)`, `resume_fps_tracking()`, `get_self_diagnostics()`
  - Events: `MonitorTelemetryEvent { tick: MonitorTelemetryTick }`, `MonitorFpsEvent { fps: FpsSnapshot }`

- [ ] **Step 1: Write failing tests for Prometheus exporter, `MonitorModule` lifecycle/health, and `AppRuntime` persistence**
  - In `modules/monitor/prometheus.rs`:
    - `rejects_non_loopback_bind_address`: asserts `start_on(cache, "0.0.0.0:0")` fails with `InvalidInput`.
    - `serves_caliber_metrics_on_get_and_empty_body_on_head_and_rejects_bad_requests`: binds ephemeral `127.0.0.1:0`, checks `GET /metrics` → `200` containing `caliber_cpu_usage_ratio`, `caliber_ram_used_bytes`, `caliber_fps_current` (when FPS active), `HEAD /metrics` → `200` empty body, `GET /other` → `404`, `POST /metrics` → `405`, chunked/malformed request → `400`, stale snapshot → `503`.
  - In `modules/monitor/mod.rs` & `runtime/state.rs` (Review Focus #4 & Spec 5.4.8):
    - `monitor_health_stays_running_when_hwinfo_offline_and_degrades_on_active_feature_fault`: asserts `SensorStatus::Degraded` + `gpu: None` → `ModuleHealth::Running`; `PrometheusStatus::Error` or `FpsState::PermissionRequired` or `SensorStatus::Error` → `ModuleHealth::Degraded`.
    - `disabled_monitor_holds_zero_workers_and_allows_config_persistence_without_starting`: disables Monitor, calls `runtime.persist_monitor_config(...)` enabling FPS & Prometheus, asserts config persists to `v5`, `has_active_workers() == false`, and `set_fps_tracking` / `resume_fps_tracking` / `snapshot` return `ErrorCode::ModuleDisabled`.
    - `persist_monitor_config_does_not_mutate_module_when_disk_write_fails`: replaces `config.json` with a directory, verifies `ErrorCode::ConfigIo` leaves `MonitorModule` config and running workers unchanged.
    - `monitor_stop_joins_all_workers_cleanly`: starts Monitor with Prometheus enabled on ephemeral port, calls `stop()`, asserts `has_active_workers() == false`.

- [ ] **Step 2: Run tests to verify they fail**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml modules::monitor::`
  - Expected: FAIL.

- [ ] **Step 3: Implement `prometheus.rs`, full `MonitorModule`, `EventBus`, `AppRuntime`, `runtime/windows.rs`, `lib.rs`, and `ipc/`**
  - `prometheus.rs`: adapt Pulse's strict HTTP/1.1 parser (`httparse`, 8 KB buffer, explicit `stream.set_nonblocking(false)` on accepted Windows sockets, 2s overall read/write deadlines stepped in `200ms` socket timeout slices checking `stop_signal.is_stopped()`, allowing `GET` and `HEAD` with `Allow: GET, HEAD` on `405` and returning `Content-Length: <get_body.len()>` with empty body on `HEAD /metrics`, rejecting `GET`/`HEAD` with `Content-Length > 0` as `400`) with `StoppableThread` and `caliber_*` gauges.
  - `modules/monitor/mod.rs` & `runtime/state.rs`: mirror `PowerModule::update_smart_idle_with_persist` for both `persist_monitor_config` (`update_config_with_persist`) and `set_fps_tracking` (`set_fps_tracking_with_persist`) so disk writes precede live worker changes under `config_write_lock -> config_update_lock -> op_gate.read()`, while `stop()` acquires `op_gate.write()` only (never `config_update_lock`) and worker callbacks never acquire `op_gate`. Sampler `StoppableThread` sleeps `sample_interval_ms` when `ui_consumers_visible || prometheus_enabled`, `5000ms` tray-idle backoff with immediate wake Condvar when a window shows/restores or `snapshot()` is called, and emits `ModuleHealthChanged` only on transitions.
  - `runtime/windows.rs`: add single authoritative `sync_monitor_visibility(app)` checking `w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)` for both `main` and `mini`; call it from `show_and_focus_main`, `navigate_main_view`, `hide_window`, `toggle_window`, `WindowEvent::CloseRequested`, and `WindowEvent::Resized` (covers taskbar/titlebar minimize & restore).
  - `lib.rs`: pass `app.path().resource_dir().ok()` to `runtime.monitor().set_resource_dir(...)` and invoke `sync_monitor_visibility(&handle)` after initial `start_minimized` handling; in EventBus bridge, handle `CoreEvent::MonitorTelemetryUpdated` and `CoreEvent::MonitorFpsUpdated` by emitting `MonitorTelemetryEvent` / `MonitorFpsEvent` **strictly to visible, non-minimized windows** (`main` / `mini`) via `emit_to`, plus resync on `RecvError::Lagged`.
  - Register all 5 new commands and 2 new events in `ipc/mod.rs` and regenerate bindings:
    `$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS`
  - Export all new Monitor & Self-Footprint Diagnostics IPC types in `src/shared/ipc/index.ts` and verify `pnpm typecheck` passes cleanly.

- [ ] **Step 4: Run Rust backend test suite to verify pass**
  - Run: `cargo test --manifest-path src-tauri/Cargo.toml`
  - Expected: PASS (all backend unit/integration/`proptest` tests + `ts_bindings_are_up_to_date` green).

- [ ] **Step 5: Commit**
  - Commit all backend, IPC, and generated `src/shared/ipc/{bindings.ts, index.ts}` changes with `feat(monitor): add Prometheus exporter, MonitorModule lifecycle, runtime bridge, and IPC bindings`.

---

### Task 8: Monitor Frontend State, Formatting, & Swiss Precision Foundry `MonitorView` (`src/modules/monitor/`)

**Pre-requisite before editing UI:** Read `C:\Users\Huy Gia\.agents\skills\impeccable\reference\craft-floor.md`!

**Files:**
- Modify: `src/shared/ui/tokens.css` (add `@container workspace` Monitor grid utilities & progressive `@supports (position-area: block-start)` toggletip positioning rules — keeping `:root` and `@starting-style` top-level)
- Create: `src/modules/monitor/monitorFormatting.ts`
- Create: `src/modules/monitor/monitorFormatting.test.ts`
- Create: `src/modules/monitor/useMonitorState.ts`
- Create: `src/modules/monitor/components/TelemetrySparkline.tsx`
- Create: `src/modules/monitor/components/CoreUsageStrip.tsx`
- Create: `src/modules/monitor/components/FpsStrip.tsx`
- Create: `src/modules/monitor/components/HardwareFooter.tsx`
- Modify: `src/modules/monitor/MonitorView.tsx`
- Create: `src/modules/monitor/MonitorView.test.tsx`
- Modify: `src/app/AppShell.tsx` (pass `config.monitor`, `onOpenMini`, and `onOpenSettings` to `MonitorView` so Task 8 builds cleanly)
- Modify: `src/app/AppShell.test.tsx` (add `getMonitorSnapshot`, `updateMonitorConfig`, `setFpsTracking`, `resumeFpsTracking`, `monitorTelemetryEvent`, `monitorFpsEvent` to hoisted mocks so `AppShell` default Monitor tab tests pass)

**Interfaces:**
- Consumes: `commands.{getMonitorSnapshot, updateMonitorConfig, setFpsTracking, resumeFpsTracking, toggleWindow}`, `events.{monitorTelemetryEvent, monitorFpsEvent}`, `shared/ui/{ModuleHeader, ModuleStateView, SegmentedControl, Switch, StatusDot, ErrorBanner}`
- Produces:
  - `MonitorViewProps`: `{ status: ModuleStatus; config: MonitorConfig; onEnable: () => void; onOpenMini: () => void; onOpenSettings: () => void }`
  - Pure formatters in `monitorFormatting.ts`: `formatPercent`, `formatFrequencyGhz`, `formatBytesGb`, `formatTemperature`, `formatWatts`, `formatClockMhz`, `formatFps`, `formatFrameTimeMs`, `formatUptime`

- [ ] **Step 1: Read `C:\Users\Huy Gia\.agents\skills\impeccable\reference\craft-floor.md` and write failing formatter & `MonitorView` tests**
  - In `monitorFormatting.test.ts`:
    - Unit tests for exact formatting (`4650` MHz → `"4.65 GHz"`, `15_032_385_536` → `"14.0 GB"`, `None`/`NaN`/`Infinity` → `"—"`, `90_061`s → `"1d 1h 1m"`).
    - `fast-check` property tests verifying every formatter never returns `"NaN"` or `"Infinity"` for any arbitrary finite or non-finite number.
  - In `MonitorView.test.tsx` (Review Focus #5):
    - `renders_all_five_states_disabled_loading_ready_degraded_and_error`: tests Zero-Cost disabled well with Enable CTA, layout-matching shimmer skeleton (no spinners), live CPU/RAM/GPU + sparkline `role="img"` summary + `<meter>` elements, degraded missing-GPU inline state, and structured `ErrorCode` alert.
    - `does_not_duplicate_degraded_banner_when_module_health_is_degraded`: when `status.health.state === "degraded"` AND `sensorStatus.state === "degraded"`, asserts only one degraded alert banner renders.
    - `displays_acpi_approximate_badge_and_accessible_toggletip_without_win32_jargon`: verifies `ACPI` badge + native `[popover="auto"]` toggletip button (`popoverTarget`), and asserts rendered copy contains none of `PDH`, `SHM`, `OpenFileMappingW`, `ETW`, `Job Object`.
    - `pause_button_freezes_live_ticks_without_setting_aria_pressed_and_resets_on_disable`: clicks `"Pause"` (verifies label swaps to `"Resume"` with no `aria-pressed` attribute per Modern Web Guidance, ignores incoming ticks while paused), then flips `status` to `disabled` and verifies cached snapshot clears cleanly.
    - `toggles_fps_tracking_resumes_from_idle_paused_and_updates_sample_interval`: verifies IPC calls to `setFpsTracking`, `resumeFpsTracking`, and `updateMonitorConfig`.

- [ ] **Step 2: Run frontend tests to verify they fail**
  - Run: `pnpm test src/modules/monitor`
  - Expected: FAIL.

- [ ] **Step 3: Implement `monitorFormatting.ts`, `useMonitorState.ts`, sub-components, `MonitorView.tsx`, and `@container workspace` CSS rules**
  - **Container-query responsive layout (`tokens.css`):** Define `.caliber-monitor-grid` defaulting to 1 column and switching to `grid-template-columns: repeat(3, minmax(0, 1fr))` inside `@container workspace (min-width: 740px)` (with `@supports not (container-type: inline-size)` media-query fallback), plus `.caliber-toggletip-popover` using `@supports (position-area: block-start)` progressive anchor positioning.
  - **Operate-mode instrument craft:**
    - Single flat elevation (`--surface-raised` + 1px `--border-subtle`), zero nested bordered cards (GPU-absent state renders calm inline text directly inside the GPU surface), zero eyebrow kickers, `tabular-nums` on every changing metric.
    - `<h1>` in `ModuleHeader`, `<h2>` on instrument panels (`CPU`, `Memory`, `GPU`, `FPS Tracking`, `System & Exporter`).
    - Layout-matching `MonitorSkeleton` during active initial hydration; protect `useMonitorState.ts` against stale async hydration races (`seqRef` + `mountedRef`) and reset snapshot/history/paused cleanly when disabled; handle `GpuTelemetry` with `usagePercent == null` (`HwinfoOnly`) gracefully without pushing `NaN` into sparkline history.
    - Keep `aria-live="off"` on 1Hz counters; use a single polite status indicator only for discrete state feedback (e.g., `"Metrics URL copied"`).
    - `TelemetrySparkline`: crisp 60-point polyline + subtle oklab gradient fill using `--signal-info` (shifting to `--signal-warn` >= 80% and `--signal-danger` >= 92%, honoring `DESIGN.md`'s Action-Only Accent Rule), `role="img"`, concise `aria-label` summarizing current/peak, zero layout thrash.
    - `CoreUsageStrip`: compositor-only `transform: scaleY(...)` bars (`--duration-fast`, `--ease-snappy`, disabled under `prefers-reduced-motion`), single accessible summary `aria-label`.
    - `FpsStrip`: `Switch` (`Off · Zero Cost`), provider badge (`RTSS` / `PresentMon`), live game chip + `FPS` / `Frame Time` / `1% Low` / `0.1% Low`, `IdlePaused` Resume button, plain-English `PermissionRequired` guidance.
    - `HardwareFooter`: grouped `divide-y` hairline list with system identity row + Prometheus Exporter status/Copy URL/Configure row.
    - Pause/Live stream freeze button in header (`"Pause"` / `"Resume"`, `min-h-6 min-w-6`, no `aria-pressed`; clicking `"Resume"` re-hydrates immediately via `getMonitorSnapshot()`).

- [ ] **Step 4: Run tests, typecheck, and lint to verify pass**
  - Run: `pnpm test src/modules/monitor src/app/AppShell.test.tsx; pnpm typecheck; pnpm lint`
  - Expected: PASS (zero errors, zero warnings).

- [ ] **Step 5: Commit**
  - Commit `src/modules/monitor/`, `src/shared/ui/tokens.css`, and `src/app/{AppShell.tsx, AppShell.test.tsx}` with `feat(monitor): build Swiss Precision Foundry MonitorView with live sparklines and FPS strip`.

---

### Task 9: Live `MiniShell`, `SettingsView` (Monitor/Exporter + Self-Footprint Diagnostics), & Command Palette

**Files:**
- Modify: `src/app/windows/MiniShell.tsx`
- Create: `src/app/windows/MiniShell.test.tsx`
- Modify: `src/app/views/SettingsView.tsx`
- Modify: `src/app/palette/commandParser.ts`
- Modify: `src/app/palette/commandParser.test.ts`
- Modify: `src/app/windows/PaletteShell.tsx`
- Modify: `src/app/AppShell.tsx` (wire `onUpdateMonitorConfig` into `SettingsView`)
- Modify: `src/app/AppShell.test.tsx`, `src/app/windows/PaletteShell.test.tsx`

**Interfaces:**
- Consumes: `commands.{getMonitorSnapshot, updateMonitorConfig, setFpsTracking, getSelfDiagnostics}`, `events.{monitorTelemetryEvent, monitorFpsEvent, moduleHealthEvent, configUpdatedEvent}`, `MonitorViewProps`
- Produces:
  - Live `MiniShell` pill (`CPU`, `GPU`, `RAM`, `FPS`, live `StatusDot`, no `M3 Telemetry` placeholder)
  - `SettingsView` sections: **Monitor & Exporter** (`sensorsEnabled`, `acpiThermalFallback`, `fpsEnabled`, `prometheusEnabled`, `prometheusPort` `1024..=65535`) and **Self-Footprint Diagnostics** (on-demand Refresh, `<meter>` for Rust working set vs 50 MB budget)
  - `PaletteAction` additions: `{ type: "fps_toggle"; enabled: boolean }` and `{ type: "prometheus_toggle"; enabled: boolean }` (`fps on`, `fps off`, `metrics on`, `metrics off`)

- [ ] **Step 1: Write failing tests in `MiniShell.test.tsx`, `PaletteShell.test.tsx`, and `AppShell.test.tsx`**
  - In `MiniShell.test.tsx`:
    - `hydrates_and_updates_live_cpu_gpu_ram_fps_metrics`: mocks `getAppBootstrap` + `getMonitorSnapshot`, fires `monitorTelemetryEvent` and `monitorFpsEvent`, asserts live `tabular-nums` values update and `"M3 Telemetry"` placeholder is gone.
    - `shows_disabled_status_when_monitor_module_is_disabled`: verifies `StatusDot` reflects disabled state and slots render `"—"`.
  - In `PaletteShell.test.tsx` & `commandParser.test.ts`:
    - Update existing `PaletteContextState` fixtures in `commandParser.test.ts` to include `monitorEnabled`, `fpsEnabled`, and `prometheusEnabled`.
    - `builds_fps_and_metrics_commands_when_monitor_enabled_and_enable_prompt_when_disabled`: asserts `fps on`, `fps off`, `metrics on`, `metrics off` all match when `monitorEnabled: true` (with the already-active state marked `disabled: true` / status badge, matching `PowerPlan`), and `"Enable Monitor module"` matches `"fps on"` / `"metrics on"` when `monitorEnabled: false`.
  - In `AppShell.test.tsx`:
    - Add `getSelfDiagnostics` to hoisted mocks and add `renders_settings_monitor_exporter_and_loads_self_diagnostics_on_demand`: navigates to Settings, verifies Monitor & Exporter controls work even when Monitor is disabled, validates invalid port (`80` → `aria-invalid="true"` + descriptive error after interaction), clicks Diagnostics Refresh and verifies `getSelfDiagnostics` breakdown renders host MB / 50 MB budget / WebView2 MB / total MB.

- [ ] **Step 2: Run frontend tests to verify they fail**
  - Run: `pnpm test src/app`
  - Expected: FAIL.

- [ ] **Step 3: Implement `MiniShell.tsx`, `SettingsView.tsx`, `commandParser.ts`, `PaletteShell.tsx`, and `AppShell.tsx`**
  - `MiniShell.tsx`: hydrate via `getAppBootstrap` + `getMonitorSnapshot`, subscribe to `monitorTelemetryEvent`, `monitorFpsEvent`, `moduleHealthEvent`, `configUpdatedEvent`; handle `gpu.usagePercent == null` cleanly; keep `aria-live="off"` on live pill slots, `min-h-6 min-w-6` on hide button, crisp `560×64` truncation safety.
  - `SettingsView.tsx` & `AppShell.tsx`: update `MODULE_META.monitor.description` (no `.NET sidecar`); pass `onUpdateMonitorConfig` from `AppShell` (updating `bootstrap.config` and surfacing `AppError` cleanly) to **Monitor & Exporter** grouped hairline list (explicit `<label htmlFor>` + `aria-describedby` + validation after interaction on Prometheus port `1024..=65535`, clear `127.0.0.1` localhost-only notice) and add **Self-Footprint Diagnostics** grouped hairline list (on-demand Refresh button calling `commands.getSelfDiagnostics()`, `<meter>` for Caliber host memory vs 50 MB budget, per-role breakdown table with `<th scope="col">`).
  - `commandParser.ts` + `PaletteShell.tsx`: add `"Monitor"` to `PaletteCommandItem.group` and `"monitor"` (`Activity` icon) to `PaletteIconKind`; emit both `fps on`/`fps off` and `metrics on`/`metrics off` when `monitorEnabled` (marking current no-op state `disabled: true`), wire `monitorEnabled` + `fpsEnabled` + `prometheusEnabled` into `PaletteContextState`, and execute `fps_toggle` (`setFpsTracking`) and `prometheus_toggle` (`updateMonitorConfig`) inside `PaletteShell`.

- [ ] **Step 4: Run Impeccable mechanical design detector and frontend gates**
  - Run: `& 'C:\Users\Huy Gia\.agents\skills\impeccable\scripts\impeccable.cmd' detect --json --changed` (fix any genuine craft/token/a11y violations found).
  - Run: `pnpm typecheck; pnpm lint; pnpm test; pnpm build`
  - Expected: PASS (all frontend tests green, zero lint warnings, clean production bundle).

- [ ] **Step 5: Commit**
  - Commit `src/app/` changes with `feat(shell): wire live MiniShell, Monitor Settings, Self-Footprint Diagnostics, and Palette FPS/Metrics commands`.

---

### Task 10: Documentation Sync, Full 9-Gate Sequential Verification, & Live Windows Smoke Test

**Files:**
- Modify: `docs/ARCHITECTURE.md`
- Modify: `docs/ENGINEERING_RULES.md`
- Modify: `AGENTS.md`

- [ ] **Step 1: Update architectural documentation to reflect native Rust Monitor & zero `.NET`**
  - `docs/ARCHITECTURE.md`: update Mermaid diagram, Target Repository Layout, Section 5 (`Process Containment`), and Section 7 (`Selective Porting Strategy`) to reflect native Rust `modules/monitor/` + `core/diagnostics.rs` + `core/platform/job_object.rs` + `vendor/presentmon/` (removing `src-tauri/sidecar/` and `.NET` references).
  - `docs/ENGINEERING_RULES.md`: remove `dotnet test` from Sections 3–4 and note `PresentMon` MIT vendored resource & native Rust FPS contract tests.
  - `AGENTS.md`: update `Repository Stage` to `Milestone 3 Complete (v1.0 Core Modules Ready)` and remove `.NET` sidecar row from Ownership table.

- [ ] **Step 2: Run all 9 automated quality gates sequentially (PowerShell 5.1)**
  1. `pnpm typecheck`
  2. `pnpm lint`
  3. `pnpm test`
  4. `pnpm build`
  5. `pnpm verify:safe-bundle`
  6. `cargo fmt --manifest-path src-tauri/Cargo.toml --check`
  7. `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
  8. `cargo test --manifest-path src-tauri/Cargo.toml` *(includes `ts_bindings_are_up_to_date`)*
  9. `cargo build --manifest-path src-tauri/Cargo.toml`
  - Also re-verify crate licenses via `cargo metadata` against `src-tauri/deny.toml`.
  - Expected: ALL 9 gates PASS with zero warnings.

- [ ] **Step 3: Live Windows desktop smoke test (`pnpm tauri dev`)**
  - Verify live CPU/RAM/GPU metrics + sparklines + Pause/Live toggle at both `720px` and `1040×640` in Dark & Light themes.
  - Verify Mini Mode (`Alt+Space` → `mini` or button) renders live CPU/GPU/RAM/FPS values smoothly.
  - Verify FPS Tracking toggle (`RTSS` or `PresentMon` fallback) and confirm zero `PresentMon` orphan process remains after disabling FPS, disabling Monitor, or quitting Caliber.
  - Verify Prometheus exporter toggle serves `http://127.0.0.1:9464/metrics` (`caliber_*` gauges) and stops listening immediately when toggled off or when Monitor is disabled.
  - Verify Settings → Self-Footprint Diagnostics lists Caliber host, WebView2, and total working set cleanly.
  - Verify `AuditLog` records `monitor` config / FPS toggles cleanly.

- [ ] **Step 4: Final Commit**
  - Commit doc updates with `docs: record Milestone 3 native Rust monitor completion`.
