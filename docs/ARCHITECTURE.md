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
        Runtime["runtime/ (Windows, Tray, Single-Instance, Job Objects)"]
        subgraph Core["core/ (Shared Kernel)"]
            Reg["ModuleRegistry"]
            Bus["EventBus (broadcast)"]
            Cfg["AppConfig (Atomic + Versioned)"]
            Audit["AuditLog"]
            Err["AppError"]
            Plat["platform/ (Isolated Win32 unsafe)"]
        end
        subgraph Modules["modules/ (Vertical Slices)"]
            BM["monitor"]
            BP["power"]
            BPR["processes"]
            BH["hygiene"]
        end
    end

    Ext["External Read-Only & Sidecars (HWiNFO SHM, RTSS SHM, fps-sidecar, PresentMon)"]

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
├── docs/
│   ├── ARCHITECTURE.md               # This document
│   ├── ENGINEERING_RULES.md          # Design, implementation, testing, review, release rules
│   └── adr/                          # Architecture Decision Records
│       ├── README.md
│       ├── template.md
│       └── 0001-modular-workbench-architecture.md
├── src/                              # React 19 + TypeScript frontend
│   ├── app/                          # Shell, Navigation Rail, Command Palette, Window Router
│   ├── shared/
│   │   ├── ipc/                      # Generated typed bindings & event subscriptions
│   │   ├── ui/                       # Design tokens, primitives, state wrappers
│   │   └── hooks/                    # Shared hooks (window type, shortcuts, theme)
│   └── modules/                      # Lazy-loaded vertical slices (no cross-module imports)
│       ├── monitor/
│       ├── power/
│       ├── processes/
│       └── hygiene/
├── src-tauri/                        # Rust backend + Tauri v2 host
│   ├── capabilities/                 # Per-window least-privilege Tauri v2 capabilities
│   ├── sidecar/                      # .NET fps-sidecar + tests (ported from Pulse)
│   ├── vendor/                       # Vendored third-party assets & license provenance
│   └── src/
│       ├── main.rs                   # Thin entrypoint only
│       ├── lib.rs                    # App wiring & builder setup
│       ├── core/                     # Shared kernel (config, error, event_bus, module, audit, platform)
│       ├── modules/                  # Isolated vertical slices (monitor, power, processes, hygiene)
│       ├── ipc/                      # Thin Tauri commands + specta export
│       └── runtime/                  # Tray, windows, global shortcuts, shutdown, Job Objects
├── scripts/                          # PowerShell build, sidecar packaging, verification helpers
└── .github/workflows/                # CI quality gates & release packaging
```

## 3. Core Backend Primitives (`src-tauri/src/core/`)

### 3.1 `Module` Trait & `ModuleRegistry`
Every feature module implements a uniform lifecycle interface:

- `id(&self) -> ModuleId` (`monitor`, `power`, `processes`, `hygiene`)
- `start(&self, ctx: &ModuleContext) -> Result<(), AppError>`
- `stop(&self) -> Result<(), AppError>`
- `health(&self) -> ModuleHealth` (`Disabled`, `Running`, `Degraded { reason }`, `Error { code, message }`)

**Invariant:** A disabled module must hold **zero active threads, timers, sidecars, or OS hooks**. Toggling a module in Settings starts or stops it cleanly at runtime without restarting Caliber.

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

### 3.5 `AuditLog`
- Append-only rotating local JSONL (or SQLite table when query needs grow) at `%APPDATA%\Caliber\audit.jsonl`.
- Records every mutating action: `timestamp`, `module`, `action`, `target`, `dry_run`, `outcome`, `undo_hint`, `error_code`.
- Read-only telemetry polling is **never** written to `AuditLog`.

### 3.6 Isolated `platform/` Adapters
- All Win32 FFI (`windows` crate), shared-memory reads (HWiNFO64, RTSS), registry access, IP Helper APIs (`GetExtendedTcpTable` / `GetExtendedUdpTable`), `SetThreadExecutionState`, and Job Object calls live strictly inside `core/platform/` (or module-local `adapter.rs` depending on `core/platform/`).
- Business logic (parsers, filters, dry-run planners, idle state machines) depends only on pure Rust traits so it can be unit-tested deterministically without touching live OS state.

## 4. IPC & Contract Boundary

- **Contract-first generation:** Use `tauri-specta` (preferred for Tauri v2 typed commands + events) to generate `src/shared/ipc/bindings.ts` directly from Rust types and command signatures.
- **Thin IPC handlers:** Files in `src-tauri/src/ipc/` only deserialize/validate arguments, invoke a module or core service, and return `Result<T, AppError>`.
- **Frontend discipline:** Components and module hooks only import from `src/shared/ipc/`. Generated files are never hand-edited.

## 5. Multi-Window & Runtime Model

Caliber manages three distinct Tauri windows, each with minimal capabilities in `src-tauri/capabilities/`:

| Window Label | Purpose | Visibility & Lifecycle |
| :--- | :--- | :--- |
| `main` | Full modular workbench (Navigation Rail + active module + Settings + Audit Log) | Shown on launch (or tray-only if start-minimized); closing hides to tray |
| `mini` | Transparent, frameless, always-on-top compact telemetry overlay | Hidden until toggled from `monitor`, Command Palette, or tray |
| `palette` | Frameless, compact centered Command Palette triggered by global hotkey | Shown on hotkey (`Alt+Space`), auto-hides on blur/Escape/execution |

### Process Containment & Shutdown
- **Single Instance:** `tauri-plugin-single-instance` focuses the existing `main` window if Caliber is launched twice.
- **Windows Job Objects:** All child processes managed by Caliber (`fps-sidecar`, bundled `presentmon`) are assigned to a Win32 Job Object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. Even an abrupt crash guarantees zero orphan processes.
- **Graceful Shutdown:** Tray "Quit" or OS shutdown stops modules in reverse dependency order with bounded timeouts, restores `Keep Awake` execution state (`ES_CONTINUOUS`), stops the Prometheus exporter, and terminates sidecars cleanly.

## 6. Security & Privilege Model

1. **Standard User by Default:** Caliber runs without UAC elevation and without kernel drivers.
2. **Read-Only External Providers:** HWiNFO64 and RTSS shared memory are opened read-only; Caliber never installs, modifies, or launches them.
3. **Destructive Action Safeguards:**
   - Process termination refuses critical Windows system processes (PID 0/4, protected/system paths) and requires confirmation.
   - Cache/file cleanup always executes a **scan/preview** phase first, defaults to **Recycle Bin** (`trash` crate), validates canonical paths against allowlisted root scopes (preventing symlink/path-traversal escapes), and logs every deletion in `AuditLog`.
   - Startup disablement records the exact original registry/shortcut entry so the user can restore it cleanly.
4. **Localhost-Only Networking:** The optional Prometheus exporter binds strictly to `127.0.0.1` (default port `9464`) and refuses non-loopback binds unless an explicit future ADR introduces authenticated LAN mode.

## 7. Selective Porting Strategy from Pulse

Rather than rewriting proven Windows telemetry code from scratch, Milestone 3 ports vetted engines from `hardware-monitoring` (Pulse) into `modules/monitor/`:

| Pulse Component | Porting Disposition |
| :--- | :--- |
| `hwinfo_sensors.rs` (HWiNFO64 shared memory reader & mapping) | Port into `modules/monitor/hwinfo.rs` with `platform/` adapter & existing unit tests |
| `fps-sidecar` (.NET RTSS + PresentMon fallback) + `build-fps-sidecar.ps1` | Port intact into `src-tauri/sidecar/`, add Win32 Job Object containment in Rust host |
| `metrics.rs` + `metrics_http.rs` (Prometheus exporter) | Port into `modules/monitor/exporter.rs`, controlled by `AppConfig` instead of env-only toggle |
| `diagnostics.rs` (Pulse process-tree self-footprint) | Promote to `core/diagnostics.rs` so it monitors the entire Caliber process tree |
| Cosmos / Frost CSS tokens & instrument charts (`LedVuMeter`, `Sparkline`, `Mini Mode`) | Port design tokens into `src/shared/ui/` and charts into `src/modules/monitor/` |
| Ad-hoc `AppState` / `Result<_, String>` commands / single-page `Dashboard` | Replace cleanly with `ModuleRegistry`, `AppError`, `tauri-specta`, and the Modular App Shell |
