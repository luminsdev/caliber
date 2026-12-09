# Milestone 3 — Hardware & FPS Monitor (`monitor`) Design Specification

- **Date:** 2026-12-09
- **Status:** Approved
- **Module Scope:** `monitor` + `core` (`src-tauri/src/core/diagnostics.rs`, `src-tauri/src/core/config.rs`, `src-tauri/src/core/event_bus.rs`, `src-tauri/src/core/platform/job_object.rs`, `src-tauri/src/core/platform/monitor.rs`, `src-tauri/src/modules/monitor/`, `src-tauri/src/ipc/`, `src-tauri/src/runtime/`, `src-tauri/vendor/presentmon/`, `src/modules/monitor/`, `src/app/windows/MiniShell.tsx`, `src/app/views/SettingsView.tsx`, `src/app/palette/commandParser.ts`)
- **Related ADR:** [ADR-0003](../../adr/0003-native-rust-monitor-and-fps-containment.md)

---

## 1. Intent & Why

Caliber currently ships three production-hardened modules (`power`, `processes`, `hygiene`) plus the Swiss Precision Foundry App Shell, Command Palette, Audit Log, and lazy `mini` overlay, while `monitor` remains a Milestone 0 placeholder (`ModuleHealth::Degraded`) and `MiniShell` renders static `—` dashes.

Milestone 3 completes Caliber's v1.0 four-module scope by bringing proven hardware telemetry from the read-only sibling Pulse repository (`../hardware-monitoring`) into Caliber's modular architecture **without carrying over Pulse's `.NET` sidecar runtime or ad-hoc state coupling**:

1. **100% Rust backend (zero `.NET`):** Replaces Pulse's `.NET 10` `fps-sidecar` completely with in-process Rust RTSS shared-memory reading and PresentMon CSV stdout aggregation, spawning Intel's official MIT-licensed `PresentMon-2.4.1-x64.exe` (905 KB) directly inside a Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`) only when needed.
2. **Honest zero-driver telemetry:** Delivers immediate out-of-the-box CPU usage, per-core load, true Windows boost frequency (PDH `% Processor Performance`), RAM usage, and full NVIDIA GPU counters (`NVML`) at Standard User privilege, enriched read-only by **HWiNFO64 Shared Memory** with a strictly filtered **ACPI Thermal Zone** best-effort fallback for laptops.
3. **Full workbench integration:** Powers live telemetry in both `MonitorView` and the always-on-top `MiniShell` pill, exposes an opt-in localhost-only (`127.0.0.1`) Prometheus exporter configured via `AppConfig` v5, and promotes process-tree self-footprint diagnostics to `core/diagnostics.rs` so Caliber measures its own resource budget transparently in Settings.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- **Live Core Hardware Telemetry:** CPU total + per-core utilization, effective boost frequency (MHz), RAM used/available/total/percent, and optional NVIDIA GPU metrics (name, utilization, VRAM used/total, temp, hotspot, power, core/memory clocks, fan speed) plus static hardware identity (CPU model, core/thread count, OS, hostname, uptime).
- **Composable Read-Only Sensor Enrichment:** `SensorProvider` trait chain with **HWiNFO64 Shared Memory** primary (`Global\HWiNFO_SENS_SM2` → `Local\HWiNFO_SENS_SM2`) and strictly filtered **Win32 PDH ACPI Thermal Zone** fallback (tagged `acpi_thermal_zone`, never displaying stuck desktop placeholders).
- **Zero-`.NET` Lazy FPS Engine:** Opt-in (`fps_enabled: false` by default) in-process Rust engine prioritizing read-only **RTSS Shared Memory v2** (zero child processes, no admin), falling back to vendored/installed Intel **PresentMon** (`PresentMon-2.4.1-x64.exe`, MIT) contained in a Win32 Job Object with 120-second no-game idle auto-stop.
- **Live Always-On-Top Mini Mode:** Wire `MiniShell` to live telemetry and FPS events, updating CPU / GPU / RAM / FPS in real time with `tabular-nums` and live `StatusDot` health.
- **Config-Driven Localhost Prometheus Exporter:** Opt-in (`prometheus_enabled: false` by default) HTTP/1.1 `GET /metrics` server bound strictly to `127.0.0.1:<port>` (default `9464`) exporting `caliber_*` gauges.
- **Core Self-Footprint Diagnostics:** On-demand process-tree inspector in `core/diagnostics.rs` reporting `caliber.exe`, descendant `msedgewebview2.exe`, and active `PresentMon` child working set + CPU usage in Settings.
- **Swiss Precision Foundry UI & 5-State Matrix:** Instrument-grade `MonitorView` adhering strictly to `DESIGN.md` across `720px`, `1040×640`, and `1440px+` viewports, modeling `loading`, `ready`, `empty`/`disabled`, `degraded`, and `error` states.

### Non-Goals
- Kernel-mode CPU temperature drivers (`WinRing0`, `PawnIO`), fan curve control, overclocking, or undervolting.
- Replacing Intel's `PresentMon-2.4.1-x64.exe` with a custom Rust DXGI/D3D/DWM ETW state machine.
- AMD `ADLX` / Intel `IGCL` native GPU SDKs or LibreHardwareMonitor WMI reader in v1.0 (architecture keeps `SensorProvider` / GPU collector traits cleanly extensible for v1.1+).
- Historical SQLite telemetry recording, alert rules, or LAN-accessible Prometheus mode (deferred to v1.1/v1.2 in `PRODUCT.md`).

### Anti-Goals (Failure Conditions)
- Requiring `.NET SDK` to build or `.NET Runtime` on user machines.
- Leaving any background thread, PDH query handle, shared-memory mapping, TCP listener, or `PresentMon` child process alive when `monitor` is disabled or Caliber exits/crashes.
- Rendering fake desktop ACPI temperatures (e.g., stuck `27.8°C`) as genuine CPU die temperatures or faking `0°C` / `0 FPS` when sensors or GPUs are unavailable.
- Violating Caliber's idle budget (`≤ 1%` CPU in tray, `≤ 50 MB` Rust working set) or emitting WebView2 IPC traffic when both `main` and `mini` windows are hidden.

---

## 3. Hard Constraints & Architectural Invariants

- **Module isolation:** Zero cross-module imports between `modules/monitor` and `modules/{power,processes,hygiene}` in Rust or TypeScript.
- **Zero-cost when disabled:** `MonitorModule::stop()` stops and joins all `StoppableThread` workers (telemetry sampler, FPS engine, Prometheus HTTP server), drops PDH/NVML handles, and drops the `Win32JobObject` (terminating any `PresentMon` child).
- **Isolated `unsafe`:** Crate-wide `unsafe_code = "deny"` remains active; every Win32 call (`OpenFileMappingW`, `MapViewOfFile`, `UnmapViewOfFile`, `CloseHandle`, `GetTickCount`, `Pdh*`, `CreateJobObjectW`, `SetInformationJobObject`, `AssignProcessToJobObject`, `ControlTraceW`) lives strictly in `src-tauri/src/core/platform/{job_object.rs, monitor.rs}` with `// SAFETY:` comments and safe Rust wrappers/traits.
- **Contract-first IPC (`tauri-specta =2.0.0-rc.29`):**
  - Never name any Rust IPC command parameter `options` (collides with appended `, options?: InvokeOptions`).
  - Keep all IPC structs serde-symmetric (`disable_serde_phases`).
  - Use `f64` for all byte counts and Unix millisecond timestamps (`BigIntExportBehavior::Fail` rejects `u64`/`i64`), and `u32`/`u16`/`f32` for bounded counters/metrics.
  - Never hand-edit `src/shared/ipc/bindings.ts` and never invoke raw `@tauri-apps/api/core` inside feature modules.
