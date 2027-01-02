# Product Roadmap

- **Status:** Active (Updated 2027-01-02)
- **Baseline:** `v1.2.0`
- **Primary target:** Windows 10/11 laptop (`15.6"` @ `125%–150%` display scaling, hybrid P-core/E-core, battery-aware), scaling cleanly to desktop workstations
- **Governing ADRs:** [ADR-0004](adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md), [ADR-0005](adr/0005-verified-in-app-update-installer.md), [ADR-0006](adr/0006-read-only-space-explorer-and-cancellable-scans.md)

This document records **what** is next and **why**. Implementation detail belongs in ADRs and PR descriptions; module boundaries belong in [ARCHITECTURE.md](ARCHITECTURE.md).

---

## 1. Guiding Principles

Caliber is a calm, daily-driver Windows instrument: *Observe Causally -> Intervene Non-Destructively -> Undo Atomically*. Every capability must pass these filters:

1. **Trustworthy by design:** Standard User by default (`asInvoker`), zero kernel drivers, PID-reuse-safe process actions, state that stays valid if Caliber is uninstalled, and a local `AuditLog`.
2. **Resource-conscious:** `<= 1%` idle CPU, `<= 50 MB` Rust working set while idle or before discrete GPU activation (`~66 MB` on NVIDIA systems once an active dGPU read loads `nvml.dll`, which pins itself in process memory and cannot be unloaded by Windows), nothing running for disabled modules, and zero continuous background disk writes.
3. **Local-first and private:** No accounts, no telemetry, no background clipboard access, and no implicit outbound requests.
4. **Insight over raw data:** Explain Windows state clearly, but never present a guess as a cause.
5. **Quality over quantity:** Keep the four modules (`monitor`, `power`, `processes`, `hygiene`) plus the shell. Deepen what is used instead of adding surfaces.
6. **Usage before scope:** Only the next release is planned. Everything else is an unscheduled candidate until daily use shows a need.

---

## 2. Next Release

`v1.2.0` is shipped (see section 6). Per Principle 6 (*Usage before scope*), the next release stays unscheduled until daily use of `v1.2.0` shows recurring needs worth promoting from section 3.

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

## 6. Shipped Foundation Archive (`v1.0.0` – `v1.2.0`)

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
| **`v1.2.0`** *([ADR-0006](adr/0006-read-only-space-explorer-and-cancellable-scans.md))* | Unified neutral visual system with `90%–125%` Interface Size, redrawn time-accurate Monitor chart and channel table, native Windows CPU package power and lazy NVML / idle-GPU sleep awareness, click-through Mini Mode, read-only Space Explorer with growth history and cancellable scans, graceful window `Close` and port owner context in Processes, per-user Launch at Windows Sign-in, Smart Idle external sleep-lock compliance, and full pre-release safety & UI hardening. |
