# Caliber 🧭 — A calibrated Windows workbench, minus the kernel drivers.

[![CI](https://img.shields.io/github/actions/workflow/status/luminsdev/caliber/ci.yml?branch=main&style=flat-square&label=ci)](https://github.com/luminsdev/caliber/actions/workflows/ci.yml)
![Platform Windows 10/11 x64](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D4?style=flat-square)
![Rust 1.93+](https://img.shields.io/badge/rust-1.93%2B-dea584?style=flat-square)
![Tauri v2](https://img.shields.io/badge/tauri-v2-24C8D8?style=flat-square)
[![License](https://img.shields.io/github/license/luminsdev/caliber?style=flat-square)](LICENSE)

Caliber is a local-first Windows desktop application for developers and power users that unifies hardware telemetry, power control, process and port inspection, and reversible disk hygiene inside one keyboard-driven workbench. It runs as a standard user with zero ring-0 kernel drivers, zero cloud accounts, and zero background threads for disabled modules.

## Install

Download the per-user Windows NSIS installer (`Caliber_<version>_x64-setup.exe`) and `SHA256SUMS.txt` from [GitHub Releases](https://github.com/luminsdev/caliber/releases). No UAC prompt is required (`currentUser` install mode).

> **SmartScreen & Checksum Verification:** Early open-source releases are **unsigned**, so Windows Defender SmartScreen may display *"Windows protected your PC"*. Before clicking **More info → Run anyway**, verify the downloaded installer against `SHA256SUMS.txt` in PowerShell:
>
> ```powershell
> Get-FileHash -Algorithm SHA256 ".\Caliber_<version>_x64-setup.exe"
> ```

To build from source on Windows 10/11 (x64) with the WebView2 Runtime, Node.js `>= 22.0.0`, `pnpm >= 10.0.0`, and Rust `>= 1.93` (MSVC toolchain):

```powershell
git clone https://github.com/luminsdev/caliber.git
cd caliber
pnpm install --frozen-lockfile
pnpm tauri dev
```

To build a local per-user NSIS installer:

```powershell
pnpm tauri build --bundles nsis
```

## Quick start

Once Caliber is running in the tray, press `Alt+Space` from anywhere in Windows to open the Command Palette:

```text
top cpu        # Jump straight to the highest-CPU processes
mode focus     # Start a reversible Focus session (restorable in 1 click)
port 3000      # Find which process owns TCP/UDP port 3000 and jump to it
tame chrome    # Apply reversible EcoQoS Efficiency Mode to background processes
lock C:\path   # Inspect which user-context process is locking a file or folder
awake 2h       # Keep Windows awake for 2 hours
clean safe     # Dry-run preview of zero-risk Tier 1 caches
calibrate      # Open the System Calibration checklist and posture overview
```

Close the main window (`Alt+F4` or titlebar close) to keep Caliber parked quietly in the system tray with an event-driven status menu; use `Exit Caliber` from the tray menu for a full shutdown. Turn on **Start when you sign in to Windows** in Settings to have it ready in the tray after every sign-in. Mutating actions support 1-click **Undo** from toasts and the Audit Log.

## Modules

Caliber is organized into four isolated vertical slices. Any module can be toggled off at runtime in **Settings** and releases all worker threads, timers, and OS handles immediately.

| Module | What it handles |
| :--- | :--- |
| **Monitor** | Live CPU/RAM/GPU telemetry, an interactive one-minute timetable plot with a per-channel table (now, average, peak, temperature, power), per-thread load, on-demand `Top Active` culprits, Commit Charge pressure, zero-write in-memory Flight Recorder (with local Markdown export), CPU package power from the Windows energy meter, read-only HWiNFO64 & filtered ACPI thermals, native Rust FPS engine (RTSS first, bundled MIT PresentMon fallback), always-on-top Mini Mode with CPU and GPU power, used/total memory, and click-through (`Ctrl+Alt+M`), and opt-in Prometheus exporter (`127.0.0.1:9464`). |
| **Power** | Timed or indefinite Keep Awake (`SetThreadExecutionState`), Windows Power Plan switching, Smart Idle actions with dry-run preview, laptop battery wattage/wear/cycles telemetry, and external sleep-lock detection. |
| **Processes** | Native Win32 process explorer with collapsible Process Tree, live per-process Disk I/O (`MB/s`), reversible `EcoQoS` Efficiency Mode (`Tame`/`Untame`), zero-driver File Lock Inspector (Windows Restart Manager), pinned-handle priority controls, graceful `Close` for apps with a window with `Terminate` as a separate choice, native Explorer reveal, and TCP/UDP Port Finder & Killer with each listener's command line and parent process. |
| **Hygiene** | **Clean Up**: 3-layer Cache Cleaner (Tier 1 safe caches with `%TEMP%` age guard, Tier 2 review caches, manifest-verified 7-kind Project Artifacts) with Recycle Bin default deletion and suggested project folders. **Space**: strictly read-only capacity of every fixed drive, Space Radar that ranks what fills the drive and shows what grew since an earlier scan, and a folder explorer that shows what is inside a large folder. **Startup**: Windows 11 `StartupApproved` & MSIX `StartupTask` Startup Manager, and on-demand Live Boot-Tax correlation. |

Across all modules, **Transactional Session Modes** (`focus`, `game`, `battery`, `present`) apply and restore multi-module presets with `active-session.json` crash recovery and *Manual Override Wins*, **executable 1-click Undo** reverses audited actions safely, the **event-driven tray and actionable MiniShell** reflect live status with zero extra polling, and **System Calibration** explains your Standard User posture and optional setup without Win32 jargon.

## Safety & architecture

- **Zero kernel drivers:** No `WinRing0`, `PawnIO`, or ring-0 components. Enforced in CI by `pnpm verify:safe-bundle`.
- **Standard User default:** Runs without UAC elevation. External HWiNFO64 and RTSS integrations are strictly read-only; bundled Intel PresentMon is contained in a Win32 Job Object and works as a standard user when your Windows account belongs to `Performance Log Users`.
- **Reversible, audited mutations:** Process termination, startup toggles, power switches, and disk cleanup follow `preview → confirm → execute → AuditLog`. Disk cleanup routes through the Windows Recycle Bin by default and validates canonical paths against junctions and symlinks.
- **Local-only state:** Configuration (`config.json`), audit history, and logs live under `%APPDATA%\Caliber\`. The optional Prometheus endpoint binds exclusively to `127.0.0.1`.

Deep-dive references live in the docs:

- [PRODUCT.md](PRODUCT.md) — Product scope, non-goals, and accessibility principles
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — Modular monolith layout, IPC contracts, and runtime lifecycle
- [docs/ENGINEERING_RULES.md](docs/ENGINEERING_RULES.md) — Implementation, testing, and release gates
- [docs/adr/README.md](docs/adr/README.md) — Architecture Decision Records
- [DESIGN.md](DESIGN.md) — Graphic Timetable visual system
- [SECURITY.md](SECURITY.md) — Security model and vulnerability reporting

## Development

Run the frontend and Rust quality gates sequentially from the repository root (`pnpm` only; PowerShell 5.1):

```powershell
pnpm typecheck; pnpm lint; pnpm test; pnpm build; pnpm verify:safe-bundle
cargo fmt --manifest-path src-tauri/Cargo.toml --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml
cargo build --manifest-path src-tauri/Cargo.toml
```

When Rust IPC command or event signatures change, regenerate `src/shared/ipc/bindings.ts` instead of editing it by hand:

```powershell
$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS
```

See [AGENTS.md](AGENTS.md), [docs/ENGINEERING_RULES.md](docs/ENGINEERING_RULES.md), and [CHANGELOG.md](CHANGELOG.md) for contributor invariants and release history.

## License

[MIT](LICENSE) — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for bundled third-party components and SHA-256 provenance.