- **Lock ordering (strictly acyclic):**
  `hotkey_update_lock` -> `config_write_lock` -> `ModuleRegistry.transition_lock` -> `MonitorModule.config_update_lock` -> `MonitorModule.op_gate` -> `{inner RwLocks / Mutexes}` -> `AuditLog` / `EventBus`.
  `MonitorModule::stop()` acquires `op_gate.write()` only (never `config_update_lock`), matching `PowerModule::stop()` so `shutdown()` is strictly acyclic with `persist_monitor_config` / `set_fps_tracking`. Background worker callbacks (sampler, FPS engine, Prometheus server) only acquire leaf inner locks and publish to `EventBus` — never `op_gate` or `config_update_lock` — keeping `op_gate.write()` -> `StoppableThread::stop()` join strictly deadlock-free. Never hold locks across OS polling, SHM reads, `PresentMon` process spawn, HTTP socket I/O, or sleeps.
- **Plain UI copy:** No Win32 jargon (`PDH`, `SHM`, `OpenFileMappingW`, `ETW`, `Job Object`, `HRESULT`) in user-facing text.
- **Crate licenses & safe bundle:** New crates (`nvml-wrapper = "0.10"`, `httparse = "1.10"`) and additional `windows` features (`Win32_System_Performance`, `Win32_System_JobObjects`, `Win32_System_Diagnostics_Etw`) are MIT/Apache-2.0 (matching `src-tauri/deny.toml`). `pnpm verify:safe-bundle` must pass with zero forbidden driver artifacts.

---

## 4. Approaches Considered

| Option | Summary | Trade-offs |
| :--- | :--- | :--- |
| **Option 1: Port `.NET` `fps-sidecar`** | Port Pulse's `fps-sidecar` (.NET 10) + `PresentMon` + Job Object. | Keeps `.NET 10 SDK` in CI and `.NET 10 Runtime` (or ~65 MB bloat) + ~30 MB CLR RAM on user machines for ~950 LOC of simple glue. |
| **Option 2: Standalone Rust `fps-sidecar` binary** | Rewrite `fps-sidecar` as an `externalBin` Rust executable. | Removes `.NET`, but adds unnecessary `externalBin` build scripts, second process, and stdout JSON IPC even though Rust safely parses bounded byte slices in-process and `PresentMon.exe` is already an external process. |
| **Option 3 (Selected): Native In-Process Rust Monitor & FPS Engine + Direct Job Object for `PresentMon`** | Run RTSS SHM reader and PresentMon CSV pipe directly in `modules/monitor/fps/`, stage official 905 KB MIT `PresentMon-2.4.1-x64.exe` via `bundle.resources`, contain it directly in `Win32JobObject`, and pair HWiNFO64 SHM with a strictly filtered PDH ACPI fallback. | Zero `.NET`, zero intermediate sidecar process, minimal RAM, simple single-`cargo` build, direct kernel-guaranteed child cleanup, and clean trait boundaries for deterministic unit/property tests. |
| **Option 4: Pure-Rust ETW + Ring-0 Driver** | Replace `PresentMon.exe` with custom Rust ETW and ship a kernel driver for CPU temp. | Huge DX12/Vulkan/DWM ETW maintenance risk with same privilege requirements; kernel driver violates Caliber's Zero-Kernel-Driver invariant and requires WHQL/EV signing. |

---

## 5. Detailed Technical Design

### 5.1 Configuration Schema (`AppConfig` v4 → v5)

In `src-tauri/src/core/config.rs`, bump `CONFIG_SCHEMA_VERSION` from `4` to `5` and add `monitor: MonitorConfig` to `AppConfig`:

```rust
pub const CONFIG_SCHEMA_VERSION: u32 = 5;
pub const DEFAULT_MONITOR_INTERVAL_MS: u32 = 1_000;
pub const MIN_MONITOR_INTERVAL_MS: u32 = 500;
pub const MAX_MONITOR_INTERVAL_MS: u32 = 5_000;
pub const DEFAULT_PROMETHEUS_PORT: u16 = 9464;
pub const MIN_PROMETHEUS_PORT: u16 = 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MonitorConfig {
    pub sample_interval_ms: u32,
    pub sensors_enabled: bool,
    pub acpi_thermal_fallback: bool,
    pub fps_enabled: bool,
    pub prometheus_enabled: bool,
    pub prometheus_port: u16,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            sample_interval_ms: DEFAULT_MONITOR_INTERVAL_MS,
            sensors_enabled: true,
            acpi_thermal_fallback: true,
            fps_enabled: false,
            prometheus_enabled: false,
            prometheus_port: DEFAULT_PROMETHEUS_PORT,
        }
    }
}

impl MonitorConfig {
    pub fn sanitized(&self) -> Self {
        Self {
            sample_interval_ms: self
                .sample_interval_ms
                .clamp(MIN_MONITOR_INTERVAL_MS, MAX_MONITOR_INTERVAL_MS),
            sensors_enabled: self.sensors_enabled,
            acpi_thermal_fallback: self.acpi_thermal_fallback,
            fps_enabled: self.fps_enabled,
            prometheus_enabled: self.prometheus_enabled,
            prometheus_port: self.prometheus_port.max(MIN_PROMETHEUS_PORT),
        }
    }
}
```

- **Migration (`v4 -> v5`):** Existing `v1`, `v2`, `v3`, and `v4` configs migrate deterministically forward to `v5` inside `migrate_value`, injecting `MonitorConfig::default()` when `monitor` is missing/null and running `sanitize_app_config` (which invokes `config.monitor = config.monitor.sanitized()`). `AppConfig` and `MonitorConfig` remain strictly serde-symmetric (no `#[serde(default)]`, keeping `tauri-specta` `disable_serde_phases()` sound); structurally incomplete `v5` files trigger existing backup + recovery (`ConfigCorrupt`), and `schema_version > 5` continues to fail cleanly (`ConfigUnsupportedVersion`) without overwriting disk.

---

### 5.2 Isolated Win32 Platform Layer (`src-tauri/src/core/platform/`)

#### 5.2.1 `core/platform/job_object.rs` — Win32 Job Object Child Containment

Requires `windows` feature `"Win32_System_JobObjects"`.

```rust
pub struct Win32JobObject {
    handle: HANDLE, // Closed automatically on Drop
}

impl Win32JobObject {
    /// Creates an anonymous Win32 Job Object configured with
    /// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
    pub fn new_kill_on_close() -> Result<Self, AppError>;

    /// Assigns an existing child process handle (`std::process::Child`) to this Job Object.
    pub fn assign_child(&self, child: &std::process::Child) -> Result<(), AppError>;
}
```

- **Containment contract:**
  1. Create a dedicated `Win32JobObject::new_kill_on_close()` for the `PresentMon` process instance.
  2. Spawn `PresentMon-2.4.1-x64.exe` with `CREATE_NO_WINDOW` (`0x0800_0000`), redirected `stdout`/`stderr`, and `Stdio::null()` for `stdin`.
  3. Immediately call `job.assign_child(&child)`. If assignment fails (e.g., nested job policy on an exotic host), immediately `let _ = child.kill(); let _ = child.wait();` and return `AppError` — never leave an uncontained child process running.
  4. On `stop()`, idle timeout, or unexpected host crash: dropping `Win32JobObject` closes the job handle and instructs the Windows kernel to terminate `PresentMon` and any descendants immediately, followed by `child.wait()` during graceful stops to reap handles cleanly.
  5. Unit test on Windows spawns a harmless short-lived child (e.g., `cmd /C ping ...` or `timeout` / Rust test helper) assigned to `Win32JobObject`, drops the job handle, and asserts the child process exits promptly without calling `child.kill()`.

