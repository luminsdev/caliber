# Changelog

All notable user-facing changes to **Caliber** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [1.0.0] - 2026-12-19

First stable release of **Caliber** on Windows 10/11 (x64), delivering all four core modules, causal diagnostics, reversible controls, transactional Session Modes, and First-Run System Calibration.

### Added

- **Workbench Shell & Command Palette:** Swiss Precision Foundry UI (Cosmos Dark & Frost Light themes), global `Alt+Space` Command Palette, non-destructive tray hide on `Alt+F4`, transparent always-on-top `MiniShell`, per-module zero-cost runtime toggles, local Action Audit Log, and on-demand self-footprint memory diagnostics in Settings.
- **Monitor Module:** Precision Instrument Workbench with live CPU/RAM/GPU telemetry, interactive 120-sample oscilloscope, per-core matrix, read-only HWiNFO64 shared-memory sensor enrichment with filtered ACPI thermal fallback, native Rust FPS tracking (RTSS first, bundled MIT Intel PresentMon fallback with 3-layer game-only filtering and 120s idle auto-pause), and an opt-in localhost-only Prometheus exporter (`127.0.0.1:9464`).
- **Power Module:** Timed and indefinite Keep Awake controls (`SetThreadExecutionState`), Windows Power Plan switcher, and Smart Idle automation with dry-run preview.
- **Processes & Ports Module:** Native Win32 process explorer with collapsible Process Tree (detaching user-launched desktop apps from `explorer.exe`), native app icons, pinned-handle priority and termination actions, Explorer folder reveal, and live TCP/UDP Port Finder & Killer.
- **Hygiene Module:** 3-layer Cache Cleaner (Tier 1 safe caches with `%TEMP%` age guard, Tier 2 review caches, manifest-verified 7-kind Project Artifacts), strictly read-only Space Radar, reversible `Select All Safe` toggle and `Clear` selection action, Recycle Bin default deletion, and reversible Windows Startup Manager (`HKCU`/`HKLM` Run keys & Startup folders).
- **UI Scaling Calibration:** Responsive `1200×720` default main window with startup work-area clamping, stepped typography for 125% Windows display scaling, and `<meta name="text-scale" content="scale" />` accessibility support.
- **Causal Monitor-to-Processes Diagnostics:** On-demand `Top Active` culprit rollup inside `Monitor`, deep-link navigation (`top cpu`, `top ram`, `focus:<metric>:<pid>:<name>`, clickable `FPS` game badge) with ancestor auto-expand and row spotlighting.
- **Non-Destructive Process Control & Lock Inspector:** Live per-process Disk I/O (`MB/s`), reversible Windows `EcoQoS` Efficiency Mode (`Tame`/`Untame` + `tame <name>`), and an on-demand zero-driver File Lock Inspector (`lock <path>` via Windows Restart Manager) with 1-click handoff from Hygiene partial cleanups.
- **Commit Pressure & Zero-Write Flight Recorder:** Windows Commit Charge telemetry (`Commit %`, peak, system cache) in `Monitor` alongside a bounded `< 256 KB` in-memory incident ring buffer with scope markers and on-demand local Markdown export.
- **Laptop Energy & External Sleep-Lock Telemetry:** Real-time battery discharge/charge wattage, remaining runtime, wear percentage, cycle count (gracefully hidden on desktops), and detection of external `ES_SYSTEM_REQUIRED` / `ES_DISPLAY_REQUIRED` sleep locks in `Power` and `MiniShell`.
- **Windows 11 True Startup Ledger & Native Folder Picker:** Explorer-synchronized `StartupApproved` registry toggles, MSIX packaged `StartupTask` discovery, on-demand Live Boot-Tax correlation, and a native OS folder browser for Hygiene Project Scan & Space Radar roots.
- **Executable 1-Click AuditLog Undo:** Structured, backward-compatible `UndoAction` metadata on `AuditLog` entries enabling safe 1-click reversal for Power Plan, Keep Awake, Startup toggles, and PID-verified CPU priority / `EcoQoS` taming directly from toasts and the Audit Log.
- **Transactional Session Modes:** `Alt+Space` presets (`mode focus`, `mode game`, `mode battery`, `mode present`, `mode off`) with atomic `active-session.json` crash recovery, *Manual Override Wins* tracking, per-mode `tameApps` settings, and 1-click baseline restoration.
- **Event-Driven Tray & Actionable MiniShell:** Zero-polling tray tooltip and quick-action menu reflecting active Session Modes and Keep Awake state, plus double-click `MiniShell` metric navigation to matching culprit views.
- **First-Run System Calibration:** Re-openable calibration checklist (`calibrate`, Settings entry, first-run strip, and interactive trust footer; `AppConfig` v7) verifying global hotkey status, read-only HWiNFO64/RTSS probes, GPU-aware sensor guidance, `Performance Log Users` ETW setup command, Hygiene roots, and a live *Keep Awake 15m → Undo* walkthrough.

### Changed

- **CI & Release Hardening:** Added a Windows MSRV (`1.93`) build job to CI, configured Rust's bundled Windows `rust-lld` linker across Windows CI jobs while preserving MSVC linking for release LTO builds, and added a tag-only (`v*.*.*`) Windows NSIS release workflow publishing `SHA256SUMS.txt`, `THIRD_PARTY_NOTICES.md`, and transparent unsigned SmartScreen verification guidance.

### Security

- Enforced zero kernel drivers (no `WinRing0`, `PawnIO`, or ring-0 components) with automated `verify:safe-bundle` CI checks.
- Isolated all Win32 `unsafe` code inside `src-tauri/src/core/platform/` with `// SAFETY:` invariants and crate-wide `unsafe_code = "deny"`.
- Protected file cleanup with canonical path allowlisting, junction/symlink rejection, and Windows Recycle Bin deletion by default; contained bundled PresentMon inside a Win32 Job Object.
- Split `src-tauri/src/core/platform/hygiene/` into zero-`unsafe` catalog/deletion modules (`unsafe_code = "deny"`) and Windows-only Win32 FFI adapters, reducing the `#![allow(unsafe_code)]` surface in platform hygiene by 60.6%.

[Unreleased]: https://github.com/luminsdev/caliber/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/luminsdev/caliber/releases/tag/v1.0.0
