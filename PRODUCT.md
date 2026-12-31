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
| **`monitor`** | Live hardware & FPS telemetry *(ported from Pulse)* | CPU/RAM/GPU metrics (`sysinfo` + PDH + NVML), CPU package power (Windows energy meter), read-only HWiNFO64 shared-memory sensor enrichment + filtered ACPI thermal fallback, native Rust FPS engine (RTSS first, bundled PresentMon fallback), transparent always-on-top Mini Mode, opt-in local Prometheus exporter (`127.0.0.1:9464`), self-footprint diagnostics |
| **`power`** | Everyday power & awake control | Keep Awake (timed presets or indefinite via `SetThreadExecutionState`), Windows Power Plan switcher (Balanced / High Performance / Power Saver), Smart Idle action (auto sleep/display-off after sustained low CPU & network) |
| **`processes`** | Actionable process & port control | Process explorer (PID, executable path, command line, process tree, CPU priority adjustment), **Port Finder & Killer** (inspect TCP/UDP listening ports, resolve owning process with its command line and parent, jump to its process row, open folder), **Close before Terminate** (ask an app with a window to close so it can offer to save, wait for it, and terminate only on a separate confirmation) |
| **`hygiene`** | Honest disk & startup maintenance | **Dev & System Cache Cleaner** (Windows Temp, DirectX/GPU shader caches, `pnpm`/`npm`/`cargo`/`pip`/`NuGet` caches, stale `node_modules` / `target` scanner; dry-run preview + Recycle Bin default), **Space** (drive capacity, the largest folders, what is inside them, and what grew since an earlier scan, strictly read-only), **Startup Manager** (`HKCU`/`HKLM` Run keys & Startup folders with reversible disable/restore) |

### Cross-Cutting Shell Capabilities (v1.0)

- **Command Palette:** Global hotkey (configurable, default `Alt+Space`) for instant keyboard actions (`port 3000`, `awake 2h`, `power high`, `mini`, `clean cargo`).
- **Persistent Settings:** Versioned JSON configuration in `%APPDATA%\Caliber\config.json` with per-module enable/disable toggles (**disabled module = zero background threads and zero CPU**).
- **Launch at Sign-in:** Opt-in per-user startup entry that opens Caliber in the tray. Windows holds the setting, so Task Manager, Startup Manager, and Settings always agree.
- **Local Action Audit Log:** Human-readable log of every mutating system action (process close request and termination, priority change, power plan switch, startup toggle, file cleanup) with timestamps, targets, outcomes, and undo context where applicable.

## Shipped Since the Core Modules

The causal workbench defined in [ADR-0004](docs/adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md) (*Observe Causally -> Intervene Non-Destructively -> Undo Atomically*) shipped in `v1.0.0` and extends the core scope above:

- **Causal diagnostics:** `Top Active` process rollups that link Monitor to Processes, Commit Charge telemetry, and a zero-disk-write in-memory Flight Recorder.
- **Non-destructive control:** Per-process Disk I/O, reversible Efficiency Mode, and a zero-driver File & Folder Lock Inspector.
- **Laptop and startup insight:** Battery wattage and wear, external sleep-lock detection, and Windows 11 startup parity with live Boot-Tax attribution.
- **Reversible workflows:** 1-click Audit Log Undo, crash-recoverable Session Modes, and an actionable tray and Mini Mode.
- **First-run readiness:** A re-openable System Calibration checklist.

Later `v1.1.x` releases added user-initiated, signature-verified in-app updates ([ADR-0005](docs/adr/0005-verified-in-app-update-installer.md)) and reduced the WebView2 memory footprint.

The next release scope, unscheduled candidates, and evaluated anti-features are tracked in [docs/ROADMAP.md](docs/ROADMAP.md).

## Design & Accessibility Principles

- **Live status without noise:** One quiet instrument look where color belongs to readings, states, and the next action ([DESIGN.md](DESIGN.md)); avoid decorative card grids, SaaS marketing chrome, or animations that obscure live values.
- **First-class degraded states:** Every module must explicitly model `loading`, `ready`, `empty`, `degraded` (missing GPU, HWiNFO offline, permission-limited), and `error` states with actionable guidance.
- **Keyboard-first & accessible:** Full keyboard navigation, readable contrast, non-color-only critical indicators, tabular numerals (`tabular-nums`) for live numbers, and reduced-motion-safe transitions.
- **Self-accountability:** Caliber measures the footprint of its own process tree on request and shows it in Settings.
