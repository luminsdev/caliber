# Post-v1.0 Product Strategy & 5-Wave Roadmap

- **Status:** Active Strategic Roadmap (Approved 2026-12-10)
- **Baseline:** Milestone 3 Complete (`v0.1.0` core modules `monitor`, `power`, `processes`, `hygiene` verified)
- **Primary Dogfooding & Ergonomic Target:** Windows 10/11 Laptop (`15.6"` @ `125%–150%` display scaling, hybrid P-core/E-core & battery-aware), scaling cleanly to desktop workstations
- **Governing ADR:** [ADR-0004](adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md)

---

## 1. Strategic North Star & Guiding Principles

Caliber's post-Milestone-3 evolution follows a single product thesis: **transform Caliber from a collection of four passive/emergency tabs into a daily causal instrument (*Observe Causally -> Intervene Non-Destructively -> Undo Atomically*)** without ever compromising its security or resource-footprint guarantees.

Every proposed capability must pass five filters before entering implementation:

1. **Trustworthy by Design:** 100% Standard User execution by default, zero Ring-0 kernel drivers, `PinnedProcessIdentity` anti-PID-reuse guards, OS-native state compatibility (safe even if Caliber is uninstalled), and local `AuditLog` transparency.
2. **Resource-Conscious:** `<= 1%` idle CPU, `<= 50 MB` Rust working set, zero threads/handles/allocations for disabled modules, and **zero continuous background disk writes**.
3. **Local-first & Privacy-first:** Zero accounts, zero telemetry phone-home, and zero implicit outbound lookups (no cloud GeoIP or automatic reverse-DNS queries).
4. **Insight over Raw Data:** Translate low-level Windows state (Commit Charge saturation, transient frame-time spikes, background startup tax, battery discharge wattage, external sleep locks) into clear causal explanations.
5. **Quality over Quantity:** Keep the four core vertical modules (`monitor`, `power`, `processes`, `hygiene`); deepen their cross-cutting diagnostic and reversible-control power rather than adding bloated utility tabs.

---

## 2. Architecture Integration Map

All five waves preserve strict vertical-slice isolation (`AGENTS.md`, `eslint.config.js`). Shared OS primitives live exclusively in `src-tauri/src/core/platform/`, cross-module state flows through `core/event_bus` and `runtime/` orchestration, and frontend deep-links flow through `src/shared/navigation.ts`:

```mermaid
flowchart TB
    subgraph Shell["App Shell (main + mini + palette + tray)"]
        Palette["Alt+Space Palette (top, tame, lock, mode)"]
        Mini["Actionable MiniShell & Event-Driven Tray"]
        Onboard["First-Run Calibration Checklist (Wave 5)"]
    end

    subgraph Core["core/ & runtime/"]
        Bus["EventBus"]
        Audit["AuditLog v2 (Structured UndoAction - Wave 4)"]
        Session["SessionProfileEngine (active-session.json - Wave 4)"]
        Plat["core/platform/ (Isolated Win32 User-Mode FFI)"]
    end

    subgraph Modules["Four Core Vertical Modules"]
        Mon["monitor: Top Active (W1) + Commit Pressure & RAM Flight Recorder (W3)"]
        Proc["processes: Spotlight (W1) + EcoQoS Taming, Disk I/O & Lock Inspector (W2)"]
        Pow["power: Laptop Battery Wattage/Wear & Sleep-Lock Detector (W3)"]
        Hyg["hygiene: Locked-File Handoff (W2) + Win11 StartupApproved/MSIX & Boot-Tax (W3)"]
    end

    Palette --> Session & Mon & Proc & Pow & Hyg
    Mini --> Mon & Pow & Session
    Session --> Bus & Audit
    Mon & Proc & Pow & Hyg --> Bus & Audit & Plat
```

---

## 3. The 5-Wave Execution Sequence

Waves are ordered so that each wave reuses architectural primitives delivered by the preceding wave, preventing throwaway code or mid-flight redesigns.

### Wave 1 — Causal `Monitor` -> `Processes` Diagnostics Bridge *(Shipped in PR #10)*

