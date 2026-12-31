# Architecture — Caliber

This document defines the target architecture for Caliber. It is the authoritative technical reference for repository layout, module boundaries, IPC contracts, platform isolation, and runtime safety.

## 1. Architectural Style

Caliber is a **Modular Monolith organized by Vertical Slices** on top of **Tauri v2 (Rust backend) + React 19 (TypeScript frontend)**:

- **Rust owns all system state, OS integration, background workers, safety checks, persistence, and auditing.** The frontend never owns critical background loops because webview windows may be hidden or suspended in the tray.
- **React owns presentation, navigation, interaction state, and keyboard workflows.**
- **Vertical slices stay symmetrical:** every domain capability (`monitor`, `power`, `processes`, `hygiene`) exists as an isolated module in both `src-tauri/src/modules/<id>/` and `src/modules/<id>/`.

```mermaid
flowchart TB
    subgraph Frontend["Frontend (React 19 + TypeScript)"]
        Shell["App Shell (Rail, Router, Palette, Settings)"]
        FM["modules/monitor"]
        FP["modules/power"]
        FPR["modules/processes"]
        FH["modules/hygiene"]
        IPCClient["shared/ipc (Generated Typed Client)"]
    end

    subgraph Backend["Backend (Tauri v2 + Rust)"]
        IPC["ipc/ (Thin Command Handlers)"]
        Runtime["runtime/ (Windows, Tray, Single-Instance, Undo, Sessions)"]
        subgraph Core["core/ (Shared Kernel)"]
            Reg["ModuleRegistry"]
            Bus["EventBus (broadcast)"]
            Cfg["AppConfig (Atomic + Versioned v6)"]
            Audit["AuditLog"]
            Diag["diagnostics (Self-Footprint)"]
            Err["AppError"]
            Plat["platform/ (Isolated Win32 unsafe, Job Objects)"]
        end
        subgraph Modules["modules/ (Vertical Slices)"]
            BM["monitor (Collector, Sensors, FPS, Prometheus)"]
            BP["power"]
            BPR["processes"]
            BH["hygiene"]
        end
    end

    Ext["External Read-Only & Contained Tools (HWiNFO SHM, RTSS SHM, NVML, PresentMon)"]

    Shell --> FM & FP & FPR & FH
    FM & FP & FPR & FH --> IPCClient
    IPCClient <--> IPC
    IPC --> Reg & Cfg & Audit
    IPC --> BM & BP & BPR & BH
    BM & BP & BPR & BH --> Bus & Audit & Err & Plat
    BM <--> Ext
    Runtime --> Reg & Bus
```

## 2. Target Repository Layout

```text
caliber/
├── AGENTS.md                         # High-signal agent contract & routing map
├── PRODUCT.md                        # Product identity, scope, anti-goals, UX principles
├── THIRD_PARTY_NOTICES.md            # Vendored third-party license notices & SHA-256 provenance
├── docs/
│   ├── ARCHITECTURE.md               # This document
│   ├── ENGINEERING_RULES.md          # Design, implementation, testing, review, release rules
│   └── adr/                          # Architecture Decision Records
│       ├── README.md
│       ├── template.md
│       ├── 0001-modular-workbench-architecture.md
│       ├── 0002-three-tier-hygiene-and-space-radar.md
│       ├── 0003-native-rust-monitor-and-fps-containment.md
│       ├── 0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md
│       ├── 0005-verified-in-app-update-installer.md
│       └── 0006-read-only-space-explorer-and-cancellable-scans.md
├── src/                              # React 19 + TypeScript frontend
│   ├── app/                          # Shell, Navigation Rail, Command Palette, MiniShell, Settings, Window Router
│   ├── shared/
│   │   ├── ipc/                      # Generated typed bindings & event subscriptions
│   │   ├── ui/                       # Design tokens, primitives, state wrappers
│   │   └── hooks/                    # Shared hooks (window type, shortcuts, theme)
│   └── modules/                      # Lazy-loaded vertical slices (no cross-module imports)
│       ├── monitor/                  # MonitorView, useMonitorState, sparklines, CoreUsageStrip, FpsStrip
│       ├── power/
│       ├── processes/
│       └── hygiene/
├── src-tauri/                        # Rust backend + Tauri v2 host
│   ├── capabilities/                 # Per-window least-privilege Tauri v2 capabilities
│   ├── vendor/
│   │   └── presentmon/               # Vendored MIT Intel PresentMon-2.4.1-x64.exe + LICENSE (staged via bundle.resources)
│   ├── windows/                      # NSIS uninstaller hook
│   └── src/
│       ├── main.rs                   # Thin entrypoint only
│       ├── lib.rs                    # App wiring & builder setup
│       ├── core/                     # Shared kernel (atomic_io, audit, config, diagnostics, error, event_bus, module, stoppable_thread, updates)
│       │   └── platform/             # Isolated Win32 unsafe adapters (hygiene, icons, job_object, monitor, power, processes, updates, webview)
│       ├── modules/                  # Isolated vertical slices
│       │   ├── monitor/              # types.rs, collector.rs, sensors.rs, prometheus.rs, fps/{mod.rs, rtss.rs, presentmon.rs}
│       │   ├── power/
│       │   ├── processes/
│       │   └── hygiene/
│       ├── ipc/                      # Thin Tauri commands + specta export
│       └── runtime/                  # Tray, windows, global shortcuts, sign-in launch, undo, transactional sessions, shutdown
├── scripts/                          # PowerShell safe-bundle & build verification helpers
└── .github/workflows/                # CI quality gates & release packaging
```