#### 5.2.2 `core/platform/monitor.rs` — Shared Memory, PDH Counters & Uptime Clock

Requires `windows` feature `"Win32_System_Performance"` (alongside existing `Win32_System_Memory`, `Win32_Foundation`, `Win32_System_SystemInformation`).

1. **Bounded Read-Only Shared Memory Reader (`read_shared_memory_bounded`):**
   - Shared helper used by **both** HWiNFO64 (`Global\HWiNFO_SENS_SM2`, fallback `Local\HWiNFO_SENS_SM2`) and RTSS (`RTSSSharedMemoryV2`).
   - Calls `OpenFileMappingW(FILE_MAP_READ, false, name)`. Returns `SharedMemoryError::NotFound` on `ERROR_FILE_NOT_FOUND` (2), `SharedMemoryError::AccessDenied` on `ERROR_ACCESS_DENIED` (5), or `SharedMemoryError::OsError(msg)`.
   - Maps a small header view (`header_bytes`), invokes a pure caller-supplied closure `compute_required_len(&[u8]) -> Result<usize, SharedMemoryError>`, verifies `header_bytes <= required_len <= MAX_SHARED_MEMORY_BYTES` (`16 * 1024 * 1024`), unmaps header view, maps exact `required_len` view, copies into a `Vec<u8>`, and unmaps/closes via RAII guards (`MappedViewGuard`, `HandleGuard`).
   - Zero raw pointer dereferences outside the copy; parsers never touch `unsafe` and MUST re-validate all header offsets/counts against the final copied `Vec<u8>` length to defend against concurrent producer torn reads between phase 1 and phase 2.

2. **Win32 PDH CPU Performance Reader (`PdhCpuFrequencyReader`):**
   - Ported directly from Pulse's `CpuFrequencyMonitor`: opens a PDH query with `PdhAddEnglishCounterW("\\Processor Information(_Total)\\% Processor Performance")`, primes the first sample on creation, and reads `PDH_FMT_DOUBLE` on each refresh.
   - `Drop` cleanly calls `PdhRemoveCounter` + `PdhCloseQuery`.
   - Exposed behind a pure `CpuFrequencyReader` trait (`fn refresh_performance_percent(&mut self) -> Option<f64>`) so `collector.rs` can be unit-tested without live PDH.

3. **Win32 PDH ACPI Thermal Zone Reader (`PdhAcpiThermalReader`):**
   - Uses two-call `PdhExpandWildCardPathW(None, "\\Thermal Zone Information(*)\\Temperature", ...)` (`PDH_MORE_DATA` sizing call followed by multi-SZ UTF-16 decode) to enumerate all ACPI thermal zone counter instances under Standard User (returns empty list cleanly if the machine exposes none).
   - Opens a single PDH query with all discovered instances (`<= 16` cap), reads `PDH_FMT_DOUBLE` (Kelvin) on refresh, and returns `Vec<AcpiZoneReading { instance_name: String, celsius: f32 }>` (`celsius = (kelvin - 273.15) as f32`).
   - `Drop` closes the PDH query cleanly.
   - Exposed behind an `AcpiThermalReader` trait so the anti-stub filter in `modules/monitor/sensors.rs` is 100% deterministically unit-tested.

4. **Wrapping Uptime Clock (`monotonic_tick_count_ms() -> u32`):**
   - Wraps Win32 `GetTickCount()` for RTSS 32-bit wrapping uptime age checks (`current_tick.wrapping_sub(time1)`).

5. **Named ETW Trace Session Teardown (`stop_etw_trace_session(session_name: &str) -> Result<(), AppError>`):**
   - Requires `windows` feature `"Win32_System_Diagnostics_Etw"`.
   - Uses a compiler-aligned `#[repr(C)]` struct (`EventTracePropertiesBuf { props: EVENT_TRACE_PROPERTIES, logger_name: [u16; 128] }`) with `Wnode.BufferSize`, `Wnode.Flags = WNODE_FLAG_TRACED_GUID`, and `LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32`, calling `ControlTraceW(CONTROLTRACE_HANDLE::default(), wide_name, &mut buf.props, EVENT_TRACE_CONTROL_STOP)` to cleanly stop the named `CaliberFPS` Windows ETW trace session on graceful shutdown, FPS toggle off, or 120s idle pause so zero kernel DXGI/DxgKrnl/DWM trace overhead persists when FPS tracking is inactive.
   - Treats `ERROR_WMI_INSTANCE_NOT_FOUND` (4201) and `ERROR_ACCESS_DENIED` (5, when no session was started by this user) as benign no-ops.
   - Exposed behind a mockable `EtwSessionController` trait in `modules/monitor/fps/` for deterministic unit tests.

---

### 5.3 Core Self-Footprint Diagnostics (`src-tauri/src/core/diagnostics.rs`)

Promoted from Pulse's `services/diagnostics.rs` into `core/` so it measures the **entire Caliber process tree** and remains accessible in Settings even when `monitor` is disabled:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticProcessRole {
    CaliberHost,
    WebView,
    PresentMon,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticProcessEntry {
    pub pid: u32,
    pub name: String,
    pub role: DiagnosticProcessRole,
    pub memory_bytes: f64,
    pub cpu_usage_percent: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SelfDiagnosticsSnapshot {
    pub processes: Vec<DiagnosticProcessEntry>,
    pub host_memory_bytes: f64,
    pub webview_memory_bytes: f64,
    pub child_memory_bytes: f64,
    pub total_memory_bytes: f64,
    pub rust_budget_bytes: f64, // 50 * 1024 * 1024 (from ENGINEERING_RULES.md)
    pub captured_at: String,    // RFC 3339 UTC
}
```

- **Execution model:** Runs strictly **on-demand** via `spawn_blocking` when the user opens Settings Diagnostics or clicks Refresh — zero persistent background thread and zero permanent `System::new_all()` memory footprint!
- Uses a fresh on-demand `sysinfo::System` with minimal `ProcessRefreshKind::nothing().with_memory().with_cpu()` (plus `RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing())` to read logical CPU count), performing a two-pass process refresh separated by `sysinfo::MINIMUM_CPU_UPDATE_INTERVAL` (~200ms) so `cpu_usage_percent` reports real live process CPU usage (normalized by `logical_cpus.max(1)` and clamped `0.0..=100.0` to match Windows Task Manager) instead of always `0.0%`. Walks parent links from `std::process::id()` (with cycle protection) to include only Caliber's own process tree (`caliber.exe` / root PID → `CaliberHost`, `msedgewebview2.exe` → `WebView`, `*presentmon*` → `PresentMon`).
- Pure helper `build_self_diagnostics(snapshots, root_pid, captured_at)` is deterministically unit-tested (including cycle protection, unrelated process exclusion, and role aggregation).

---

### 5.4 Monitor Domain Architecture (`src-tauri/src/modules/monitor/`)

Directory layout:
```text
src-tauri/src/modules/monitor/
├── mod.rs            # MonitorModule (Module trait, lifecycle, sampler thread, config updates, health)
├── types.rs          # IPC-exported Specta DTOs (serde-symmetric, f64 bytes/timestamps)
├── collector.rs      # Core CPU (sysinfo + PDH freq), RAM (sysinfo), GPU (NVML), SystemHardwareInfo
├── sensors.rs        # SensorProvider trait chain, HWiNFO64 SHM parser (ported from Pulse), ACPI anti-stub filter
├── prometheus.rs     # Localhost-only (127.0.0.1) HTTP/1.1 Prometheus exporter (caliber_* gauges)
└── fps/
    ├── mod.rs        # FpsEngine state machine (RTSS priority -> PresentMon fallback, 120s idle auto-stop)
    ├── rtss.rs       # Pure-Rust RTSSSharedMemoryV2 parser + excluded process list
    └── presentmon.rs # PresentMon executable discovery, CSV parser, 1s aggregator, Job Object runner
