# Product Roadmap

- **Status:** Active (Updated 2026-12-30)
- **Baseline:** `v1.1.2`
- **Primary target:** Windows 10/11 laptop (`15.6"` @ `125%–150%` display scaling, hybrid P-core/E-core, battery-aware), scaling cleanly to desktop workstations
- **Governing ADRs:** [ADR-0004](adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md), [ADR-0005](adr/0005-verified-in-app-update-installer.md), [ADR-0006](adr/0006-read-only-space-explorer-and-cancellable-scans.md)

This document records **what** is next and **why**. Implementation detail belongs in ADRs and PR descriptions; module boundaries belong in [ARCHITECTURE.md](ARCHITECTURE.md).

---

## 1. Guiding Principles

Caliber is a calm, daily-driver Windows instrument: *Observe Causally -> Intervene Non-Destructively -> Undo Atomically*. Every capability must pass these filters:

1. **Trustworthy by design:** Standard User by default (`asInvoker`), zero kernel drivers, PID-reuse-safe process actions, state that stays valid if Caliber is uninstalled, and a local `AuditLog`.
2. **Resource-conscious:** `<= 1%` idle CPU, `<= 50 MB` Rust working set, nothing running for disabled modules, and zero continuous background disk writes.
3. **Local-first and private:** No accounts, no telemetry, no background clipboard access, and no implicit outbound requests.
4. **Insight over raw data:** Explain Windows state clearly, but never present a guess as a cause.
5. **Quality over quantity:** Keep the four modules (`monitor`, `power`, `processes`, `hygiene`) plus the shell. Deepen what is used instead of adding surfaces.
6. **Usage before scope:** Only the next release is planned. Everything else is an unscheduled candidate until daily use shows a need.

---

## 2. Next Release: `v1.2.0`

The goal is a dependable daily driver before any later version is planned. Known defects come first, then Hygiene, then the remaining workflow items. Each change ships as its own focused PR.

### 2.1 Smart Idle Respects External Sleep Locks (`power`)

- **Problem:** Smart Idle pauses only for Caliber's own Keep Awake. Locks held by other apps are displayed but not honored, so an enabled Sleep action can interrupt offline video playback.
- **Outcome:** Sleep never triggers while another app holds a system, display, or away-mode lock. Display-off never triggers while another app holds a display lock, but background audio alone does not block it.
- **Boundaries:** Always on, with no new setting or config migration. Status and Dry Run explain the pause. An unreadable lock state is reported as unknown, never treated as clear.

### 2.2 Reliable Process Tables and Honest Hygiene Results (`processes`, `hygiene`)

- **Problem:** Process actions are cut off at the default window size. Hygiene counts hard-linked uv and pnpm data as reclaimable, and cleanup and targeted scans disrupt the existing report.
- **Outcome:** Actions stay visible from `720px` upward. Reclaimable totals exclude known shared storage. Targeted scans update only their own results, and the cleanup dialog closes when deletion ends.
- **Boundaries:** Deletion rules do not become broader. Shared stores point to the owning tool's prune command.

### 2.3 Space Explorer and Cancellable Scans (`hygiene`)

- **Problem:** Space Radar shows that a folder is large but not why. Scans report no progress, cannot be canceled, and do not disclose every gap.
- **Outcome:** Hygiene is split into `Clean Up`, `Space`, and `Startup`. `Space` shows fixed-drive capacity, live scan results, folder drill-down, growth since the last scan, and locations that were not measured.
- **Boundaries:** `Space` never deletes and never scans a full drive or runs in the background. See [ADR-0006](adr/0006-read-only-space-explorer-and-cancellable-scans.md).

### 2.4 Port Owner Context (`processes`)

- **Problem:** Port Finder shows a process name and path, which cannot distinguish several `node.exe` or `python.exe` listeners.
- **Outcome:** Each listener shows its command line and parent process, with a direct jump to the process row.
- **Boundaries:** Reuse data already captured in the process snapshot. Missing or access-limited values are labeled as unavailable.

### 2.5 Graceful Close Before Terminate (`processes`)

- **Problem:** Forced termination is the only way to end a process, so unsaved work is lost.
- **Outcome:** Apps with a window offer `Close`, which lets them save or prompt first. `Terminate` remains a separate, explicit fallback if the process stays alive.
- **Boundaries:** Never escalate from close to terminate automatically. Windowless processes offer only `Terminate`. The confirmation dialog keeps its listening-port list and adds the child process count.

### 2.6 Launch at Windows Sign-in (`shell`)

- **Problem:** Caliber lives in the tray and supports `startMinimized`, but users must start it manually after every sign-in.
- **Outcome:** An opt-in Settings toggle, off by default. Sign-in launches go to the tray; manual launches keep following `startMinimized`.
- **Boundaries:** Per-user registration only, without a new plugin. Windows remains the source of truth, so Task Manager, Startup Manager, and Settings always agree. Changes are audited and undoable, and uninstalling leaves no dead entry.