## 3. Core Backend Primitives (`src-tauri/src/core/`)

### 3.1 `Module` Trait & `ModuleRegistry`
Every feature module implements a uniform lifecycle interface:

- `id(&self) -> ModuleId` (`monitor`, `power`, `processes`, `hygiene`)
- `start(&self, ctx: &ModuleContext) -> Result<(), AppError>`
- `stop(&self) -> Result<(), AppError>`
- `health(&self) -> ModuleHealth` (`Disabled`, `Running`, `Degraded { reason }`, `Error { code, message }`)

**Invariant:** A disabled module must hold **zero active threads, timers, child processes, or OS hooks**. Toggling a module in Settings starts or stops it cleanly at runtime without restarting Caliber.

**Invariant:** `stop()` must not wait for long work to finish on its own. `hygiene` signals running scans and cleanups to end before it waits for them. Work that `stop()` waits for must never wait for the main thread, because `stop()` runs there when Caliber exits.

### 3.2 Internal `EventBus`
- Single producer per telemetry stream. For example, `monitor` publishes merged `TelemetrySnapshot` samples onto the internal bus.
- Downstream consumers (frontend `system-stats` bridge, optional Prometheus exporter, `power` Smart Idle watcher, future v1.1 alert/session engines) subscribe to the bus rather than spawning independent polling loops.
- Slow subscribers must drop old ticks rather than blocking producers (bounded broadcast/watch channels).

### 3.3 `AppConfig` (Versioned Atomic Persistence)
- Stored at `%APPDATA%\Caliber\config.json` (never inside the repository or executable directory).
- Contains an explicit `schema_version: u32` and deterministic forward migration functions (`v1 -> v2 -> ...`).
- **Atomic writes:** serialize to `config.json.tmp` → flush/sync → rename over `config.json`.
- **Corruption recovery:** if parsing fails on startup, preserve the damaged file as `config.json.corrupt.<timestamp>`, load safe defaults, and surface a non-fatal notice to the user.

### 3.4 Structured `AppError`
- Built with `thiserror` and serialized across IPC as a stable structured payload:
  `{ code: ErrorCode, category: "user" | "permission" | "unavailable" | "internal", message: string, detail?: string, recoverable: boolean }`.
- Prevents fragile string-matching on error text in the frontend and keeps raw OS errors mapped cleanly to user-actionable guidance.

### 3.5 `AuditLog` & Executable Undo
- Append-only rotating local JSONL at `%APPDATA%\Caliber\audit.jsonl` (rotated to `audit.1.jsonl`, backed by a bounded 500-entry in-memory ring cache).
- Records every mutating action: `id`, `timestamp`, `module`, `action`, `target`, `dry_run`, `outcome`, `undo_hint`, backward-compatible `undo_action: Option<UndoAction>`, `undoes_entry_id: Option<String>`, and `error_code`.
- Executing 1-click Undo dispatches through `runtime/undo.rs` (`AppRuntime::execute_undo_action` / `undo_audit_entry`) without mutating historical lines—appending a linked undo record (`undoes_entry_id`) while preserving strict module isolation, Zero-Cost disabled checks, and `PinnedProcessIdentity` anti-PID-reuse verification.
- Read-only telemetry polling is **never** written to `AuditLog`.