```

#### 5.4.1 Data Contracts (`modules/monitor/types.rs`)

All structs derive `Debug, Clone, PartialEq, Serialize, Deserialize, Type` with `#[serde(rename_all = "camelCase")]` (enums `#[serde(rename_all = "snake_case")]`):

- `TemperatureSource`: `None | Hwinfo | AcpiThermalZone`
- `CpuTelemetry`:
  - `name: String`
  - `usage_percent: f32`
  - `frequency_mhz: u32`
  - `physical_cores: u32`
  - `logical_cores: u32`
  - `per_core_usage: Vec<f32>`
  - `temperature_c: Option<f32>`
  - `temperature_source: TemperatureSource`
  - `core_temperatures_c: Vec<f32>` *(empty when unavailable)*
  - `power_watts: Option<f32>`
- `RamTelemetry`:
  - `total_bytes: f64`
  - `used_bytes: f64`
  - `available_bytes: f64`
  - `usage_percent: f32`
- `GpuSource`: `Nvml | HwinfoOnly`
- `GpuTelemetry`:
  - `name: String`
  - `source: GpuSource`
  - `usage_percent: Option<f32>`
  - `memory_total_bytes: Option<f64>`
  - `memory_used_bytes: Option<f64>`
  - `temperature_c: Option<f32>`
  - `hotspot_temperature_c: Option<f32>`
  - `fan_speed_percent: Option<f32>`
  - `power_watts: Option<f32>`
  - `core_clock_mhz: Option<u32>`
  - `memory_clock_mhz: Option<u32>`
- `SystemHardwareInfo`:
  - `cpu_name: String`, `cpu_cores: u32`, `cpu_threads: u32`, `ram_total_bytes: f64`, `gpu_name: Option<String>`, `gpu_vram_total_bytes: Option<f64>`, `os_name: String`, `os_version: String`, `hostname: String`, `uptime_seconds: f64`
- `SensorProviderKind`: `None | Hwinfo | AcpiThermalZone`
- `SensorStatus` (`#[serde(tag = "state", rename_all = "snake_case")]`):
  - `Disabled`
  - `Running { provider: SensorProviderKind, detail: String }`
  - `Degraded { reason: String }`
  - `Error { message: String }`
- `FpsProviderKind`: `None | Rtss | Presentmon`
- `FpsState` (`#[serde(tag = "state", rename_all = "snake_case")]`):
  - `Disabled`
  - `WaitingForGame`
  - `Running`
  - `IdlePaused { idle_seconds: u32 }` *(after 120s no-game on PresentMon; zero child process running)*
  - `Unavailable { reason: String }` *(neither RTSS nor PresentMon found)*
  - `PermissionRequired { reason: String }` *(PresentMon access denied; suggests RTSS or Performance Log Users)*
  - `Error { message: String }`
- `FpsSample`:
  - `process_name: String`
  - `process_id: u32`
  - `fps: f32`
  - `frame_time_ms: f32`
  - `fps_1_percent_low: Option<f32>`
  - `fps_01_percent_low: Option<f32>`
  - `timestamp_ms: f64`
- `FpsSnapshot`:
  - `enabled: bool`
  - `status: FpsState`
  - `provider: FpsProviderKind`
  - `presentmon_available: bool`
  - `sample: Option<FpsSample>`
- `PrometheusStatus` (`#[serde(tag = "state", rename_all = "snake_case")]`):
  - `Disabled`
  - `Listening { url: String, port: u16 }`
  - `Error { message: String, port: u16 }`
- `MonitorTelemetryTick` *(lightweight live stream payload for `main` & `mini`)*:
  - `cpu: CpuTelemetry`
  - `ram: RamTelemetry`
  - `gpu: Option<GpuTelemetry>`
  - `sensor_status: SensorStatus`
  - `uptime_seconds: f64`
  - `timestamp_ms: f64`
- `MonitorSnapshot` *(full hydration response for `get_monitor_snapshot`)*:
  - `tick: MonitorTelemetryTick`
  - `system_info: SystemHardwareInfo`
  - `fps: FpsSnapshot`
  - `prometheus: PrometheusStatus`
  - `config: MonitorConfig`

#### 5.4.2 Core Hardware Collector (`modules/monitor/collector.rs`)

