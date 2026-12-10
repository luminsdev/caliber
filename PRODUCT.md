# Product — Caliber

## Identity

- **Name:** Caliber
- **Category:** Local-first Windows System Workbench (Desktop Application)
- **Distribution Model:** Personal daily driver first; open-source ready from day one.
- **Lineage:** Clean-room evolution and rebrand of Pulse (hardware telemetry), expanding from passive monitoring into safe, everyday Windows system control and hygiene.

## Users

Caliber is built for Windows developers, power users, and PC enthusiasts who want one fast, trustworthy instrument to understand what their machine is doing and act on it immediately — without installing kernel drivers, cloud accounts, adware, or five fragmented tray utilities.

## Product Purpose

Windows natively hides or scatters everyday operational controls across Task Manager, Resource Monitor, `netstat`, Power Options, Registry Run keys, and ad-hoc PowerShell commands.

Caliber unifies **real-time system awareness** with **safe, reversible Windows controls** under a single keyboard-friendly workbench:

1. **Observe accurately** without overhead or kernel-driver risk.
2. **Act immediately** from a global Command Palette or focused module view.
3. **Stay clean and reversible** — every system change is transparent, previewed, and logged.

## Brand Personality

**Precise, technical, and calm.** Caliber should feel like a calibrated engineering instrument — high signal, dense where telemetry demands it, never theatrical, noisy, or alarmist.

## Explicit Non-Goals (Anti-References)

Caliber will **not** become:

- **A kernel-level overclocking, undervolting, or fan-curve tool** (e.g., MSI Afterburner, FanControl, ThrottleStop). No bundled WinRing0 or ring-0 drivers; anti-cheat and Windows Defender cleanliness are non-negotiable.
- **A "PC booster", registry cleaner, or placebo RAM optimizer** (e.g., CCleaner-style scareware). Every cleanup item must map to real, verifiable disk paths.
- **A catch-all productivity suite** competing with Microsoft PowerToys (no color pickers, image resizers, or bulk file renamers unrelated to system control).
- **A cloud-connected or telemetry-collecting app.** Zero background phone-home, zero accounts, zero analytics.

## v1.0 Scope

Caliber v1.0 locks on **four cohesive modules** plus **three cross-cutting shell capabilities**:

### Core Modules (v1.0)

| Module | Purpose | Primary Capabilities |
| :--- | :--- | :--- |
| **`monitor`** | Live hardware & FPS telemetry *(ported from Pulse)* | CPU/RAM/GPU metrics (`sysinfo` + PDH + NVML), read-only HWiNFO64 shared-memory sensor enrichment + filtered ACPI thermal fallback, native Rust FPS engine (RTSS first, bundled PresentMon fallback), transparent always-on-top Mini Mode, opt-in local Prometheus exporter (`127.0.0.1:9464`), self-footprint diagnostics |
| **`power`** | Everyday power & awake control | Keep Awake (timed presets or indefinite via `SetThreadExecutionState`), Windows Power Plan switcher (Balanced / High Performance / Power Saver), Smart Idle action (auto sleep/display-off after sustained low CPU & network) |
| **`processes`** | Actionable process & port control | Process explorer (PID, executable path, command line, process tree, CPU priority adjustment), **Port Finder & Killer** (inspect TCP/UDP listening ports, resolve owning process, open folder, terminate with confirmation) |
| **`hygiene`** | Honest disk & startup maintenance | **Dev & System Cache Cleaner** (Windows Temp, DirectX/GPU shader caches, `pnpm`/`npm`/`cargo`/`pip`/`NuGet` caches, stale `node_modules` / `target` scanner; dry-run preview + Recycle Bin default), **Startup Manager** (`HKCU`/`HKLM` Run keys & Startup folders with reversible disable/restore) |

### Cross-Cutting Shell Capabilities (v1.0)

- **Command Palette:** Global hotkey (configurable, default `Alt+Space`) for instant keyboard actions (`port 3000`, `awake 2h`, `power high`, `mini`, `clean cargo`).
- **Persistent Settings:** Versioned JSON configuration in `%APPDATA%\Caliber\config.json` with per-module enable/disable toggles (**disabled module = zero background threads and zero CPU**).
- **Local Action Audit Log:** Human-readable log of every mutating system action (process termination, priority change, power plan switch, startup toggle, file cleanup) with timestamps, targets, outcomes, and undo context where applicable.

## Post-v1.0 Evolution Roadmap (5-Wave Architecture)

With the four v1.0 core modules implemented, post-Milestone-3 evolution follows a compounding **5-Wave Roadmap** governed by [ADR-0004](docs/adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md) and detailed in [docs/ROADMAP.md](docs/ROADMAP.md) (*Observe Causally -> Intervene Non-Destructively -> Undo Atomically*, calibrated primarily for Windows 10/11 laptops without sacrificing desktop depth):

1. **Wave 1 — Causal `Monitor` -> `Processes` Bridge:** On-demand `Top Active` process-tree rollup in `Monitor`, clickable FPS game jump, contextual sorting/spotlighting in `Processes`, and `top cpu` / `top ram` in `Alt+Space`.
2. **Wave 2 — Non-Destructive Control & Lock Rescue:** Per-PID Disk I/O (`GetProcessIoCounters`), reversible Windows `EcoQoS` process taming (`tame <app>`), and zero-driver File & Folder Lock Inspection via Windows Restart Manager (`Rstrtmgr.dll`, `lock <path>`, and `Hygiene` locked-file handoffs).
3. **Wave 3 — Bottleneck Intelligence, Laptop Energy & Win11 Startup Ledger:** Windows Commit Charge telemetry (`K32GetPerformanceInfo`) + `< 256 KB` zero-disk-write **In-Memory Incident Flight Recorder** (permanently replacing continuous SQLite telemetry logging), Standard-User laptop battery wattage/wear & external sleep-lock detection, and Windows 11 `StartupApproved`/MSIX parity with live Boot-Tax attribution.
4. **Wave 4 — Executable 1-Click `AuditLog` Undo & Transactional Session Modes:** Structured `UndoAction` rollback tokens powering atomic, crash-recoverable `Focus / Game / Battery / Presentation` Session Modes (`active-session.json`) and event-driven Tray/`MiniShell` ergonomics.
5. **Wave 5 — First-Run System Calibration & Readiness:** Re-openable readiness checklist verifying `Alt+Space`, optional HWiNFO64 / `Performance Log Users` FPS setup, Hygiene scan roots, and the live *Observe -> Act -> Undo* loop prior to broad `v1.0.0` release.

## Design & Accessibility Principles

- **Live status without noise:** Calm graphite/frost instrument aesthetics (continuing Pulse's Cosmos/Frost surface vocabulary); avoid decorative card grids, SaaS marketing chrome, or animations that obscure live values.
- **First-class degraded states:** Every module must explicitly model `loading`, `ready`, `empty`, `degraded` (missing GPU, HWiNFO offline, permission-limited), and `error` states with actionable guidance.
- **Keyboard-first & accessible:** Full keyboard navigation, readable contrast, non-color-only critical indicators, tabular numerals (`tabular-nums`) for live numbers, and reduced-motion-safe transitions.
- **Self-accountability:** Caliber continuously measures its own process tree footprint and exposes it in Settings/Diagnostics.
