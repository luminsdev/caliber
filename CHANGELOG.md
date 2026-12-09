# Changelog

All notable user-facing changes to **Caliber** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

Initial `0.1.0` dogfooding baseline with all four v1.0 core modules implemented and verified on Windows 10/11 (x64).

### Added

- **Workbench Shell & Command Palette:** Swiss Precision Foundry UI (Cosmos Dark & Frost Light themes), global `Alt+Space` Command Palette, non-destructive tray hide on `Alt+F4`, transparent always-on-top `MiniShell`, per-module zero-cost runtime toggles, local Action Audit Log, and on-demand self-footprint memory diagnostics in Settings.
- **Monitor Module:** Precision Instrument Workbench with live CPU/RAM/GPU telemetry, interactive 120-sample oscilloscope, per-core matrix, read-only HWiNFO64 shared-memory sensor enrichment with filtered ACPI thermal fallback, native Rust FPS tracking (RTSS first, bundled MIT Intel PresentMon fallback with 3-layer game-only filtering and 120s idle auto-pause), and an opt-in localhost-only Prometheus exporter (`127.0.0.1:9464`).
- **Power Module:** Timed and indefinite Keep Awake controls (`SetThreadExecutionState`), Windows Power Plan switcher, and Smart Idle automation with dry-run preview.
- **Processes & Ports Module:** Native Win32 process explorer with collapsible Process Tree (detaching user-launched desktop apps from `explorer.exe`), native app icons, pinned-handle priority and termination actions, Explorer folder reveal, and live TCP/UDP Port Finder & Killer.
- **Hygiene Module:** 3-layer Cache Cleaner (Tier 1 safe caches with `%TEMP%` age guard, Tier 2 review caches, manifest-verified 7-kind Project Artifacts), strictly read-only Space Radar, reversible `Select All Safe` toggle and `Clear` selection action, Recycle Bin default deletion, and reversible Windows Startup Manager (`HKCU`/`HKLM` Run keys & Startup folders).
- **UI Scaling Calibration:** Responsive `1200×720` default main window with startup work-area clamping, stepped typography for 125% Windows display scaling, and `<meta name="text-scale" content="scale" />` accessibility support.

### Security

- Enforced zero kernel drivers (no `WinRing0`, `PawnIO`, or ring-0 components) with automated `verify:safe-bundle` CI checks.
- Isolated all Win32 `unsafe` code inside `src-tauri/src/core/platform/` with `// SAFETY:` invariants and crate-wide `unsafe_code = "deny"`.
- Protected file cleanup with canonical path allowlisting, junction/symlink rejection, and Windows Recycle Bin deletion by default; contained bundled PresentMon inside a Win32 Job Object.
