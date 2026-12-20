# Product Strategy & v1.2.0 Roadmap

- **Status:** Active Strategic Roadmap (Updated 2026-12-20)
- **Baseline:** `v1.1.2` shipped (`v1.0.0` causal workbench + `v1.1.0` manual WinHTTP update checker & ergonomics + `v1.1.1` WebView2 tray/memory lifecycle optimization + `v1.1.2` verified Ed25519 Minisign in-app update installer)
- **Primary Dogfooding & Ergonomic Target:** Windows 10/11 Laptop (`15.6"` @ `125%–150%` display scaling, hybrid P-core/E-core & battery-aware), scaling cleanly to desktop workstations
- **Governing ADRs:** [ADR-0004](adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md), [ADR-0005](adr/0005-verified-in-app-update-installer.md)

---

## 1. Strategic North Star & Guiding Principles

Caliber's evolution follows a single product thesis: **deliver a calm, daily-driver Windows causal instrument (*Observe Causally -> Intervene Non-Destructively -> Undo Atomically*)** without ever compromising its security posture or resource-footprint guarantees.

Every proposed capability must pass five filters before entering implementation:

1. **Trustworthy by Design:** 100% Standard User execution by default (`asInvoker`), zero Ring-0 kernel drivers, `PinnedProcessIdentity` anti-PID-reuse guards, OS-native state compatibility (safe even if Caliber is uninstalled), and local `AuditLog` transparency.
2. **Resource-Conscious:** `<= 1%` idle CPU, `<= 50 MB` Rust working set, zero threads/handles/allocations for disabled modules, and **zero continuous background disk writes**.
3. **Local-first & Privacy-first:** Zero accounts, zero telemetry phone-home, zero background clipboard scraping, and zero implicit outbound lookups (no cloud GeoIP, automatic reverse-DNS, or unsolicited update/version polling).
4. **Insight over Raw Data:** Translate low-level Windows state (Commit Charge saturation, transient frame-time spikes, background startup tax, battery discharge wattage, external sleep locks, port ownership) into clear causal explanations and safe 1-click actions.
5. **Quality over Quantity:** Keep the four core vertical modules (`monitor`, `power`, `processes`, `hygiene`) plus the cross-cutting shell; deepen everyday diagnostic and reversible-control power rather than adding bloated utility tabs.

---

## 2. Architecture Integration Map

All planned work preserves strict vertical-slice isolation (`AGENTS.md`, `eslint.config.js`). Shared OS primitives live exclusively in `src-tauri/src/core/platform/`, cross-module coordination flows through `core/event_bus` and `runtime/`, and frontend deep-links flow through `src/shared/navigation.ts`:

```mermaid
flowchart TB
    subgraph Shell["App Shell (main + mini + palette + tray)"]
        Palette["Alt+Space Palette (Quick Answers, Paste to Diagnose, Current App)"]
        Mini["Actionable MiniShell & Event-Driven Tray"]
        Settings["Settings, Autostart, Verified Updater & Calibration"]
    end

    subgraph Core["core/ & runtime/"]
        Bus["EventBus"]
        Audit["AuditLog (Append-Only + 1-Click Undo)"]
        Session["SessionProfileEngine (active-session.json)"]
        Plat["core/platform/ (Isolated Win32 User-Mode FFI)"]
    end

    subgraph Modules["Four Core Vertical Modules"]
        Mon["monitor: Telemetry, Commit Pressure, Flight Recorder & Causal Diagnostics"]
        Proc["processes: Port Context, Private Commit, Graceful Close, Diff, EcoQoS & Locks"]
        Pow["power: Sleep-Lock-Aware Smart Idle, Battery Guardrails & Process-Bound Awake"]
        Hyg["hygiene: Multi-Drive Storage, Startup Health Check, Win11 Startup Ledger & Radar"]
    end

    Palette --> Session & Mon & Proc & Pow & Hyg
    Mini --> Mon & Pow & Session
    Settings --> Plat & Audit
    Session --> Bus & Audit
    Mon & Proc & Pow & Hyg --> Bus & Audit & Plat
```

