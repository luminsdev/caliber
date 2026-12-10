# ADR-0004: Post-v1.0 Causal Workbench Evolution, Zero-Write Flight Recorder & Non-Destructive Controls

## Status

Accepted

## Date

2026-12-10

## Context

With Milestone 3 complete, Caliber's four v1.0 core modules (`monitor`, `power`, `processes`, `hygiene`) and shared `core/` kernel satisfy all initial structural, safety, and zero-driver invariants.

A full post-Milestone-3 codebase and UX audit—evaluated against a **15.6-inch Windows 11 laptop primary dogfooding baseline**—identified six structural gaps separating a *"utility opened occasionally during emergencies"* from an *"indispensable daily engineering instrument"*:

1. **Physical RAM vs. Windows Commit & Disk I/O Blindness:** `HardwareCollector` (`modules/monitor/collector.rs`) reports physical `used_memory / total_memory` only, while `ProcessesModule` reports CPU and working set only. On Windows, compiler/linker OOM crashes (`rustc`, `link.exe`), browser tab crashes, and `vmmemWSL` exhaustion occur at 60%–70% physical RAM when **Windows Commit Charge** (`CommitTotal / CommitLimit`) saturates, and UI freezes routinely stem from Disk I/O saturation while CPU remains below 10%.
2. **Ephemeral Spike Blindness vs. Heavy SQLite Disk Logging:** `Monitor` retains a 120-sample aggregate history ring with zero process attribution when transient stutters or `1% Low` FPS drops occur. Meanwhile, `PRODUCT.md` previously tentatively listed a *"v1.2 Local SQLite session recorder"*. Continuous background SQLite writes directly conflict with Caliber's **Resource-Conscious** invariant (sustained SSD write amplification, schema migration surface, and binary bloat).
3. **Binary "Kill or Endure" Process Control:** `ProcessesModule` supports `TerminateProcess` and legacy Win32 `PriorityClass`, neither of which safely tames noisy background Electron/browser/indexer trees on modern hybrid P-core/E-core laptop CPUs without risking data loss.
4. **Unresolved File-Lock Dead Ends:** When `HygieneModule::clean_caches` skips in-use files (`ErrorCode::CleanupPartial`), or when Windows developers hit `os error 32` (`ERROR_SHARING_VIOLATION`) in `target/` or `node_modules/`, Caliber cannot identify the locking PID. Existing tools either load Ring-0 kernel drivers (`handle.exe` / `PROCEXP152.SYS`) or dump global kernel handle tables (`NtQuerySystemInformation`) requiring elevation and risking `NtQueryObject` deadlocks on synchronous named pipes.
5. **Windows 11 Startup Divergence & Unquantified Boot Drag:** `modules/hygiene/startup.rs` disables `HKCU\...\Run` entries by deleting the registry value into `%APPDATA%\Caliber\startup-backup.json`, ignoring Windows Explorer's canonical `StartupApproved\{Run,StartupFolder}` state keys, missing modern packaged MSIX `StartupTask` entries (`SystemAppData`), and providing zero live memory/CPU attribution for currently running startup apps.
6. **Missing Laptop Energy & Sleep-Lock Telemetry:** Despite targeting laptops as its primary ergonomic baseline (`DESIGN.md`), `PowerModule` exposes zero real-time battery discharge wattage, battery wear (`FullChargedCapacity` vs. `DesignedCapacity`), or external `ES_SYSTEM_REQUIRED` / `ES_DISPLAY_REQUIRED` sleep-blocker visibility.

## Decision Drivers