### 2.7 Monitor and Layout Readability (`monitor`, `shell`)

- **Problem:** A missing GPU reading has no explanation, some Monitor text is clipped, and module headers repeat status already shown in the navigation rail.
- **Outcome:** Missing readings state why, values fit at supported window sizes, and headers use less space.
- **Boundaries:** Follow the Graphic Timetable system in [DESIGN.md](../DESIGN.md). Keep the navigation items and their names.

### Release Criteria

- All CI checks pass, and no defect listed above remains open.
- Scans finish or stop correctly after cancel, minimize and restore, module disable, and quit.
- Idle CPU and memory stay within the budgets in section 1.
- The release build completes one week of daily use without a new defect.

---

## 3. Unscheduled Candidates

Candidates have no version or commitment. After `v1.2.0` ships, use it daily for about two weeks before choosing the next scope. Promote a candidate only when it solves a problem that recurred in real use, and keep the next release similarly small.

### Strongest Candidates

| Candidate | Value |
| :--- | :--- |
| **Inspect Current App** | Open `Alt+Space` with context and actions for the app that was in the foreground, with no background polling. |
| **Keep Awake Until Process Exits** | Stay awake for a build, render, or download without guessing a duration. |
| **Per-Process Commit** | Show which process is responsible when Monitor reports high Commit Charge. |
| **Paste to Diagnose** | Route explicitly pasted text such as `EADDRINUSE :::3000` or `localhost:3000` to the matching tool. Start with port errors only. |

### Needs Evidence

| Candidate | Open Question |
| :--- | :--- |
| **Keep Awake Auto-Stop on Unplug** | Saves battery, but does it conflict with intentional use on battery? |
| **System Event Timeline** | Is a chronological view of audit entries, incidents, and allowlisted crash/hang/GPU-reset/power events useful without automatic root-cause claims? |
| **Manual Incident Capture** | Is the existing Flight Recorder used often enough to need a manual trigger? |
| **Multi-Drive Cleanup** | Do target users regularly clean more than one fixed drive? |
| **Quick Answers in Command Palette** | What does it add beyond Mini Mode, the tray, and existing commands? |
| **Process Snapshot Comparison** | Is comparing process state over time a recurring need? |
| **Startup Health Check** | Can broken entries be detected without false positives? |
| **Explorer Drag & Drop** | Is the existing file picker and `lock <path>` command too slow in practice? |
| **`svchost.exe` Service Names** | Does read-only attribution lead to a useful action? |
| **WSL Memory Advice** | Is `vmmemWSL` memory retention a recurring problem for target users? |
| **Per-Process Outbound Connections** | Is an on-demand, local-only view needed beyond Port Finder? |
| **Orphaned Dev Worker Detection** | Can idle tool processes be separated reliably from legitimate daemons? |
| **Read-Only Installed Apps Inventory** | Does it add anything over Windows Settings? |
| **Project Resource Inspector** | Is command-line and parent context enough to relate a process to a project? |
| **Additional CPU Sensor Providers** | Do HWiNFO64 and the ACPI fallback miss common target hardware? |

### Removed From Consideration

- **Automatic root-cause diagnosis:** Correlated signals do not prove a cause, and a confident wrong answer damages trust. The event timeline above is the bounded alternative.
- **Estimated RAM freed before Terminate:** Shared and cached memory make the number misleading.

### Governance

An ADR is required before implementing:

1. **System Event Timeline:** event allowlist, query bounds, privacy, and no background subscriptions.
2. **Keep Awake Until Process Exits:** if it changes cross-module contracts, the config schema, or session recovery.

---

## 4. Maintenance and Distribution

- **Feature-frozen:** Session Modes, the Prometheus exporter, and the in-app updater receive fixes only until real use justifies more scope.
- **Before a broad public launch:** Prioritize Authenticode signing for the installer. The Minisign signature protects in-app updates but does not address SmartScreen warnings.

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
8. **Full Windows Service Manager (`Start`/`Stop`/`Disable` SCM Controller):** Mutating Windows services requires UAC Administrator elevation for ~99% of system services and carries high OS breakage risk with poor reversibility. Any future service visibility must stay read-only.
9. **Aggressive App Uninstaller / Registry Leftover Cleaner & Unsolicited Outdated-App Scanners:** Heuristic post-uninstall registry or AppData cleanup risks corrupting shared COM registrations and sibling apps (and hits `HKLM`/`ProgramData` UAC walls), Windows lacks a reliable Standard-User "last launched" timestamp for unused-app guesses, and background version checks violate zero implicit outbound traffic.
10. **Background Clipboard Monitoring:** Never passively read or poll the Windows clipboard in the background; any paste-based feature must act only on explicit user input.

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