---

## 3. Active `v1.2.0` Roadmap

Planned work is grouped into **four cohesive capability tracks** aligned with Caliber's existing shell and four vertical modules. Each slice ships as focused, independently verified PRs without introducing new top-level modules or violating Standard-User invariants.

### 3.1 Daily-Driver Shell & Command Palette v2 (`shell`, `runtime/`, `palette`)

- **Launch at Windows Sign-in (`Settings` + `core/platform/`):**
  - Manage `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` directly via isolated Win32 registry adapters (zero third-party autostart plugin) synchronized with Windows 11 `StartupApproved\Run`.
  - Treat OS registry state as the live source of truth so Task Manager or `Hygiene -> Startup Manager` changes never drift from Settings.
  - Pass an explicit `--autostart` flag so `startMinimized` applies cleanly on sign-in without hiding manual desktop launches; log changes to `AuditLog` with 1-click Undo.
- **Inspect Current App (`runtime/` + `palette` + `processes`):**
  - Capture the active foreground window (`GetForegroundWindow` -> `GetWindowThreadProcessId`, unwrapping UWP `ApplicationFrameHost.exe` child `CoreWindow` owners) immediately *before* focusing `palette` (**0% background polling**).
  - Surface instant context and actions for that app inside `Alt+Space` (`current` / `app`): live CPU/RAM/Commit/Disk I/O, listening ports, `Tame`, `Keep awake until exit`, `Graceful Close`, and deep-link inspection.
- **Quick Answers in Command Palette (`palette`):**
  - Provide deterministic inline readouts inside `Alt+Space` for high-frequency queries (`port <n>`, `battery`, `commit`, `cpu`, `temp`, `sleep`, `awake`) sourced from existing cached snapshots with instant Enter actions and zero extra polling.
- **Paste to Diagnose (`palette`):**
  - Pure deterministic parser triggered **strictly on explicit user paste/input** (never background clipboard monitoring) recognizing common developer error strings (`EADDRINUSE :::3000`, `localhost:<port>`, `os error 32` / locked file paths, `PID <n>`) and routing directly to Port Finder, Lock Inspector, or Process Inspection.

### 3.2 Laptop-Safe Power Automation & Process-Bound Keep Awake (`power`, `core/platform/`)

- **Smart Idle Sleep-Lock Awareness (`power`):**
  - Integrate existing `SleepLockStatus` (`ES_SYSTEM_REQUIRED` / `ES_DISPLAY_REQUIRED` / away mode) into `SmartIdleEngine` behind a configurable `respect_external_sleep_locks` option (`AppConfig` schema migration), introducing `SmartIdlePhase::PausedByExternalLock` and surfacing lock inhibition clearly in `Dry Run` so video playback, calls, or active downloads are not interrupted.
- **Keep Awake Auto-Stop on Unplug (`power`):**
  - Add an orthogonal laptop guardrail (*"Auto-stop when unplugged"*, reacting on `AC -> Battery` transition) applicable across all Keep Awake modes so laptops pulled off AC power never cook inside a backpack.
  - Automatically hidden on desktops without a battery; records explicit `unplugged` auto-stop entries in `AuditLog` and respects intentional on-battery activations with a non-blocking notice.
- **Keep Awake Until Process Exits (`power` + `core/platform/`):**
  - Extend `KeepAwakeMode` with a process-bound stop condition pinned by `PinnedProcessIdentity` (`pid` + `creation_time`), watching process exit via `OpenProcess(SYNCHRONIZE)` + `WaitForSingleObject` (~0% CPU, with a light polling fallback if `SYNCHRONIZE` is restricted).
  - Expose shared process-wait primitives in `core/platform/` (preserving strict `power` <-> `processes` isolation) and wire entry points from `Power`, `Processes` (via `src/shared/navigation.ts` / `runtime/`), and `Alt+Space` (`awake until <process>`).