- **Trustworthy by Design:** Maintain 100% Standard User execution by default, zero bundled kernel drivers (`verify:safe-bundle`), `PinnedProcessIdentity` anti-PID-reuse verification, native Windows state compatibility (surviving clean Caliber uninstallation), and deterministic rollback.
- **Resource-Conscious:** Maintain `<= 1%` idle CPU, `<= 50 MB` Rust host working set, zero threads/handles for disabled modules, and **zero continuous background disk writes**.
- **Local-first & Privacy-first:** Zero outbound network traffic (no cloud analytics, no external GeoIP APIs, no automatic reverse-DNS queries).
- **Insight over Raw Data:** Explain *why* a machine throttled, ran out of memory, failed to sleep, or lost disk space, and connect observations directly to safe actions.
- **Quality over Quantity:** Sequence capabilities so each wave reuses shared `core/` primitives rather than accumulating disconnected utilities or placebo "PC booster" features.

## Considered Options

### Option 1: Keep Original `PRODUCT.md` v1.1/v1.2 Plan (Continuous SQLite Recorder + Static Rule Alerts)

Follow the initial deferred notes in `PRODUCT.md`: add threshold toast/webhook alerts, process-triggered context modes, a continuous local SQLite session recorder, and a full-drive disk tree analyzer.