- Uses `sysinfo::System::new_with_specifics(RefreshKind::nothing().with_cpu(CpuRefreshKind::everything()).with_memory(MemoryRefreshKind::everything()))` — **does NOT refresh processes** (process scanning belongs exclusively to `modules/processes` and on-demand `core/diagnostics.rs`, keeping Monitor's CPU cost minimal!).
- CPU frequency: reads `sysinfo` base MHz, scales by `PdhCpuFrequencyReader::refresh_performance_percent()` using the exact vetted formula from Pulse: `effective_cpu_frequency_mhz(base, perf_pct)`.
- GPU: initializes `nvml_wrapper::Nvml::init().ok()` lazily inside the sampler thread on `MonitorModule::start()` (so disabled Monitor loads zero NVML handles). Queries device `0` for name, utilization, VRAM total/used, GPU temperature, fan speed, power (mW → W), graphics clock, memory clock. If no NVIDIA GPU/driver is present, returns `None` cleanly (and if HWiNFO64 provides GPU readings, constructs a `GpuTelemetry` with `source: GpuSource::HwinfoOnly` so AMD/Intel GPU users with HWiNFO64 still see live GPU metrics!).

#### 5.4.3 Sensor Chain: HWiNFO64 Primary + Filtered ACPI Fallback (`modules/monitor/sensors.rs`)

1. **`HwinfoSensorProvider`:**
   - Ports Pulse's complete `hwinfo_sensors.rs` binary SHM header/sensor/reading parser (`HWiS` / `0x53695748` signature, UTF-8/Windows-1252 label decoding, CPU package temp/power/per-core temp matching, GPU temp/hotspot/power/clocks/fan matching) operating purely on `&[u8]` slices returned by `core/platform/monitor::read_shared_memory_bounded`.
   - Tries `Global\HWiNFO_SENS_SM2`, falls back to `Local\HWiNFO_SENS_SM2` when `NotFound`.
   - Preserves all Pulse unit tests + adds `proptest` fuzzing over arbitrary byte buffers (asserting zero panics and bounded execution).
2. **`AcpiThermalSensorProvider` (Best-Effort Laptop Fallback):**
   - Only consulted when `config.sensors_enabled && config.acpi_thermal_fallback` AND HWiNFO64 did not provide a CPU package temperature.
   - **Strict Anti-Stub Filter (`AcpiThermalFilter`, pure Rust, unit-tested):**
     - Plausible Celsius range: `20.0 <= c <= 115.0` and `c.is_finite()`.
     - **Known BIOS placeholder rejection:** Rejects readings within `±0.15°C` of classic Windows ACPI dummy stubs (`27.85°C` / `301.0 K`, `26.85°C` / `300.0 K`, `25.85°C` / `299.0 K`) unless the same zone has already demonstrated genuine dynamic variation (`>= 1.5°C` delta observed across samples).
     - **Frozen-sensor detector:** Tracks per-instance `(min_c, max_c, sample_count, cpu_load_min, cpu_load_max)`. If a zone remains completely unchanged (`max_c - min_c < 0.05°C`) across `>= 30` samples while system CPU usage varied by `>= 15%`, marks that instance as a static stub for the session and suppresses it.
     - **Zone selection:** Among surviving valid zones, prefers instances whose name contains `CPU`, `TZ0`, or `THRM` (case-insensitive), breaking ties by highest plausible temperature.
     - Returns `temperature_source: TemperatureSource::AcpiThermalZone` so UI renders a clear `ACPI` pill + tooltip explaining it is an approximate firmware thermal zone.
3. **Sensor Status Precedence:**
   - `!sensors_enabled` → `SensorStatus::Disabled`
   - HWiNFO64 returned valid readings → `SensorStatus::Running { provider: Hwinfo, detail: "Connected to HWiNFO64 shared memory" }`
   - HWiNFO64 unavailable, ACPI fallback produced valid reading → `SensorStatus::Running { provider: AcpiThermalZone, detail: "Using approximate ACPI thermal zone (start HWiNFO64 for exact per-core & power sensors)" }`
   - HWiNFO64 unavailable and no valid ACPI zone → `SensorStatus::Degraded { reason: "HWiNFO64 shared memory is offline. Start HWiNFO64 with Shared Memory Support enabled for CPU temperatures and power." }`
   - HWiNFO64 running with read/format error → `SensorStatus::Error { message }`

#### 5.4.4 Native Rust FPS Engine (`modules/monitor/fps/`)

- **Zero `.NET`, zero `fps-sidecar.exe`.** Runs on a single `StoppableThread` (`caliber-monitor-fps`) spawned **only** when `MonitorModule` is active AND `config.fps_enabled == true`.
- **Priority #1 — `rtss.rs` (`RTSSSharedMemoryV2`):**
  - Reads `RTSSSharedMemoryV2` via `core/platform/monitor::read_shared_memory_bounded` (max 16 MB).
  - Pure `parse_rtss_memory(memory: &[u8], timestamp_ms: f64, current_tick: u32) -> RtssReadResult` preserving all Pulse offsets (`signature = 0x52545353`, `version >> 16 == 2`, `LastForegroundProcessId` at 68 for `>= 0x00020010`, `AppEntry` offsets `0/4/268/272/276/280/5024/9176/9180`), 32-bit wrapping tick age check (`<= 2000ms`), excluded process filter (`Caliber.exe`, `msedgewebview2.exe`, `dwm.exe`, browsers, Windows shells), foreground-PID preference over most-recent active app.
  - Polls every 1000ms via `StopSignal::wait_timeout(Duration::from_secs(1))`. Zero child processes.
  - If RTSS is running (even if `NoGame`), stays on RTSS cleanly without spawning PresentMon. If RTSS disappears mid-session (`Unavailable`), transitions seamlessly to the PresentMon fallback.
- **Fallback #2 — `presentmon.rs` (Direct Intel PresentMon + Win32 Job Object + Non-Blocking Pipe Coordinator):**
  - Deterministic binary resolution order (stripping Windows `\\?\` verbatim prefixes via `core::platform::strip_verbatim_prefix`):
    1. `CALIBER_PRESENTMON_PATH` env var (if set & regular file)
    2. Bundled resource path `<resource_dir>/vendor/presentmon/PresentMon-2.4.1-x64.exe` (with dev-mode fallback to `<CARGO_MANIFEST_DIR>/vendor/presentmon/PresentMon-2.4.1-x64.exe`)
    3. Sibling exe directory (`PresentMon-2.4.1-x64.exe`, `presentmon.exe`)
    4. Standard Intel install directories (`%ProgramFiles%\Intel\PresentMon\PresentMonConsoleApplication\PresentMon-*.exe`, `%ProgramFiles(x86)%...`)
  - Spawns with args: `--output_stdout --no_console_stats --stop_existing_session --session_name CaliberFPS` (`CREATE_NO_WINDOW`) and **immediately attaches the child to `Win32JobObject::new_kill_on_close()`**.
  - **Non-blocking pipe architecture (critical for Windows pipes):** Never block the `caliber-monitor-fps` coordinator thread directly on `stdout.read_line()` (when no 3D app is presenting, `PresentMon` prints only the CSV header and blocks indefinitely). Instead, spawn two tiny dedicated reader threads per PresentMon instance (`caliber-presentmon-stdout` and `caliber-presentmon-stderr`) forwarding lines/events over `std::sync::mpsc::channel` to the coordinator thread, which polls `rx.recv_timeout(Duration::from_millis(50))`. This guarantees `< 50ms` wake latency on `StopSignal`, deterministic 1-second wall-clock window flushes, game-exit transitions back to `WaitingForGame` after `3s` of silence, and exact 120-second idle auto-stop even when zero CSV rows arrive!
  - Stderr reader classifies critical messages (`"access denied"` → `FpsState::PermissionRequired` with plain-English guidance naming RTSS or `Performance Log Users`, `"trace session"` + `"already running"` → `FpsState::Error`) and exits on stderr EOF.
  - Stdout CSV reader parses header row dynamically (`Application`, `ProcessID`/`Process ID`, `msBetweenPresents`/`MsBetweenPresents`), normalizes `Application` (trim quotes & strip directory path to basename), filters excluded processes (`Caliber.exe`, browsers, compositors), rejects non-finite or `<= 0.0` frame times, buffers frame times over ~1s windows (capped at `10_000` rows per flush to bound memory), selects the most active process by frame count, and computes `avg_fps`, `avg_frame_time_ms`, `fps_1_percent_low`, and `fps_01_percent_low` (all finite, rounded to 1/2 decimals).
  - **120-second No-Game Idle Auto-Stop:** If PresentMon produces zero valid game frames for 120 consecutive seconds (or exits cleanly with no error repeatedly for 120s), executes the graceful PresentMon teardown below (`stop_etw_trace_session("CaliberFPS")` + bounded 150ms exit wait + drop `Win32JobObject` + join reader threads), sets `FpsState::IdlePaused { idle_seconds: 120 }`, and parks the FPS thread cleanly until `resume_fps_tracking()` (which re-checks RTSS first!) or config toggle — guaranteeing zero child process AND zero active kernel ETW session!
  - **Responsive Graceful Stop (`<= 200ms`):** When `StopSignal` fires (module disable, `set_fps_tracking(false)`, or app shutdown):
    1. Call `stop_etw_trace_session("CaliberFPS")` via `EtwSessionController` — this tears down the Windows kernel ETW session cleanly and causes `PresentMon` to flush and exit on its own.
    2. Poll `child.try_wait()` up to `150ms` (in 15ms steps).
    3. Drop `Win32JobObject` (which immediately kills `PresentMon` if it has not exited yet, closing stdout/stderr pipes so reader threads hit EOF instantly), reap `child.wait()`, and join both stdout/stderr reader threads.
    4. If a hard kill was needed in step 3, invoke `stop_etw_trace_session("CaliberFPS")` once more defensively so no orphaned ETW trace session remains.
  - **Exponential Backoff & RTSS Re-Check:** Transient failures back off `2s -> 4s -> 8s -> 15s` (interrupted immediately by `StopSignal`), re-checking RTSS before respawning PresentMon, and stopping permanently on `PermissionRequired` or missing binary (`Unavailable`) until the user retries.

#### 5.4.5 Vendored PresentMon Staging & Provenance

- Copy official Intel `PresentMon-2.4.1-x64.exe` (927,304 bytes, SHA-256 `D74183E7AE630F72CD3690BE0373ECBFDC6CBB86578148AAB8FA2A7166068F34`) + `LICENSE-PresentMon.txt` + `README.md` from `../hardware-monitoring/src-tauri/vendor/presentmon/` into `c:\Dev\Project\caliber\src-tauri\vendor\presentmon\`.
- Add `THIRD_PARTY_NOTICES.md` at repository root documenting Intel PresentMon (MIT License) and SHA-256 provenance.
- Add to `src-tauri/tauri.conf.json` under `"bundle"`:
  ```json
  "resources": {
    "vendor/presentmon/PresentMon-2.4.1-x64.exe": "vendor/presentmon/PresentMon-2.4.1-x64.exe",
    "vendor/presentmon/LICENSE-PresentMon.txt": "vendor/presentmon/LICENSE-PresentMon.txt"
  }
  ```
- Pass the resolved Tauri `resource_dir` (from `app.path().resource_dir().ok()`) into `MonitorModule` during setup (or initialize via `AppRuntime::set_resource_dir`) so both dev and NSIS builds resolve the bundled binary reliably.

#### 5.4.6 Localhost-Only Prometheus Exporter (`modules/monitor/prometheus.rs`)

- Ported from Pulse's `metrics.rs` + `metrics_http.rs` with `StoppableThread` lifecycle and `AppConfig` control:
  - Always binds strictly to `SocketAddr::from((Ipv4Addr::LOCALHOST, config.prometheus_port))` (`127.0.0.1`). Rejects any non-loopback address programmatically.
  - Reads the latest `MonitorTelemetryTick` and `FpsSnapshot` from a lightweight `Arc<RwLock<PrometheusCache>>` updated by the Monitor sampler and FPS engine.
  - Staleness guard: returns `503 Service Unavailable` if no telemetry snapshot exists or the snapshot is older than `max(5s, sample_interval_ms * 3)`.
  - HTTP/1.1 hardening (adapted from Pulse with `HEAD` support): `httparse` parser, 8 KB max request header buffer, explicit `stream.set_nonblocking(false)` on every accepted Windows socket, 2s overall read/write deadlines stepped in `200ms` socket timeout slices checking `stop_signal.is_stopped()` (so `stop()` completes within `<= 250ms` even with an idle client), rejects `Transfer-Encoding` and malformed `Content-Length` or `GET`/`HEAD` with `Content-Length > 0` (`400`), only allows `GET` and `HEAD` (`405` with `Allow: GET, HEAD`), returns `Content-Length: <get_body.len()>` with an empty body on `HEAD /metrics` (RFC 9110 §9.3.2), and only serves `/metrics` (`404` otherwise).
  - Exports `caliber_*` Prometheus text exposition `0.0.4` gauges:
    - `caliber_cpu_usage_ratio`, `caliber_cpu_frequency_hertz`, `caliber_cpu_temperature_celsius` (omitted when unavailable), `caliber_cpu_power_watts` (omitted when unavailable)
    - `caliber_ram_used_bytes`, `caliber_ram_available_bytes`, `caliber_ram_total_bytes`, `caliber_ram_usage_ratio`
    - `caliber_gpu_usage_ratio`, `caliber_gpu_memory_used_bytes`, `caliber_gpu_memory_total_bytes`, `caliber_gpu_temperature_celsius`, `caliber_gpu_hotspot_temperature_celsius`, `caliber_gpu_power_watts` (emitted when GPU present & metric finite)
    - `caliber_fps_current`, `caliber_fps_frame_time_ms`, `caliber_fps_1_percent_low`, `caliber_fps_01_percent_low` (emitted only when FPS is actively `Running` with a fresh sample)
    - `caliber_snapshot_timestamp_seconds`
  - **Lifecycle:** Starts only when `MonitorModule` is active AND `config.prometheus_enabled == true`. Changing `prometheus_enabled` or `prometheus_port` via `update_monitor_config` cleanly restarts or stops the listener. Bind failure (e.g., port already in use) surfaces `PrometheusStatus::Error` without failing `MonitorModule::start()`.

#### 5.4.7 Sampler Cadence, Window Visibility & `EventBus` Bridge

- **Single Telemetry Sampler Thread (`caliber-monitor-sampler`):**
  - Started in `MonitorModule::start()`, joined in `MonitorModule::stop()`.
  - Primed on start (initial `sysinfo` CPU baseline + short 120ms warmup or first tick immediately after 200ms so `usage_percent` isn't a zero spike).
  - **Tray Idle & Minimize Optimization:** `MonitorModule` exposes an `AtomicBool` (`ui_consumers_visible`, initialized to `!config.start_minimized` and kept in sync via a single authoritative `runtime::windows::sync_monitor_visibility(app)` helper checking `w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)` for both `main` and `mini` across `show_and_focus_main`, `navigate_main_view`, `hide_window`, `toggle_window`, `WindowEvent::CloseRequested`, `WindowEvent::Resized` for minimize/restore, and initial `setup`).
    - While `ui_consumers_visible == true` OR `prometheus_enabled == true`: sleeps `config.sample_interval_ms` (default `1000ms`).
    - When `ui_consumers_visible == false` AND `prometheus_enabled == false`: sleeps `5000ms` (keeps tray idle CPU near 0%) and wakes immediately via a `Condvar` / wake signal when a window becomes visible/restored or `get_monitor_snapshot` is called!
- **`EventBus` & `lib.rs` Bridge:**
  - Add `CoreEvent::MonitorTelemetryUpdated` and `CoreEvent::MonitorFpsUpdated` (signal-only, zero large clones on `broadcast`).
  - `lib.rs` bridge reads the latest cached tick/FPS from `AppRuntime::monitor()` and emits `MonitorTelemetryEvent` / `MonitorFpsEvent` **only to currently visible, non-minimized windows** (`main` if `is_visible && !is_minimized`, `mini` if created & `is_visible && !is_minimized`) using `emit_to(...)`, avoiding waking hidden or minimized WebViews!
  - On `RecvError::Lagged`, resyncs the latest Monitor telemetry & FPS snapshots alongside existing `Power` / `Config` / `ModuleHealth` resyncs.

#### 5.4.8 `MonitorModule::health()` Aggregation & Transition Rules

To keep the workbench calm on stock desktop PCs (where optional HWiNFO64 is not running and/or no NVIDIA GPU is installed) while still surfacing genuine active-feature faults immediately:

- **`ModuleHealth::Disabled`:** Monitor module is stopped (`!lifecycle.is_active()`).
- **`ModuleHealth::Degraded { reason }`:** Monitor is active AND at least one **enabled feature encountered an active fault** (checked in priority order):
  1. `PrometheusStatus::Error { message, .. }` (Prometheus enabled, localhost bind failed)
  2. `FpsState::PermissionRequired { reason } | FpsState::Unavailable { reason } | FpsState::Error { message }` (FPS explicitly enabled, provider cannot run)
  3. `SensorStatus::Error { message }` (HWiNFO64 is running, but SHM read/parse failed)
- **`ModuleHealth::Running`:** Monitor is active and none of the above active-feature faults exist.
  - Specifically, optional `SensorStatus::Degraded` (HWiNFO64 not running, no valid ACPI zone) and `gpu == None` (non-NVIDIA machine without HWiNFO64) keep `ModuleHealth::Running` and render calm inline notices strictly inside `MonitorView` rather than flagging the entire app navigation rail and `MiniShell` amber!
- **Dynamic health broadcasting:** `MonitorModule` caches the last published `ModuleHealth` in a mutex; whenever the sampler, FPS worker, Prometheus server, or `update_monitor_config` changes a sub-status, it recomputes `health()` and publishes `CoreEvent::ModuleHealthChanged { module: ModuleId::Monitor, health }` **only when the computed `ModuleHealth` actually changed**.
- **No duplicate banners in `MonitorView`:** When `status.health.state === "degraded"`, `ModuleStateView` displays the module-level degraded banner; `MonitorView` only shows an additional inline sensor notice when `status.health.state === "running"` and `sensorStatus.state === "degraded"`.

---

### 5.5 IPC Commands & Events (`src-tauri/src/ipc/`)

New commands in `src-tauri/src/ipc/commands.rs` (all registered in `ipc/mod.rs` and exported via `tauri-specta`; zero parameters named `options`):

| Command | Signature | AuditLog | Disabled-Module Behavior & Notes |
| :--- | :--- | :--- | :--- |
| `get_monitor_snapshot` | `() -> Result<MonitorSnapshot, AppError>` | Read-only (no) | Returns `ErrorCode::ModuleDisabled` when Monitor is disabled; when active, returns cached snapshot or performs immediate single refresh if cache empty. |
| `update_monitor_config` | `(monitor_config: MonitorConfig) -> Result<AppConfig, AppError>` | Yes (`monitor` / `settings.update`) | **Allowed when Monitor is disabled** (matching `update_hygiene_config`): atomically persists `AppConfig` v5 and stores sanitized config in `MonitorModule` **without starting any workers/listeners** (takes effect on next enable). When Monitor is active, live-reconfigures sampler interval, sensors, FPS worker, and Prometheus listener and emits `ConfigUpdatedEvent` + `ModuleHealthEvent` if health changed. Never mutates module state if disk save fails. |
| `set_fps_tracking` | `(enabled: bool) -> Result<FpsSnapshot, AppError>` | Yes (`monitor` / `fps.enable` or `fps.disable`) | Returns `ErrorCode::ModuleDisabled` when Monitor is disabled (checked under `op_gate.read()` before touching disk). When active, atomically persists `config.monitor.fps_enabled` via `set_fps_tracking_with_persist` BEFORE starting/stopping `FpsEngine` (rollback-safe on `ConfigIo`), updates health if changed, and emits `ConfigUpdatedEvent` + `MonitorFpsEvent`. |
| `resume_fps_tracking` | `() -> Result<FpsSnapshot, AppError>` | Read-only / recovery (no) | Returns `ErrorCode::ModuleDisabled` when Monitor is disabled. When active, wakes `FpsEngine` from `IdlePaused` or retries after error without mutating config. |
| `get_self_diagnostics` | `() -> Result<SelfDiagnosticsSnapshot, AppError>` | Read-only (no) | **Allowed when Monitor is disabled** (core-level command for Settings Diagnostics). Runs on-demand in `spawn_blocking`. |

New events in `src-tauri/src/ipc/events.rs`:
- `MonitorTelemetryEvent { tick: MonitorTelemetryTick }`
- `MonitorFpsEvent { fps: FpsSnapshot }`

---

### 5.6 Frontend Design (`DESIGN.md` — Swiss Precision Foundry)

#### 5.6.1 `src/modules/monitor/` Components & State Hook

```text
src/modules/monitor/
├── MonitorView.tsx               # Primary workbench view (5-state wrapper + instrument layout)
├── useMonitorState.ts            # Hydrates via getMonitorSnapshot, subscribes to telemetry/FPS events, manages 60-sample ring buffers
├── components/
│   ├── TelemetrySparkline.tsx    # Pure SVG sparkline (60-point ring buffer, OKLCH stroke/gradient, reduced-motion safe, accessible aria-label)
│   ├── CoreUsageStrip.tsx        # Compact horizontal per-core utilization bars (mineral tracks, signal-warn/danger high-load accents)
│   ├── FpsStrip.tsx              # Lazy FPS telemetry bar (toggle, provider badge, game name, FPS/frame time/1%/0.1% lows, resume/guidance)
│   └── HardwareFooter.tsx        # Grouped hairline system identity + Prometheus exporter status/copy-URL strip
└── monitorFormatting.ts          # Pure formatting helpers (GHz, GB, °C, W, MHz, uptime, FPS) — unit & property tested
```

**Visual & Ergonomic Specification (`DESIGN.md` compliant):**
- **Header (`ModuleHeader`):** Title `Hardware & FPS Monitor` + inline live status badge; right-aligned controls:
  - Sample interval `SegmentedControl` (`0.5s`, `1s`, `2s`)
  - Compact **Mini Mode** button (`PictureInPicture2` icon)
- **Degraded Banner (inline, calm, never hides live metrics):**
  - Shown when `sensorStatus.state === "degraded"` or `"error"`, or `prometheus.state === "error"`. Single concise sentence with plain-English guidance (no Win32 jargon).
- **Primary Telemetry Grid (`.caliber-monitor-grid` using `@container workspace (min-width: 740px)` with `@supports not (container-type: inline-size)` fallback, so `720px` snap stacks cleanly to 1 column without horizontal scroll while `1040px` renders 3 crisp balanced columns):**
  1. **CPU Instrument Surface (`--surface-raised`, 1px `--border-subtle`, `rounded-xl`):**
     - Header: `<h2>CPU</h2>` + live boost clock (`4.65 GHz`, `tabular-nums`) + temperature pill (`62°C` + subtle `HWiNFO` or `ACPI` source tag with native `[popover="auto"]` toggletip when present, or `—` when offline).
     - Hero metric: `24.8%` (`1.75rem`, weight `500`, `tabular-nums`) + optional package power (`38.2 W`).
     - 60-sample `TelemetrySparkline` (`--signal-info` stroke shifting to `--signal-warn` >= 80% and `--signal-danger` >= 92% with subtle oklab fill, keeping Precision Cobalt `--accent` strictly action-only).
     - Compact `CoreUsageStrip` showing per-core load bars (adapts cleanly for 4 to 32+ logical threads using dense thin vertical bars with compositor-only `transform: scaleY(...)`).
  2. **Memory Instrument Surface:**
     - Header: `<h2>Memory</h2>` + `14.2 / 32.0 GB` (`tabular-nums`).
     - Hero metric: `44.4%` (`1.75rem`, `tabular-nums`) + `17.8 GB available`.
     - Single clean horizontal `<meter>` + 60-sample `TelemetrySparkline`.
  3. **GPU Instrument Surface:**
     - When `gpu != null`: Header shows short GPU name (truncated with `title` tooltip) + temperature (`54°C`, optional hotspot `65°C`). Hero metric: utilization `%` (or `—` if `HwinfoOnly` omits usage) + power (`W`). Clean VRAM `<meter>` (`3.2 / 12.0 GB` when available) + compact metadata row (`Core MHz`, `Mem MHz`, `Fan %`) + 60-sample `TelemetrySparkline`.
     - When `gpu == null`: Calm inline muted copy directly inside the GPU surface (zero nested bordered cards: "No NVIDIA GPU detected — direct GPU counters require an NVIDIA driver, or run HWiNFO64 for read-only GPU sensors").
- **FPS & Frame Pacing Strip (`FpsStrip`, grouped `--surface-raised` row below the 3-column grid):**
  - Left: `FPS Tracking` label + `Switch` (default Off = `Zero Cost · Off`) + active provider pill (`RTSS` or `PresentMon`).
  - Right / Content when enabled:
    - `Running`: Game executable chip (`cyberpunk2077.exe`), large tabular `118.4 FPS`, `8.45 ms`, `1% Low 94.2`, `0.1% Low 81.0` (display `—` if provider doesn't supply lows).
    - `WaitingForGame`: Calm muted readout ("Waiting for a 3D game or hardware-accelerated app...").
    - `IdlePaused`: "Paused after 2 min with no active game (zero overhead)" + **Resume** button.
    - `PermissionRequired`: Calm guidance explaining users can start RTSS (no admin needed) or add their Windows account to the `Performance Log Users` group for PresentMon.
    - `Unavailable` / `Error`: Concise reason + **Retry** button.
- **Hardware Identity & Exporter Strip (`HardwareFooter`, grouped hairline `divide-y` container):**
  - Row 1: Compact system identity (`CPU model · Xc/Yt · OS · Hostname · Uptime`).
  - Row 2: `Local Prometheus Exporter` — status dot (`Disabled` / `127.0.0.1:9464/metrics` / `Error`), one-click **Copy URL** when listening, and quick **Configure** link to Settings.
- **5-State Coverage:**
  - `disabled` → `ModuleStateView` Zero-Cost disabled well with **Enable Monitor** CTA.
  - `loading` → Layout-matching shimmer skeleton (`MonitorSkeleton`) matching the 3-column grid + FPS strip (zero spinners, zero layout jump).
  - `ready` → Live instrument grid.
  - `degraded` → Inline degraded banner + live available metrics below.
  - `error` → Structured `ErrorCode` alert + retry action.

#### 5.6.2 Live `MiniShell` (`src/app/windows/MiniShell.tsx`)

- Hydrates on mount with `commands.getAppBootstrap()` + `commands.getMonitorSnapshot()`.
- Subscribes to `events.monitorTelemetryEvent`, `events.monitorFpsEvent`, `events.moduleHealthEvent`, and `events.configUpdatedEvent`.
- Renders live `tabular-nums` slots inside the `560×64` transparent squircle pill:
  - `CPU` (`24%` + optional `62°C` when space allows)
  - `GPU` (`18%` + optional `54°C`, or `—` when absent)
  - `RAM` (`44%`)
  - `FPS` (live `118` when FPS running, `Idle` when waiting, omitted/muted `Off` when FPS disabled)
- `StatusDot` reflects live `monitor` module health (`running` / `degraded` / `disabled` / `error`).
- Removes the temporary `M3 Telemetry` badge.

#### 5.6.3 Settings & Command Palette Integration

- **`SettingsView.tsx`:**
  - Update `MODULE_META.monitor.description` to remove `.NET sidecar` wording (`"Hardware telemetry, read-only HWiNFO64 & ACPI sensors, native FPS tracking, Mini Mode, and local Prometheus exporter"`).
  - Add **Monitor & Exporter** grouped hairline section (controls `sensors_enabled`, `acpi_thermal_fallback`, `fps_enabled`, `prometheus_enabled`, `prometheus_port` with localhost-only `127.0.0.1` note, saving via `commands.updateMonitorConfig`).
  - Add **Self-Footprint Diagnostics** grouped hairline section (on-demand Refresh button calling `commands.getSelfDiagnostics()`, rendering Caliber host MB vs 50 MB budget, WebView2 MB, PresentMon child MB when active, and total tree MB in tabular numerals).
- **`commandParser.ts` & `PaletteShell.tsx`:**
  - Add `Monitor` commands when `monitorEnabled`:
    - `fps on` / `fps off` (toggles `setFpsTracking`)
    - `metrics on` / `metrics off` (toggles `prometheus_enabled` via `updateMonitorConfig`)
    - Keep existing `mini` and `open monitor`; if `monitor` is disabled and user searches `fps`/`metrics`/`monitor`, offer `Enable Monitor module`.

---

## 6. Verification & Testing Strategy

Every layer follows Caliber's 4-layer test pyramid (`docs/ENGINEERING_RULES.md`):

1. **Pure Rust Unit Tests (`cargo test`):**
   - `config.rs`: `v1`/`v2`/`v3`/`v4` → `v5` migration fixtures, `MonitorConfig::sanitized()` bounds clamping (interval `500..=5000`, port `>= 1024`).
   - `collector.rs`: `effective_cpu_frequency_mhz`, NVML mW→W / MHz conversions, graceful `None` GPU behavior.
   - `sensors.rs`: Full HWiNFO64 SHM binary parser suite (ported from Pulse: valid CPU/GPU mappings, version checks, truncation/overflow rejection, multiple GPU/CPU sensor labels) + `AcpiThermalFilter` tests (valid laptop temps, `27.85°C`/`26.85°C` BIOS stub rejection, frozen-counter detection across load swings, zone preference).
   - `fps/rtss.rs`: Full RTSSSharedMemoryV2 parser suite (ported from Pulse's `RtssSharedMemoryReaderTests.cs`: signature/version checks, foreground PID preference, 32-bit tick wrap-around, stale sample rejection, excluded processes, nullable 1%/0.1% lows).
   - `fps/presentmon.rs`: Binary candidate discovery order, CSV header/row parsing across PresentMon column variants, excluded process filtering, 1% low / 0.1% low aggregation math, stderr error classification (`access denied`, `already running`), 120s idle auto-stop transition.
   - `prometheus.rs`: Strictly enforces `127.0.0.1` bind (rejects `0.0.0.0`), `GET /metrics` `200` + `caliber_*` format, `HEAD /metrics` empty body, `404` unknown route, `405` POST, `400` malformed/chunked HTTP, `503` stale/missing snapshot, clean `StoppableThread` shutdown.
   - `core/diagnostics.rs`: Process-tree parent walk, cycle protection, role classification (`CaliberHost`, `WebView`, `PresentMon`), unrelated process exclusion, memory summing.
   - `core/platform/job_object.rs`: Real Windows integration test verifying dropping `Win32JobObject` terminates an assigned child process automatically.
   - `modules/monitor/mod.rs`: `Module::start()`/`stop()` idempotency, zero active workers after `stop()`, config update rollback when disk write fails, health state transitions.
2. **Property-Based Tests (`proptest` + `fast-check`):**
   - `proptest` fuzzing `parse_hwinfo_memory(&[u8])` and `parse_rtss_memory(&[u8], ...)` on arbitrary random byte slices (never panics, never allocates unbounded memory).
   - `proptest` fuzzing PresentMon CSV parser & aggregator (valid positive frame times always produce finite `0.1% low <= 1% low <= avg_fps`).
   - `fast-check` tests for `monitorFormatting.ts` (finite outputs, no `NaN`/`Infinity` strings for any valid or edge numeric input).
3. **Frontend Component & Hook Tests (`vitest`):**
   - `MonitorView.test.tsx`: Verifies all 5 UI states (`loading`, `ready`, `disabled`, `degraded` missing GPU / offline HWiNFO / ACPI badge, `error`), FPS toggle & resume, interval change.
   - `MiniShell.test.tsx`: Live telemetry + FPS event hydration, disabled/degraded indicator, close-to-hide.
   - `SettingsView` & `commandParser.test.ts`: Monitor/Prometheus settings, Self-Footprint Diagnostics refresh, `fps on`/`fps off`/`metrics on`/`metrics off` palette commands.
4. **All 9 Automated Quality Gates (Sequential) + Live Windows Desktop Smoke Test:**
   - Frontend: `pnpm typecheck`, `pnpm lint`, `pnpm test`, `pnpm build`, `pnpm verify:safe-bundle`
   - Rust: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` (incl. `ts_bindings_are_up_to_date`), `cargo build`
   - Crate license verification via `cargo metadata` against `src-tauri/deny.toml`
   - Live `pnpm tauri dev` smoke test: verify live CPU/RAM/GPU metrics, Mini Mode live pill, FPS toggle (RTSS or PresentMon + zero orphan process on quit), Prometheus `http://127.0.0.1:9464/metrics` scrape, Self-Footprint Diagnostics in Settings, and `720px` / `1040×640` layouts.

---

## 7. Open Decisions Left to the Builder

- Exact SVG dimensions, stroke opacities, and per-core bar column wrapping breakpoints inside `TelemetrySparkline` and `CoreUsageStrip` (within `DESIGN.md` tokens and `720px`/`1040px`/`1440px` budgets).
- Exact internal channel/condvar wiring used to wake `caliber-monitor-sampler` immediately when `ui_consumers_visible` flips from `false` to `true`.
- Exact modular split of `hwinfo_sensors` parsing helpers (single `sensors.rs` vs `sensors/{mod.rs, hwinfo.rs, acpi.rs}`) as long as all `unsafe` stays inside `core/platform/monitor.rs`.