### 3.3 Deeper, Safer Process & Port Control (`processes`, `main` shell)

- **Port Owner Context (`processes`):**
  - Enrich `PortBinding` with `command_line` and parent process context from the already-captured `ProcessesSnapshot` (**zero additional Win32 syscalls**) plus a direct jump-to-process action so developers can distinguish multiple `node.exe` / `python.exe` listeners at a glance.
- **Per-Process Commit Memory (`processes` + `monitor`):**
  - Sample private committed memory (`PROCESS_MEMORY_COUNTERS_EX::PrivateUsage`) via existing `PROCESS_QUERY_LIMITED_INFORMATION` handles (returning `None` for `access_limited` system/PPL processes rather than synthetic zeroes), closing the diagnostic loop with `Monitor`'s Commit Charge alerts and Flight Recorder culprits.
- **Graceful Close Before Terminate (`processes`):**
  - Add a non-destructive `Close Window` action sending non-blocking `PostMessageW(hwnd, WM_CLOSE, 0, 0)` to verified top-level windows (`PinnedProcessIdentity`) before resorting to `TerminateProcess`.
  - Handle windowless CLI/background processes and tray-minimizing apps transparently (showing follow-up `Force Terminate` guidance if the PID remains alive) with distinct `AuditLog` actions.
- **Inline Action Impact Preview (`processes` + `sessions`):**
  - Surface concrete impact details inline inside existing confirmation dialogs and popovers—listening ports held, child process count, and estimated RAM/Commit freed before Terminate; exact knob changes and matched `tameApps` before activating a Session Mode—without adding extra confirmation clicks to routine single-step actions.
- **In-Memory Process Snapshot Comparison (`processes`):**
  - Pin a single RAM-only baseline snapshot (`0` disk writes, `0` background loops) matched by `(pid, creation_time)` to diff newly spawned/exited processes alongside `+Δ RAM`, `+Δ Commit`, and `+Δ Disk I/O` for fast leak and regression triage.
- **Explorer Drag & Drop (`main` window -> `processes` & `hygiene`):**
  - Enable Tauri v2 native `onDragDropEvent` on `main` (kept disabled on `mini` and `palette`) for 1-drop File Lock Inspection and Hygiene `project_scan_roots` addition—strictly non-destructive (never drop-to-delete) with canonical path and reparse-point validation.
- **Read-Only `svchost.exe` Service Attribution *(optional polish inside `processes`)*:**
  - Map `svchost.exe` PIDs to hosted Windows service display names via Standard-User `EnumServicesStatusExW` plus a shortcut to `services.msc`, resolving `svchost` resource mystery without UAC elevation.

### 3.4 Causal Diagnostics, Curated Timeline & Multi-Drive Hygiene (`monitor`, `hygiene`, `core/audit`)

- **Manual Incident Capture (`monitor`):**
  - Add `FlightIncidentKind::ManualCapture` (with optional short note) triggered from `Monitor`, `MiniShell`, or `Alt+Space` (`capture`) to snapshot current telemetry and top CPU/RAM/Commit culprits into the existing `< 256 KB` ring buffer and Markdown/JSON export pipeline even when metrics stay below automatic trigger thresholds.
- **"What Just Happened?" Causal Diagnostics & Curated System Timeline *(ADR required before implementation)*:**
  - Pure-Rust deterministic diagnosis engine correlating multi-signal telemetry—Commit/pagefile pressure (folding in `.wslconfig` / `vmmemWSL` retention advice), CPU contention vs thermal/power throttling, Disk I/O saturation, GPU/frame-time collapse, and laptop battery drain anomalies—paired with 1-click remediations (`Inspect`, `Tame`, `Power Plan`, `Undo`).
  - Curated on-demand timeline merging `AuditLog`, `FlightRecorder` incidents, and **narrowly allowlisted Standard-User Windows Event Log queries (`EvtQuery`)** covering high-signal events only: Application Crash (`1000`), Application Hang (`1002`), GPU Driver Reset/TDR (`4101`), and Sleep/Wake/Unexpected Shutdown (`Power-Troubleshooter 1`, `Kernel-Power 41/42/107`). Never queries `Security` logs and never runs background Event Log subscriptions.
