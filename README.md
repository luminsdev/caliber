# Caliber 🧭 — A calibrated Windows workbench, minus the kernel drivers.

[![CI](https://img.shields.io/github/actions/workflow/status/luminsdev/caliber/ci.yml?branch=main&style=flat-square&label=ci)](https://github.com/luminsdev/caliber/actions/workflows/ci.yml)
![Platform Windows 10/11 x64](https://img.shields.io/badge/platform-Windows%2010%2F11%20x64-0078D4?style=flat-square)
![Rust 1.92+](https://img.shields.io/badge/rust-1.92%2B-dea584?style=flat-square)
![Tauri v2](https://img.shields.io/badge/tauri-v2-24C8D8?style=flat-square)
[![License](https://img.shields.io/github/license/luminsdev/caliber?style=flat-square)](LICENSE)

Caliber is a local-first Windows desktop application for developers and power users that unifies hardware telemetry, power control, process and port inspection, and reversible disk hygiene inside one keyboard-driven workbench. It runs as a standard user with zero ring-0 kernel drivers, zero cloud accounts, and zero background threads for disabled modules.

## Install

Caliber builds from source on Windows 10/11 (x64) with the WebView2 Runtime, Node.js `>= 22.0.0`, `pnpm >= 10.0.0`, and Rust `>= 1.92` (MSVC toolchain).

```powershell
git clone https://github.com/luminsdev/caliber.git
cd caliber
pnpm install --frozen-lockfile
pnpm tauri dev
```

To build a local per-user NSIS installer (no UAC prompt required):

```powershell
pnpm tauri build
```

## Quick start

Once Caliber is running in the tray, press `Alt+Space` from anywhere in Windows to open the Command Palette:

```text
port 3000      # Find which process owns TCP/UDP port 3000 and jump to it
awake 2h       # Keep Windows awake for 2 hours
power high     # Switch to the High Performance power plan
clean safe     # Dry-run preview of zero-risk Tier 1 caches
fps on         # Enable live game FPS tracking (RTSS or bundled PresentMon)
metrics on     # Start the localhost-only Prometheus endpoint on 127.0.0.1:9464
```

Close the main window (`Alt+F4` or titlebar close) to keep Caliber parked quietly in the system tray; use `Exit Caliber` from the tray menu for a full shutdown.

## Modules

Caliber is organized into four isolated vertical slices. Any module can be toggled off at runtime in **Settings** and releases all worker threads, timers, and OS handles immediately.

| Module | What it handles |
| :--- | :--- |
| **Monitor** | Live CPU/RAM/GPU telemetry, interactive 120-sample oscilloscope, per-core matrix, read-only HWiNFO64 & filtered ACPI thermals, native Rust FPS engine (RTSS first, bundled MIT PresentMon fallback), transparent always-on-top Mini Mode, and opt-in Prometheus exporter (`127.0.0.1:9464`). |
| **Power** | Timed or indefinite Keep Awake (`SetThreadExecutionState`), Windows Power Plan switching, and Smart Idle actions with dry-run preview. |
| **Processes** | Native Win32 process explorer with collapsible Process Tree, pinned-handle priority/termination controls, native Explorer reveal, and TCP/UDP Port Finder & Killer. |
| **Hygiene** | 3-layer Cache Cleaner (Tier 1 safe caches with `%TEMP%` age guard, Tier 2 review caches, manifest-verified 7-kind Project Artifacts), strictly read-only Space Radar, Recycle Bin default deletion, and reversible Startup Manager. |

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
- [DESIGN.md](DESIGN.md) — Swiss Precision Foundry visual system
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