- **Pros:** Matches early pre-implementation notes without revisiting roadmap assumptions.
- **Cons:** Continuous SQLite telemetry writes violate the Resource-Conscious SSD/IO budget; full-drive `C:\` scanning under Standard User hits `Access Denied` walls without raw MFT admin privileges; leaves file locks, EcoQoS process taming, Windows 11 `StartupApproved`/MSIX parity, Commit Charge pressure, and laptop battery wattage unsolved.

### Option 2: Broad "All-in-One System Suite" Expansion

Add dedicated new top-level modules for Network Firewall/Packet Monitoring, Full-Disk Tree Visualization, RAM Cleaning (`EmptyWorkingSet`), Fan/Battery Charge Limit Control, and Automated Orphan Process Killing.

- **Pros:** High superficial feature count for marketing checklists.
- **Cons:** Impossible to implement honestly without kernel/WFP/OEM Ring-0 drivers or UAC elevation; `EmptyWorkingSet` causes destructive hard page-fault storms; bloats navigation and maintenance surface while violating `PRODUCT.md` Non-Goals.

### Option 3: Compounding 5-Wave Causal Workbench Roadmap + Zero-Write In-Memory Flight Recorder (Selected)

Keep Caliber's **four core vertical modules** (`monitor`, `power`, `processes`, `hygiene`) and evolve them through **five sequential, architecture-compounding waves** (`Wave 1 -> Wave 5`), backed by verified Standard-User Win32 APIs:

1. **Wave 1 — Causal `Monitor` -> `Processes` Bridge:** On-demand lightweight `Top Active` process-tree rollup (`7 OS_HOST_LAUNCHERS`), `10s` `CpuDeltaTracker` staleness guard, clickable FPS game jump, contextual `Processes` sorting/spotlighting, and `top cpu` / `top ram` palette commands.
2. **Wave 2 — Non-Destructive Process Control & Zero-Driver Lock Rescue:** Per-process Disk I/O (`GetProcessIoCounters`), reversible Windows `EcoQoS` / Efficiency Mode + low memory priority taming (`SetProcessInformation` verified via `PinnedProcessIdentity`), and on-demand File/Folder Lock Inspection via Windows Restart Manager (`Rstrtmgr.dll` wrapped in an RAII `RmSessionGuard`) reachable from `Alt+Space` (`lock <path>`) and `Hygiene` skipped-lock results.
3. **Wave 3 — Bottleneck Intelligence, Laptop Energy & True Win11 Startup Ledger:**
   - Replace the planned continuous SQLite recorder with an **In-Memory Incident Flight Recorder** (`< 256 KB` bounded ring buffer, **zero background disk writes**) paired with `K32GetPerformanceInfo` **Windows Commit Charge** (`CommitTotal / CommitLimit`) telemetry and on-demand Markdown/JSON incident export.
   - Add Standard-User **Laptop Battery Wattage, Wear & Cycle Telemetry** (`GUID_DEVINTERFACE_BATTERY` read IOCTLs) and **External Sleep-Lock Detection** (`CallNtPowerInformation(SystemExecutionState)`).
   - Upgrade `StartupManager` to native `HKCU\...\Explorer\StartupApproved\{Run,StartupFolder}` state parity (auto-migrating `startup-backup.json`), read-safe MSIX `StartupTask` (`SystemAppData`) discovery, and on-demand **Live Boot-Tax Attribution** (RAM/CPU of currently running startup trees).
4. **Wave 4 — Executable 1-Click `AuditLog` Undo & Transactional Session Modes:** Structured backward-compatible `UndoAction` metadata in `AuditLog`, powering atomic, crash-recoverable **Session Modes** (`Focus`, `Game`, `Battery`, `Presentation` backed by `%APPDATA%\Caliber\active-session.json`) plus event-driven state-aware Tray & `MiniShell` ergonomics.
5. **Wave 5 — First-Run System Calibration & Readiness Check:** Re-openable onboarding checklist communicating Caliber's `Standard User · Zero Drivers` posture, hotkey health, optional HWiNFO64 / `Performance Log Users` FPS setup, Hygiene scan roots, and live *Observe -> Act -> Undo* verification prior to `v1.0.0` public release.

## Decision

Adopt **Option 3: Compounding 5-Wave Causal Workbench Roadmap + Zero-Write In-Memory Flight Recorder**, superseding the continuous SQLite session recorder and full-drive analyzer notes in `PRODUCT.md`, and codifying the detailed wave sequence and anti-feature boundaries in [docs/ROADMAP.md](../ROADMAP.md).

## Rationale

1. **Every wave builds directly on the previous wave's primitives:**
   - Wave 1 introduces shared `core/platform/` lightweight process sampling, `7 OS_HOST_LAUNCHERS` tree rollup, and `src/shared/navigation.ts` deep-linking.
   - Wave 2 reuses `PinnedProcessIdentity` and `navigation.ts` to add `EcoQoS` taming, per-PID Disk I/O, and `Hygiene -> Lock Inspector` handoffs.
   - Wave 3 reuses Wave 1's lightweight process rollup to capture top-3 culprits inside Flight Recorder incident capsules and compute Startup Live Boot-Tax without cross-module imports.
   - Wave 4 builds `Session Modes` strictly as a transactional bundle of Wave 4's `AuditLog` `UndoAction` primitives—eliminating duplicate rollback engines.
   - Wave 5 lands last so First-Run Calibration showcases the finished workbench without rework.
2. **100% Standard-User Win32 API feasibility verified upfront:**
   - `K32GetPerformanceInfo`, `GetProcessIoCounters` (via `PROCESS_QUERY_LIMITED_INFORMATION`), `SetProcessInformation(ProcessPowerThrottling)` (on user-owned processes), `RmStartSession` / `RmGetList` (`Rstrtmgr.dll`), `IOCTL_BATTERY_QUERY_INFORMATION` / `IOCTL_BATTERY_QUERY_STATUS`, `CallNtPowerInformation(SystemExecutionState)`, and `HKCU\...\StartupApproved` all operate without UAC elevation, without `Performance Monitor Users` PDH group membership barriers, and without Ring-0 drivers.
3. **Zero background disk wear & uninstall-safe state:**
   - In-memory Flight Recorder capsules keep SSD writes at zero while idle or gaming.
   - `StartupApproved` registry parity ensures user startup state remains intact and visible in Windows Task Manager even if Caliber is uninstalled.

## Consequences

### Positive

- Preserves Caliber's clean 4-module information architecture (`monitor`, `power`, `processes`, `hygiene`) without navigation sprawl.
- Eliminates `rusqlite` / bundled `sqlite3.c` native build time, binary size increase, and continuous background disk I/O.
- Solves high-frequency daily Windows developer and laptop pain points (locked build folders, noisy background apps on battery, hidden Commit OOMs, MSIX startup bloat, forgotten power/awake toggles).

### Negative

- Incident Flight Recorder history is session-scoped in RAM unless the user explicitly exports an incident report (an intentional trade-off favoring zero disk wear and privacy).
- Windows Restart Manager (`RmGetList`) under Standard User cannot see file handles held by elevated/SYSTEM processes (e.g., Windows Defender); Caliber must surface an honest `degraded` explanation rather than prompting for UAC.
- Adds `Win32_System_RestartManager` and `Win32_Devices_DeviceAndDriverInstallation` (`SetupDi*` for battery interface enumeration) features from the existing `windows = "0.62"` crate (zero new external crate dependencies).

### Risks & Mitigations

- **Risk:** Restart Manager leaks sessions toward Windows' 64-session-per-user ceiling (`ERROR_MAX_SESSIONS_REACHED`) or stalls on huge directory trees.
  - **Mitigation:** Wrap `RmStartSession` in an infallible `Drop` RAII `RmSessionGuard` (`RmEndSession`), execute strictly on demand via `spawn_blocking`, and cap registered candidate files per query (e.g., `<= 64` representative files).
- **Risk:** MSIX `SystemAppData\...\StartupTask` internal registry schema varies across Windows builds.
  - **Mitigation:** Treat `StartupApproved\{Run,StartupFolder}` as primary read/write; treat MSIX `SystemAppData` entries with unrecognized `State` encodings as strictly `read-only` with a one-click `ms-settings:startupapps` deep-link fallback.
- **Risk:** OEM laptop battery drivers return `BATTERY_UNKNOWN_RATE` (`0x80000000`) during AC/DC transitions or report `mAh` (`BATTERY_CAPACITY_RELATIVE`) instead of `mWh`.
  - **Mitigation:** Normalize capacity/rate units defensively in `core/platform/power.rs`, hide battery panels cleanly on desktop hosts (`NoSystemBattery`), and test all malformed/ transitional driver flags via unit tests.
- **Risk:** User manually changes Power Plan or Keep Awake mid-Session Mode, causing unexpected overwrite on session end.
  - **Mitigation:** Enforce *Manual Override Wins*: manual changes during an active session mark that specific knob as user-overridden so `End Session` only rolls back untouched session knobs.

## Security, Privilege & Reversibility

- **Privilege impact:** Standard User by default across all 5 waves. Zero kernel drivers (`verify:safe-bundle` remains strictly enforced). Zero global window/input hooks (`SetWindowsHookEx` forbidden to preserve anti-cheat cleanliness). Zero outbound network requests.
- **Data/system mutation impact:** `EcoQoS` taming, `StartupApproved` toggles, and `Session Mode` transitions follow `Inspect -> Confirm/Apply -> AuditLog` with deterministic 1-click reversal. `Flight Recorder`, `Commit Pressure`, `Disk I/O`, `Battery IOCTLs`, and `Lock Inspector` discovery are strictly read-only.
- **Reversibility:** High — each wave ships on short-lived branches behind existing module lifecycle gates (`Module::stop()` frees all memory/handles immediately).

## Implementation Notes

- Canonical wave breakdown and anti-feature registry: [docs/ROADMAP.md](../ROADMAP.md).
- Causal Monitor-to-Processes bridge delivered in [PR #10](https://github.com/luminsdev/caliber/pull/10) (`a0b2df3`); transient design specs and implementation plans are kept outside the repository per `docs/ENGINEERING_RULES.md`.
- Future waves requiring new persistence files (`active-session.json`) or `AppConfig` schema bumps (`v5 -> v6+`) must include deterministic migration tests and `core/atomic_io.rs` crash-safe writes.

## Related Decisions

- [ADR-0001: Rebrand and Rebuild as a Modular Windows System Workbench](0001-modular-workbench-architecture.md)
- [ADR-0002: Three-Tier Hygiene Trust Model & Read-Only Space Radar](0002-three-tier-hygiene-and-space-radar.md)
- [ADR-0003: Native Rust Monitor & FPS Engine with Win32 Job Object Containment](0003-native-rust-monitor-and-fps-containment.md)
- [PRODUCT.md](../../PRODUCT.md)
- [docs/ROADMAP.md](../ROADMAP.md)