- **Multi-Drive Storage Awareness (`hygiene`):**
  - Enumerate local fixed volumes (`GetLogicalDriveStringsW` + `GetDriveTypeW == DRIVE_FIXED` + `GetDiskFreeSpaceExW` + per-drive `SHQueryRecycleBinW`, intentionally skipping network/removable drives) and break down reclaimable caches, project artifacts, and Space Radar totals per drive.
- **Startup Health Check (`hygiene`):**
  - Deterministic Standard-User checks identifying genuinely broken/missing executable or `.lnk` targets (using strict Windows `CreateProcess`-compatible command-line resolution so unquoted spaces, `%ENV%`, `rundll32`, and MSIX tasks never produce false positives), duplicate registrations across startup sources, and high live boot-tax entries.
  - Remediation stays strictly reversible (`StartupApproved` disablement or Recycle Bin for broken `.lnk` shortcuts)—never direct registry key deletion.

### Governance Gate for Structural Slices

Per [docs/ENGINEERING_RULES.md](ENGINEERING_RULES.md) and [docs/adr/README.md](adr/README.md), draft and approve an ADR before writing code for:
1. **Curated Windows Event Log & Causal Diagnostics** (Event ID allowlist, Standard-User query bounds, zero-subscription guarantees, and privacy boundaries).
2. **Process-Bound Keep Awake & Power Config Extensions** if cross-module runtime contracts, `AppConfig` schema migrations, or `active-session.json` recovery semantics change materially.

Localized enhancements without new privilege boundaries or persistence models (e.g., Port Owner Context, Per-Process Commit, Manual Incident Capture, Paste to Diagnose, Multi-Drive Storage, Explorer Drag & Drop) proceed directly from scoped review plans and TDD.

---

## 4. Intentionally Deferred Candidates (Post-v1.2 Backlog)

To uphold **Quality over Quantity**, the following researched capabilities remain intentionally deferred until daily dogfooding justifies them:

| Candidate | Value & Standard-User Mechanism | Why Deferred |
| :--- | :--- | :--- |
| **Standalone `.wslconfig` & `vmmemWSL` Memory Advisor** | Inspect `%USERPROFILE%\.wslconfig` (`memory=`, `autoMemoryReclaim=`) alongside `.vhdx` Space Radar items to explain `vmmemWSL` RAM retention and copy `wsl --shutdown` / config snippets. | Lightweight additive rule; expected to fold cleanly into Track 3.4 Causal Diagnostics or Hygiene Space Radar without a separate surface. |
| **On-Demand Per-PID Outbound Connection Drawer** | `GetExtendedTcpTable(TCP_TABLE_OWNER_PID_CONNECTIONS)` loaded *only* when inspecting a single process row in `Processes` (strictly local IP classification, zero reverse-DNS/GeoIP). | `Port Owner Context` + `Lock Inspector` + `Graceful Close` cover higher-frequency workflows first; keeping connection tables out of the main loop preserves snapshot speed. |
| **Orphaned Dev Toolchain Worker Detection** | Graph heuristic flagging detached, windowless, idle `node` / `rust-analyzer` / `msbuild` / `java` workers holding large working sets after parent IDEs exit. | Requires careful false-positive tuning against legitimate background daemons (`adb`, `ssh-agent`, Docker helpers); `Per-Process Commit` + `Snapshot Comparison` + `EcoQoS` address most pain deterministically first. |
| **Read-Only Installed Apps Inventory (`Hygiene`)** | Enumerate Win32/MSI (`Uninstall` registry keys) and Store/MSIX (`PackageManager`) metadata read-only with links to native Windows uninstallers. | Secondary to core cleanup/diagnostics; must remain strictly read-only without registry leftover scanning, unused-app guessing, or online version checks. |
| **Project Resource Inspector (`processes` + `hygiene`)** | Unified per-repo view correlating running processes, listening ports, RAM/Commit, and disk artifacts per configured `project_scan_roots` entry. | Windows offers no simple Standard-User API for another process's CWD without `ReadProcessMemory` PEB inspection (32/64-bit fragility + AV/EDR sensitivity). Validate `command_line`/parent attribution after `Port Owner Context` ships before deciding. |
| **Optional Multi-Provider CPU Sensors** | Read-only `MSI Afterburner SHM` or strictly opt-in localhost `LibreHardwareMonitor` (`127.0.0.1:8085/data.json`) sensor adapters. | Only consider if HWiNFO64 SHM + ACPI fallback prove insufficient for target user hardware. |