- **Delivered:** Merged via [PR #10](https://github.com/luminsdev/caliber/pull/10) (`a0b2df3`)
- **User Problem Solved:** `Monitor` displays CPU/RAM spikes without naming the culprit, `Inspect Processes` currently lands on `Port Finder` sorted by `Memory` regardless of context, the `FPS` active game badge is non-interactive, and `Alt+Space` lacks `top cpu` / `top ram`.
- **Core Capabilities:**
  - On-demand `Top Active` (top-3 rolled-up process groups) inside `FocusLens` (`CPU` and `Memory` channels) while `Monitor` is visible and unpaused (`400ms` cold prime + `2000ms` cadence; `0%` background overhead in tray, Mini Mode, or `GPU`/`FPS` lenses).
  - Canonical `7 OS_HOST_LAUNCHERS` detached-parent tree rollup (`explorer.exe`, `wininit.exe`, `services.exe`, `svchost.exe`, `winlogon.exe`, `sihost.exe`, `userinit.exe`) shared symmetrically between `culprits.rs` and `processTree.ts`, plus a `10s` `CpuDeltaTracker` stale-baseline guard.
  - Unified deep-link grammar (`src/shared/navigation.ts`: `port:*`, `top:cpu`, `top:memory`, `focus:<metric>:<pid>:<name>`) with ancestor auto-expand, `400ms` cold-CPU re-center, non-destructive row spotlighting, exited-PID toast notice, disabled-module intent preservation, clickable `FPS` game badge, and `Alt+Space` `top cpu` / `top ram`.
- **Primitives Unlocked for Later Waves:** Shared `core/platform/` lightweight `ProcessUsageReader`, `CpuDeltaTracker` staleness math, `7 OS_HOST_LAUNCHERS` rollup rules, and `src/shared/navigation.ts`.

---

### Wave 2 — Non-Destructive Process Control (`EcoQoS` & Disk I/O) + Zero-Driver Lock Inspector *(Shipped in PR #13)*

- **Delivered:** Merged via [PR #13](https://github.com/luminsdev/caliber/pull/13) (`8286a38`)
- **User Problem Solved:**
  1. Landing on a resource hog in `Processes` currently offers only blunt `Terminate` (losing browser tabs/work) or legacy `PriorityClass` (which fails to keep noisy Electron/browser/indexer apps off laptop P-cores), and `Processes` is blind to per-process Disk I/O saturation.
  2. Developers hit Windows `ERROR_SHARING_VIOLATION` (`os error 32`) daily on `target/`, `node_modules/`, and `.git`, and `Hygiene` cache cleanup reports `"X locked skipped"` without revealing *which* process holds the lock.
- **Core Capabilities:**
  - **Per-Process Disk I/O Attribution:** Live `Disk I/O (MB/s)` column and sort option in `Processes` (`ReadTransferCount + WriteTransferCount` delta tracker mirroring `CpuDeltaTracker`).
  - **Reversible Process Taming (`EcoQoS` / Efficiency Mode):** 1-click `Tame` toggle in `Processes` and `Alt+Space` (`tame <name>`) applying Windows `EcoQoS` (`PROCESS_POWER_THROTTLING_EXECUTION_SPEED`) + `MEMORY_PRIORITY_VERY_LOW` to park noisy user-owned background apps onto E-cores and efficient voltage curves without killing them. Protected by `PinnedProcessIdentity`, logged to `AuditLog`, and 1-click reversible (`Untame`).
  - **Zero-Driver File & Folder Lock Inspector:** On-demand `lock <path>` in `Alt+Space`, dedicated inspector mode in `Processes`, and direct 1-click *"Inspect Locked Files"* handoff from `Hygiene` partial cleanups (`src/shared/navigation.ts`, zero cross-module imports).
- **Verified Standard-User Win32 APIs:**
  - `GetProcessIoCounters` via `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`.
  - `SetProcessInformation(ProcessPowerThrottling)` & `SetProcessInformation(ProcessMemoryPriority)` via `OpenProcess(PROCESS_SET_INFORMATION)` on user-owned processes.
  - Windows Restart Manager (`RmStartSession`, `RmRegisterResources`, `RmGetList`, `RmEndSession` in `Rstrtmgr.dll` via `windows` feature `Win32_System_RestartManager`) wrapped in an infallible RAII `RmSessionGuard`.
- **Key Trade-Offs:**
  - *Performance:* `0%` background CPU (Disk I/O only sampled while `Processes` is active; `RmGetList` strictly on-demand with `<= 64` representative files per query so latency stays `< 150 ms`).
  - *Security & Privilege Honesty:* `RmGetList` under Standard User sees all processes in the user's security context (~99% of dev toolchain locks: `node`, `rust-analyzer`, `cargo`, `Code`, `pwsh`) without loading Ring-0 drivers (`PROCEXP152.SYS`) or risking `NtQueryObject` pipe deadlocks. Locks held by `SYSTEM`/elevated services render an explicit `degraded` explanation rather than prompting for UAC.

---

### Wave 3 — Bottleneck Intelligence (Commit & RAM Flight Recorder), Laptop Energy & Win11 Startup Ledger *(Complete — `monitor`, `power` & `hygiene`)*

*(Laptop battery telemetry is prioritized directly in Wave 3 per confirmed primary laptop dogfooding hardware.)*

- **Delivery Progress:**
  - **`monitor` (Commit Pressure & Flight Recorder):** Merged via [PR #14](https://github.com/luminsdev/caliber/pull/14) (`2c2c211`)
  - **`power` (Battery Wattage/Wear & External Sleep-Lock):** Merged via [PR #15](https://github.com/luminsdev/caliber/pull/15) (`f900ab9`)
  - **`hygiene` (Win11 `StartupApproved`/MSIX & Boot-Tax):** Merged via [PR #20](https://github.com/luminsdev/caliber/pull/20) (`7190ffd`)
- **User Problem Solved:**
  1. Compiler/game/WSL2 OOM crashes happen at 65% physical RAM due to invisible Windows Commit Charge exhaustion, and transient 3-second stutters vanish before the user can `Alt+Tab` to inspect culprits.
  2. Laptop users cannot see real-time battery discharge wattage (`Watts`), true battery wear (`Wh` health %), or why an external app is preventing Windows from sleeping.
  3. `Hygiene -> Startup Manager` misses Windows 11 MSIX packaged startup apps, diverges from Task Manager's `StartupApproved` registry flags, and shows static registry strings instead of live RAM/CPU boot drag.
- **Core Capabilities:**
  - **Commit Pressure & Zero-Write In-Memory Flight Recorder (`monitor`):**
    - Expose `CommitTotal / CommitLimit` (`Commit %`), `CommitPeak`, and `SystemCache` alongside Physical RAM in `MonitorView` (`Memory` lens), distinguishing healthy cache from imminent pagefile/OOM exhaustion.
    - Bounded `< 256 KB` RAM ring buffer (`<= 16` incident capsules per session, **zero background disk writes**) triggered with hysteresis on `Commit >= 90%`, `1% Low` FPS collapse, sustained thermal/clock throttling, or extreme CPU spikes—capturing a lightweight top-3 culprit snapshot (`ProcessUsageReader`) at the exact second of the anomaly, surfaced as clickable markers on `TelemetryScope` with on-demand local Markdown export.
  - **Laptop Energy, Battery Wear & External Sleep-Lock Telemetry (`power`):**
    - Real-time discharge/charge rate in `Watts` (`-11.4 W` -> immediate feedback after taming a rogue app), estimated remaining runtime under current load, `FullChargedCapacity / DesignedCapacity` wear percentage, and `CycleCount` (gracefully hidden on desktop PCs without a battery; optional compact `-11.4W` slot in `MiniShell` while on DC battery).
    - External Sleep-Lock indicator detecting active system-wide `ES_SYSTEM_REQUIRED` / `ES_DISPLAY_REQUIRED` flags held outside Caliber.
  - **Windows 11 True Startup Ledger & Live Boot-Tax (`hygiene`):**
    - Migrate `HKCU` Run & Startup Folder enable/disable mutations to Windows Explorer's native `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{Run,StartupFolder}` binary state keys (transparently migrating existing `%APPDATA%\Caliber\startup-backup.json` entries so Task Manager stays 1:1 synchronized and state survives Caliber uninstallation).
    - Discover packaged Windows 11 MSIX `StartupTask` entries under `HKCU\Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\*\*\State` (defaulting unfamiliar state encodings to safe `read-only` + `ms-settings:startupapps` link).
    - On-demand **Live Always-On Tax** banner correlating startup entries against currently running user process trees (e.g., *"8 startup apps active · 2.1 GB RAM · 2.4% CPU"*).
- **Verified Standard-User Win32 APIs:**
  - `K32GetPerformanceInfo` (`PERFORMANCE_INFORMATION` — zero PDH group permissions required).
  - `SetupDiGetClassDevsW(&GUID_DEVICE_BATTERY)` + `CreateFileW` + `DeviceIoControl` (`IOCTL_BATTERY_QUERY_TAG`, `IOCTL_BATTERY_QUERY_INFORMATION`, `IOCTL_BATTERY_QUERY_STATUS`) and `CallNtPowerInformation(SystemExecutionState)`.
  - `HKCU\...\Explorer\StartupApproved\*` & `HKCU\...\AppModel\SystemAppData\*`.

---

### Wave 4 — Executable 1-Click `AuditLog` Undo & Transactional Session Modes *(Complete — PR #28, PR #32, PR #33)*

- **Delivery Progress:**
  - **Executable 1-Click `AuditLog` Undo:** Merged via [PR #28](https://github.com/luminsdev/caliber/pull/28) (`5692ed3`)
  - **Transactional Session Modes & Crash Recovery:** Merged via [PR #32](https://github.com/luminsdev/caliber/pull/32) (`4135acf`)
  - **Event-Driven Tray & Actionable `MiniShell`:** Merged via [PR #33](https://github.com/luminsdev/caliber/pull/33) (`06a69ea`)
- **User Problem Solved:**
  1. `AuditLog` currently displays static human-readable `undoHint` text (`"Switch back to Balanced"`), forcing manual navigation to undo changes.
  2. Users manually toggle 4–5 knobs before gaming, compiling, presenting, or working on laptop battery—and forget to revert them afterward.
  3. When minimized to the tray, Caliber's tray menu/tooltip is static and `MiniShell` metrics are non-clickable.
- **Core Capabilities:**
  - **Executable 1-Click Undo (`core/audit.rs` + Toast & `AuditLogView`):** Backward-compatible `Option<UndoAction>` metadata on `AuditEntry` enabling verified 1-click reversal for Power Plan switches, Keep Awake, Startup toggles, and PID+creation-time-verified CPU priority / `EcoQoS` taming changes.
  - **Transactional Session Modes (`runtime/` + `active-session.json`):** `Alt+Space` (`mode focus`, `mode game`, `mode battery`, `mode present`, `mode off`) captures an atomic baseline snapshot via `core/atomic_io.rs`, applies the profile's cross-module actions, tracks manual mid-session overrides (*Manual Override Wins*), recovers cleanly after unexpected host/OS restarts, and restores baseline state in 1 click. *(Optional passive auto-trigger uses slow 3s–5s `GetForegroundWindow` polling only—never `SetWindowsHookEx` hooks.)*
  - **Event-Driven Tray & Actionable `MiniShell`:** Update tray tooltip/menu items strictly on `EventBus` state transitions (0% polling) to show active Session Mode / Keep Awake countdowns and quick actions; allow double-clicking `MiniShell` `CPU`/`RAM` slots to focus `main` on the corresponding culprit view.

---

### Wave 5 — First-Run System Calibration & `v1.0.0` Release Readiness *(Complete — First-Run Calibration in PR #34, CI & Release Hardening in PR #35, `v1.0.0` Release Ready)*

- **Delivery Progress:**
  - **First-Run System Calibration & Hygiene Folder Picker:** Merged via [PR #34](https://github.com/luminsdev/caliber/pull/34) (`3501029`)
  - **CI & Tag-Only Release Hardening:** MSRV `1.93` Windows build check, bundled Windows `rust-lld` CI linking, and tag-only (`v*.*.*`) NSIS release pipeline publishing `SHA256SUMS.txt`, unsigned SmartScreen disclosure, and `v1.0.0` version cut across all manifests and `CHANGELOG.md`.
- **User Problem Solved:** New open-source users need immediate confidence in Caliber's `Standard User · Zero Drivers` security posture and clear, jargon-free setup for optional capabilities within the first 60 seconds.
- **Core Capabilities:**
  - Calm, re-openable calibration checklist verifying `Alt+Space` global hotkey registration, explaining optional read-only HWiNFO64 shared memory and `Performance Log Users` ETW FPS membership without Win32 jargon, configuring `Hygiene` `project_scan_roots`, and letting users experience the complete *Observe -> Act -> Undo* loop firsthand.

---

## 4. Intentionally Deferred Candidates (Post-v1.1 Backlog)

To uphold **Quality over Quantity**, the following researched capabilities are intentionally held out of Waves 1–5 until daily dogfooding proves they are needed:

| Candidate | Value & Standard-User Mechanism | Why Deferred |
| :--- | :--- | :--- |
| **Read-Only `.wslconfig` & `vmmemWSL` Memory Advisor** | Inspect `%USERPROFILE%\.wslconfig` (`memory=`, `autoMemoryReclaim=`) alongside `.vhdx` Space Radar items to explain `vmmemWSL` RAM retention and copy `wsl --shutdown` / config snippets. | Lightweight additive card; can be folded opportunistically into `Hygiene` Space Radar or post-Wave 3 polish without blocking core waves. |
| **On-Demand Per-PID Outbound Connection Drawer** | `GetExtendedTcpTable(TCP_TABLE_OWNER_PID_CONNECTIONS)` loaded *only* when inspecting a single process row in `Processes` (strictly local IP classification, zero reverse-DNS/GeoIP). | `Port Finder` + `Lock Inspector` + `EcoQoS` cover higher-frequency daily workflows; keeping connection tables out of the main loop preserves snapshot speed. |
| **Orphaned Dev Toolchain Worker Detection** | Graph heuristic flagging detached, windowless, idle `node` / `rust-analyzer` / `msbuild` / `java` workers holding large working sets after parent IDEs exit. | Requires careful false-positive tuning against legitimate background daemons (`adb`, `ssh-agent`, Docker helpers); `Top Active` + `EcoQoS Taming` solve 90% of the pain deterministically first. |

---

## 5. Explicitly Rejected Anti-Features (Permanent Non-Goals)

In addition to `PRODUCT.md` Non-Goals, the following industry-common features were evaluated and **permanently rejected**:

1. **"RAM Booster / One-Click Free Memory" (`EmptyWorkingSet` / `SetSystemFileCacheSize`):** Forcing active working sets to page out creates deceptive short-lived "free RAM" numbers followed by severe hard page-fault stalls and unnecessary SSD writes. Caliber addresses memory honestly via Commit telemetry, `EcoQoS` `MEMORY_PRIORITY_VERY_LOW`, and safe process termination.
2. **Continuous 24/7 SQLite Telemetry Recording:** Sustained background database writes violate Caliber's SSD/IO footprint ethics. Replaced permanently by Wave 3's `< 256 KB` **In-Memory Incident Flight Recorder** + on-demand Markdown/JSON export.
3. **Full-Drive Raw-MFT Disk Scanners (WizTree-style):** Raw NTFS MFT reads (`\\.\C:`) require UAC Administrator elevation, while unprivileged full-drive `C:\` recursion is slow and flooded with `Access Denied` noise. Caliber's `3-Tier Hygiene + Scoped Space Radar` ([ADR-0002](adr/0002-three-tier-hygiene-and-space-radar.md)) remains the right trust boundary.
4. **Continuous Per-PID Network Bandwidth Sniffing & Cloud GeoIP / Reverse-DNS:** `SetPerTcpConnectionEStats` and kernel network ETW require Administrator privileges, packet drivers (Npcap/WFP) violate Zero-Kernel-Drivers, and automatic GeoIP/PTR lookups generate outbound network traffic from Caliber itself.
5. **Fan Curves, CPU Undervolting & OEM Battery Charge-Threshold Writes:** Require Ring-0 EC/SMBus/MSR drivers or proprietary OEM WMI/ACPI write interfaces (`IOCTL_BATTERY_SET_INFORMATION`), carrying unacceptable hardware and anti-cheat risk.
6. **Registry Cleaners:** Zero measurable performance benefit on Windows 10/11 with high COM/shell corruption risk.