### 3.6 Isolated `platform/` Adapters & Self-Footprint Diagnostics
- All Win32 FFI (`windows` crate), PDH performance counters, shared-memory reads (HWiNFO64, RTSS), registry access, IP Helper APIs (`GetExtendedTcpTable` / `GetExtendedUdpTable`), `SetThreadExecutionState`, and Job Object calls live strictly inside `core/platform/` (including `core/platform/job_object.rs` and `core/platform/monitor.rs`).
- Business logic (parsers, filters, dry-run planners, FPS calculators, idle state machines) depends only on pure Rust traits so it can be unit-tested deterministically without touching live OS state.
- `core/diagnostics.rs` samples Caliber's own process tree (main Rust host, WebView2 children, and any contained `PresentMon` child) to surface live CPU and working-set self-footprint telemetry in Settings.
- `core/updates.rs` + `core/platform/updates.rs` provide strictly user-initiated GitHub Releases checks and verified in-app updates over Windows WinHTTP (automatic proxy support, HTTPS-only redirect validation, bounded payload caps, strict release/asset URL allowlists). When a newer release publishes both `Caliber_<version>_x64-setup.exe` and its Minisign `.exe.sig` signature, Caliber streams the installer into `%TEMP%\Caliber\updates\`, verifies the Ed25519 signature and signed `version:`/`file:` trusted comments via `minisign-verify` ([ADR-0005](adr/0005-verified-in-app-update-installer.md)), launches the per-user NSIS installer with `/P /UPDATE /R` from the staging directory (preserving `AppRuntime` and removing the staged file if launch fails), records an `AuditLog` entry, shuts down `AppRuntime` cleanly, and exits. Releases without a matching `.exe.sig` fall back to opening the validated GitHub Releases URL in the default browser.

## 4. IPC & Contract Boundary

- **Contract-first generation:** Use `tauri-specta` (preferred for Tauri v2 typed commands + events) to generate `src/shared/ipc/bindings.ts` directly from Rust types and command signatures.
- **Thin IPC handlers:** Files in `src-tauri/src/ipc/` only deserialize/validate arguments, invoke a module or core service, and return `Result<T, AppError>`.
- **Cancellable scans:** The caller gives `scan_hygiene_caches` a scan id. `cancel_hygiene_scan` ends that scan, which then returns the locations it finished and is marked `incomplete`. `HygieneScanProgressEvent` reports counts and newly finished rows at most five times per second while `main` is visible. The command result stays authoritative because a suspended WebView2 misses events. One scan measures either Clean Up or Space, so each tab keeps its own results, progress, and Cancel.
- **Folder explorer:** `analyze_hygiene_folder` runs as one more cancellable scan and keeps the folder totals of a single tree in memory, up to 250,000 folders. `list_hygiene_folder` answers from that index and reads only the largest files of the opened folder from disk. The index is freed by `close_hygiene_folder_analysis`, by the next analysis, and by `stop()`. `validate_explorer_root` accepts personal folders because nothing here can modify them, so no cleanup path may use it.
- **Space history:** A complete Space scan writes `%APPDATA%\Caliber\space-history.json` once, with the size of every measured location. The file keeps two scans: the latest one, and the one that sizes are compared with. The latest scan takes over that role after a day, so measuring twice in a row does not hide a month of growth. Canceled scans are compared but not kept. A damaged file counts as no earlier scan and is replaced by the next complete one.
- **Frontend discipline:** Components and module hooks only import from `src/shared/ipc/`. Generated files are never hand-edited.

## 5. Multi-Window & Runtime Model

Caliber manages three distinct Tauri windows, each with minimal capabilities in `src-tauri/capabilities/`:

| Window Label | Purpose | Visibility & Lifecycle |
| :--- | :--- | :--- |
| `main` | Full modular workbench (Navigation Rail + active module + Settings + Audit Log) | Shown on launch (or tray-only if start-minimized or started at sign-in); closing hides to tray; synchronizes WebView2 controller visibility on hide/minimize/restore, suspends via `TrySuspend` after 10s hidden, and resumes/resyncs missed state snapshots on restore |
| `mini` | Transparent, frameless, always-on-top compact telemetry overlay | Created lazily on demand when toggled from `monitor`, Command Palette, or tray; persists bounds to `mini-window.json` and destroys immediately on dismissal. Click-through is runtime state in `runtime/windows.rs`, never persisted: every open starts clickable, and its global shortcut (`Ctrl+Alt+M`, or `Alt+Shift+M` when another app owns the first) is registered only while the window exists |
| `palette` | Frameless, compact centered Command Palette triggered by global hotkey | Created lazily on first open (`Alt+Space`/titlebar/tray), hides its WebView2 controller on blur/Escape/execution, and destroys automatically after 5 minutes of inactivity |

The interface size from Settings is a view preference of `main` and `palette`. `useInterfaceScale` stores it in the WebView storage that both share and applies it with `setZoom`, so only these two windows have `core:webview:allow-set-webview-zoom`. It is not part of `config.json`.

### Process Containment & Shutdown
- **Single Instance:** `tauri-plugin-single-instance` focuses the existing `main` window if Caliber is launched twice, unless the second launch comes from Windows at sign-in. `AppRuntime` starts as a plugin right after it, so the second launch ends before it reads `config.json` or starts a module.
- **Failed start (`runtime/startup_error.rs`):** An error before the first window opens a native message box with the reason and the data folder. A start at sign-in only writes it to the log.
- **Launch at Sign-in (`runtime/sign_in.rs`):** The per-user `Run` value `Caliber` starts the executable with `--background`, which always stays in the tray. The setting is not copied into `config.json`: its state is read from the `Run` value and from `StartupApproved`, where Task Manager and Startup Manager keep "disabled". The NSIS uninstaller removes both values (`windows/installer-hooks.nsh`), and updates keep them.
- **Native Rust FPS Engine & Win32 Job Objects:** Caliber contains **zero `.NET` runtime or `fps-sidecar` binary**. The FPS engine lives natively in `src-tauri/src/modules/monitor/fps/` (`mod.rs`, `rtss.rs`, `presentmon.rs`): it prefers read-only RTSS shared memory and, when PresentMon fallback is active, spawns the vendored MIT Intel `PresentMon-2.4.1-x64.exe` (`src-tauri/vendor/presentmon/`, staged via Tauri `bundle.resources`). Every spawned `PresentMon` process is immediately assigned to a Win32 Job Object (`core/platform/job_object.rs`) configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. Even an abrupt host crash guarantees zero orphaned `PresentMon` processes.
- **Graceful Shutdown:** Tray "Quit" or OS shutdown stops modules in reverse dependency order with bounded timeouts, restores `Keep Awake` execution state (`ES_CONTINUOUS`), stops the localhost Prometheus exporter, and terminates/closes the `PresentMon` Job Object cleanly. An active session's `active-session.json` is intentionally left intact on shutdown so the next launch can offer explicit baseline restoration or keeping current state.

### 5.1 Transactional Session Modes (`runtime/session.rs`)
- **Orchestration & Lock Hierarchy:** `SessionEngine` runs synchronously inside `AppRuntime` under the top-level `session_lock` (`session_lock -> hotkey_update_lock -> config_write_lock -> ModuleRegistry.transition_lock -> module locks`), coordinating `power`, `monitor`, and `processes` without breaking sibling module isolation or auto-starting disabled modules (disabled modules record `Skipped` knobs, preserving Zero-Cost).
- **Atomic Baseline Journal & Rollback:** Starting a mode (`focus`, `game`, `battery`, `present`) captures the pre-session baseline as typed `UndoAction` entries and persists `%APPDATA%\Caliber\active-session.json` atomically via `core/atomic_io.rs` (rolling back live OS mutations immediately if persistence fails). Ending a session or restoring a recovered baseline delegates to `AppRuntime::execute_undo_action` (`SwitchPowerPlan`, `StopKeepAwake`, `StartKeepAwake`, `SetFpsTracking`, `UntameProcesses`).
- **Manual Override Wins:** Mutating power plans, Keep Awake, FPS tracking, or Efficiency mode while a session is `Active` or `Recovered` routes through thin `AppRuntime` facades that synchronously mark overlapping session knobs `Overridden`, ensuring session teardown never reverts explicit user overrides.
- **Crash Recovery:** On startup, `active-session.json` is validated (rejecting reparse points and quarantining corrupt files to `active-session.json.corrupt.<timestamp>`), reconciled against ephemeral `Keep Awake` state and living pinned PIDs, and surfaced as `Recovered` only when persistent restorable knobs remain. Per-mode Efficiency mode app lists (`tameApps`, empty by default, capped at 16 per mode) are stored in `AppConfig` v6.

## 6. Security & Privilege Model

1. **Standard User by Default:** Caliber runs without UAC elevation and without kernel drivers.
2. **Read-Only External Providers:** HWiNFO64 and RTSS shared memory are opened read-only; Caliber never installs, modifies, or launches them.
3. **Destructive Action Safeguards:**
   - Process termination refuses critical Windows system processes (PID 0/4, protected/system paths) and requires confirmation.
   - Close requests (`core/platform/app_windows.rs`) pass the same guard, then post `WM_CLOSE` to the visible, unowned, titled windows of the pinned process. Desktop, taskbar, and Store app frame windows are left out, and a window that waits for a dialog is not asked. A close request never turns into a termination.
   - Cache/file cleanup always executes a **scan/preview** phase first, defaults to **Recycle Bin** (`trash` crate), validates canonical paths against allowlisted root scopes (preventing symlink/path-traversal escapes), and logs every deletion in `AuditLog`.
   - Startup disablement records the exact original registry/shortcut entry so the user can restore it cleanly.
4. **Localhost-Only Networking:** The optional Prometheus exporter binds strictly to `127.0.0.1` (default port `9464`) and refuses non-loopback binds unless an explicit future ADR introduces authenticated LAN mode.

## 7. Selective Porting Strategy from Pulse

Milestone 3 selectively ported proven Windows telemetry capabilities from `hardware-monitoring` (Pulse) directly into native Rust `src-tauri/src/modules/monitor/` (per [ADR-0003](adr/0003-native-rust-monitor-and-fps-containment.md)), eliminating the `.NET` sidecar runtime entirely:

| Pulse Component | Milestone 3 Disposition in Caliber |
| :--- | :--- |
| Core CPU/RAM/GPU/Disk/Network telemetry | Native Rust `modules/monitor/{types.rs, collector.rs}` + `core/platform/monitor.rs` (PDH boost clock and `Energy Meter` CPU package power, NVML GPU metrics that are read, and NVML that is loaded, only while Windows reports the GPU as awake for some seconds, bounded history ring) |
| `hwinfo_sensors.rs` (HWiNFO64 shared memory reader & mapping) | Native Rust `modules/monitor/sensors.rs` + `core/platform/monitor.rs` read-only HWiNFO64 SHM adapter with filtered ACPI thermal fallback |
| `fps-sidecar` (.NET RTSS + PresentMon fallback) | Replaced with native Rust `modules/monitor/fps/{mod.rs, rtss.rs, presentmon.rs}` (zero `.NET` / zero `src-tauri/sidecar/`): read-only RTSS SHM + vendored MIT `PresentMon-2.4.1-x64.exe` (`src-tauri/vendor/presentmon/`, staged via `bundle.resources`) contained by `core/platform/job_object.rs` |
| `metrics.rs` + `metrics_http.rs` (Prometheus exporter) | Native Rust `modules/monitor/prometheus.rs` (`127.0.0.1`-only HTTP exporter using `httparse`, controlled by `AppConfig` v5) |
| `diagnostics.rs` (Pulse process-tree self-footprint) | Promoted to `core/diagnostics.rs` monitoring the entire Caliber process tree and surfaced in Settings |
| Telemetry widgets & Mini Mode overlay | `src/modules/monitor/` (`MonitorView`, `TelemetryScope`, `ChannelTable`, `FocusLens`, `HardwareStatusBar`) + live `MiniShell` |
| Ad-hoc `AppState` / `Result<_, String>` commands / single-page `Dashboard` | Replaced cleanly with `ModuleRegistry`, `AppError`, `tauri-specta`, and the Modular App Shell |