---

## 5. Explicitly Rejected Anti-Features (Permanent Non-Goals)

In addition to [PRODUCT.md](../PRODUCT.md) Non-Goals, the following industry-common features were evaluated and **permanently rejected**:

1. **"RAM Booster / One-Click Free Memory" (`EmptyWorkingSet` / `SetSystemFileCacheSize`):** Forcing active working sets to page out creates deceptive short-lived "free RAM" numbers followed by severe hard page-fault stalls and unnecessary SSD writes. Caliber addresses memory honestly via Commit telemetry, `EcoQoS` `MEMORY_PRIORITY_VERY_LOW`, and safe process control.
2. **Continuous 24/7 SQLite Telemetry Recording:** Sustained background database writes violate Caliber's SSD/IO footprint ethics. Replaced permanently by the `< 256 KB` **In-Memory Incident Flight Recorder** + on-demand Markdown/JSON export.
3. **Full-Drive Raw-MFT Disk Scanners (WizTree-style):** Raw NTFS MFT reads (`\\.\C:`) require UAC Administrator elevation, while unprivileged full-drive `C:\` recursion is slow and flooded with `Access Denied` noise. Caliber's `3-Tier Hygiene + Scoped Space Radar` ([ADR-0002](adr/0002-three-tier-hygiene-and-space-radar.md)) remains the right trust boundary.
4. **Continuous Per-PID Network Bandwidth Sniffing & Cloud GeoIP / Reverse-DNS:** `SetPerTcpConnectionEStats` and kernel network ETW require Administrator privileges, packet drivers (Npcap/WFP) violate Zero-Kernel-Drivers, and automatic GeoIP/PTR lookups generate outbound network traffic from Caliber itself.
5. **Fan Curves, CPU Undervolting & OEM Battery Charge-Threshold Writes:** Require Ring-0 EC/SMBus/MSR drivers or proprietary OEM WMI/ACPI write interfaces (`IOCTL_BATTERY_SET_INFORMATION`), carrying unacceptable hardware and anti-cheat risk.
6. **Registry Cleaners:** Zero measurable performance benefit on Windows 10/11 with high COM/shell corruption risk.
7. **Full-Disk Instant File Search (Everything-style):** Sub-50ms system-wide file search requires a privileged `SYSTEM` service reading raw NTFS MFT/USN Journals plus large persistent RAM/disk indexes; unprivileged Standard-User full-drive crawling is slow, `Access Denied`-noisy, burns SSD I/O, and sits outside Caliber's System Workbench scope.
8. **Full Windows Service Manager (`Start`/`Stop`/`Disable` SCM Controller):** Mutating Windows services requires UAC Administrator elevation for ~99% of system services and carries high OS breakage risk with poor reversibility. Caliber limits service visibility to read-only `svchost.exe` attribution in `Processes` plus a shortcut to `services.msc`.
9. **Aggressive App Uninstaller / Registry Leftover Cleaner & Unsolicited Outdated-App Scanners:** Heuristic post-uninstall registry or AppData cleanup risks corrupting shared COM registrations and sibling apps (and hits `HKLM`/`ProgramData` UAC walls), Windows lacks a reliable Standard-User "last launched" timestamp for unused-app guesses, and background version checks violate zero implicit outbound traffic.
10. **Background Clipboard Monitoring:** Never passively read or poll the Windows clipboard in the background; `Paste to Diagnose` operates strictly on explicit user paste/input inside the Command Palette.

---

## 6. Shipped Foundation Archive (`v1.0.0` – `v1.1.2`)

For historical traceability with [ADR-0004](adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md) and [ADR-0005](adr/0005-verified-in-app-update-installer.md), the following baseline capabilities are shipped and active on `main`:

| Release / Origin | Shipped Capabilities |
| :--- | :--- |
| **`v1.0.0`** *(ADR-0004 Wave 1 — [PR #10](https://github.com/luminsdev/caliber/pull/10))* | Causal `Monitor` -> `Processes` bridge (`Top Active` 7-launcher tree rollup, `CpuDeltaTracker`, unified `src/shared/navigation.ts` deep links, clickable FPS badge, `Alt+Space` `top cpu` / `top ram`). |
| **`v1.0.0`** *(ADR-0004 Wave 2 — [PR #13](https://github.com/luminsdev/caliber/pull/13))* | Per-PID Disk I/O (`GetProcessIoCounters`), reversible Windows `EcoQoS` Efficiency Mode (`Tame`/`Untame`), and zero-driver File & Folder Lock Inspector via Windows Restart Manager (`Rstrtmgr.dll`) with Hygiene locked-file handoff. |
| **`v1.0.0`** *(ADR-0004 Wave 3 — [PR #14](https://github.com/luminsdev/caliber/pull/14), [PR #15](https://github.com/luminsdev/caliber/pull/15), [PR #20](https://github.com/luminsdev/caliber/pull/20))* | Commit Charge telemetry (`K32GetPerformanceInfo`) + `< 256 KB` Zero-Write In-Memory Flight Recorder; laptop battery wattage/wear/cycles & external sleep-lock detection; Windows 11 `StartupApproved` & MSIX `StartupTask` ledger with Live Boot-Tax. |
| **`v1.0.0`** *(ADR-0004 Wave 4 — [PR #28](https://github.com/luminsdev/caliber/pull/28), [PR #32](https://github.com/luminsdev/caliber/pull/32), [PR #33](https://github.com/luminsdev/caliber/pull/33))* | Executable 1-click `AuditLog` Undo (`UndoAction`), crash-recoverable transactional Session Modes (`active-session.json`, *Manual Override Wins*), and event-driven Tray + actionable `MiniShell`. |
| **`v1.0.0`** *(ADR-0004 Wave 5 — [PR #34](https://github.com/luminsdev/caliber/pull/34), [PR #35](https://github.com/luminsdev/caliber/pull/35))* | First-Run System Calibration (`AppConfig` v7), native Hygiene folder picker, MSRV `1.93` CI parity, and tag-only NSIS release packaging. |
| **`v1.1.0`** | Strictly user-initiated GitHub Releases update checker over native Windows WinHTTP, Command Palette fuzzy fallback/syntax hints/quit, tray Keep Awake submenu, interactive hotkey recorder, `720px` responsive snap layouts, and native `popover="auto"` top-layer transitions. |
| **`v1.1.1`** | WebView2 visibility synchronization, `TrySuspend` tray idle suspension, lazy Command Palette creation + 5-minute teardown, Mini Mode immediate destroy with `mini-window.json`, visibility-gated telemetry routing, and UI-thread-safe window concurrency. |
| **`v1.1.2`** *([ADR-0005](adr/0005-verified-in-app-update-installer.md))* | Verified manual 1-click **Download & Install** in-app updater over WinHTTP with streaming Ed25519 `minisign-verify` signature & anti-downgrade trusted comments, signed `.exe.sig` release pipeline, and `Open Release Page` fallback for unsigned releases. |
