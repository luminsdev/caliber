# Causal Diagnostics Bridge (`Monitor` → `Top Active` → `Processes`)

- **Date:** 2026-12-10
- **Status:** Approved (Wave 1 Scope Locked — Ready for Implementation Plan)
- **Roadmap Stage:** Wave 1 of 5 (Post-v1.0 Product Evolution — see [docs/ROADMAP.md](../../ROADMAP.md))
- **Module Scope:** `core/platform`, `monitor`, `processes`, `app` shell & Command Palette (`src-tauri/src/core/platform/`, `src-tauri/src/modules/monitor/`, `src-tauri/src/ipc/commands.rs`, `src/shared/navigation.ts`, `src/modules/monitor/`, `src/modules/processes/processTree.ts`, `src/modules/processes/`, `src/app/AppShell.tsx`, `src/app/palette/commandParser.ts`)
- **Related Docs:** [PRODUCT.md](../../../PRODUCT.md), [docs/ROADMAP.md](../../ROADMAP.md), [docs/ARCHITECTURE.md](../../ARCHITECTURE.md), [docs/ENGINEERING_RULES.md](../../ENGINEERING_RULES.md), [DESIGN.md](../../../DESIGN.md), [ADR-0001](../../adr/0001-modular-workbench-architecture.md), [ADR-0003](../../adr/0003-native-rust-monitor-and-fps-containment.md), [ADR-0004](../../adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md)

---

## 0. Post-v1.0 Strategic Context & 5-Wave Roadmap Decisions

During post-Milestone-3 product research and architecture review (recorded in [ADR-0004](../../adr/0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md) and [docs/ROADMAP.md](../../ROADMAP.md)), we locked Caliber's long-term evolution around a core thesis: **deepen Caliber's opinionated engineering loop (*Observe Causally → Intervene Non-Destructively → Undo Atomically*) across its four existing modules rather than accumulating bloated "all-in-one optimizer" utilities or background disk writers.**

Calibrated primarily for **Windows 10/11 laptops** (`15.6"` @ `125%–150%` scaling) while scaling cleanly to desktops, post-v1.0 work is sequenced into **five compounding waves (`Wave 1 → Wave 5`)**:

1. **Wave 1 — Causal Diagnostics Bridge (`Monitor` → Culprits → `Processes`) *(This Spec)*:** Surface live top resource consumers directly inside `Monitor` (`CPU` and `Memory` lenses) with `7 OS_HOST_LAUNCHERS` process-tree rollup parity, clickable FPS game process jump, contextual sorting + row spotlighting in `Processes` (fixing the current fallback to `Port Finder`), and global `Alt+Space` shortcuts (`top cpu`, `top ram`).
2. **Wave 2 — Non-Destructive Process Control & Zero-Driver Lock Rescue *(Future Spec)*:** Add per-PID Disk I/O (`GetProcessIoCounters`), reversible Windows `EcoQoS` / Efficiency Mode + low-memory-priority taming (`tame <app>`, verified via `PinnedProcessIdentity`), and on-demand zero-driver File & Folder Lock Inspection via Windows Restart Manager (`Rstrtmgr.dll`, `lock <path>`, and direct handoff from `Hygiene` skipped locked files).
3. **Wave 3 — Bottleneck Intelligence, Laptop Energy & True Win11 Startup Ledger *(Future Spec)*:** Add Windows Commit Charge telemetry (`K32GetPerformanceInfo`) + a `< 256 KB` zero-disk-write **In-Memory Incident Flight Recorder** (permanently replacing continuous SQLite telemetry logging), Standard-User laptop battery wattage/wear (`GUID_DEVINTERFACE_BATTERY` IOCTLs) & external `SystemExecutionState` sleep-lock detection, and Windows 11 `StartupApproved`/MSIX `StartupTask` parity with live Boot-Tax RAM/CPU attribution.
4. **Wave 4 — Executable 1-Click `AuditLog` Undo & Transactional Session Modes *(Future Spec)*:** Upgrade `AuditLog` to structured backward-compatible `UndoAction` metadata, powering atomic, crash-recoverable `Focus / Game / Battery / Presentation` Session Modes (`%APPDATA%\Caliber\active-session.json`) and event-driven state-aware Tray/`MiniShell` ergonomics.
5. **Wave 5 — First-Run System Calibration & Readiness Check *(Future Spec)*:** Calm, re-openable checklist communicating Caliber's `Standard User · Zero Drivers` posture, verifying `Alt+Space`, explaining optional HWiNFO64 / `Performance Log Users` FPS setup without Win32 jargon, configuring Hygiene scan roots, and showcasing the complete *Observe → Act → Undo* loop prior to broad `v1.0.0` release.

**Rationale for keeping Wave 1 atomic and first:** Wave 1 establishes the shared `core/platform/` lightweight `ProcessUsageReader`, `10s` `CpuDeltaTracker` staleness guard, `7 OS_HOST_LAUNCHERS` tree rollup, and `src/shared/navigation.ts` deep-link grammar directly reused by Waves 2–4.

---

## 1. Intent & Why (Stage 1)

Today, Caliber's four v1.0 modules (`monitor`, `power`, `processes`, `hygiene`) are individually solid, but `Monitor` and `Processes` still behave like two separate tabs rather than a connected diagnostic instrument:

1. **Symptom without culprit:** When CPU usage spikes or RAM climbs in `MonitorView`, the oscilloscope and `FocusLens` display aggregate numbers (`%`, `GHz`, `°C`, `W`, `Window Drift`), leaving the user's immediate real-world question—*"Which process is causing this right now?"*—unanswered on screen.
2. **Broken contextual handoff:** Clicking `Inspect Processes` inside `FocusLens` (`CPU` or `Memory` channel) invokes `navigateTo("processes")` without context. Because `AppShell` initializes `processesTab` to `"ports"`, the user lands on **Port Finder** instead of the **Processes** explorer, and even after switching tabs manually, the table defaults to `Memory ↓` regardless of whether the user came from a CPU spike.
3. **Static FPS process badge:** In the `FPS` channel, `FocusLens` already displays the active foreground game's `processName` and `#processId`, yet clicking it does nothing.
4. **No instant keyboard jump to top consumers:** Pressing `Alt+Space` supports `port 3000`, `awake 2h`, and `clean safe`, but has no `top cpu` or `top ram` command to jump directly to a ranked process table.

Stage 1 closes this causal loop while strictly preserving Caliber's **Module Isolation**, **Zero-Cost Disabled Guarantee**, and **≤ 1% idle CPU / ≤ 50 MB Rust working-set** performance budget.

---

## 2. Goals, Non-Goals, and Anti-Goals

### Goals
- **At-a-glance causal attribution in `Monitor`:** Display up to **3 top active process groups** (`Top Active`) inline inside `FocusLens` for both the **CPU** and **Memory** channels.
- **Process-tree rollup parity:** Group child processes using identical detached-OS-launcher forest rules in both `Monitor` (`culprits.rs`) and `ProcessExplorerTab` (`processTree.ts`). **[Engineering Call]:** Expand the detached-parent launcher set from `explorer.exe` alone to the 7 Windows session/service/DCOM host launchers (`explorer.exe`, `wininit.exe`, `services.exe`, `svchost.exe`, `winlogon.exe`, `sihost.exe`, `userinit.exe`) whenever a direct child has a different image name, breaking cycles deterministically on minimum PID. This prevents `wininit.exe → services.exe → svchost.exe (DcomLaunch)` from swallowing 200+ services and DCOM-activated user apps (such as `WindowsTerminal.exe → pwsh.exe → cargo.exe` or `MsMpEng.exe`) into a single multi-gigabyte `wininit.exe` bucket while still rolling up genuine multi-process apps (`Code.exe (14)`, `chrome.exe (22)`, `WindowsTerminal.exe (6)`).
- **Zero background overhead when hidden or inactive:** Keep `HardwareCollector`'s 0.5s–2s background loop untouched. Sample lightweight process usage **only on demand** (~2s cadence, plus one 400ms initial CPU delta prime) while the `main` window is actively visible on `Monitor` (`CPU` or `Memory` channel) and unpaused.
- **Non-destructive contextual jump & row spotlight:**
  - Clicking `Inspect CPU` / `Inspect Memory` opens `Processes` → `Processes` tab sorted by `CPU ↓` or `Memory ↓` with an unfiltered table.
  - Clicking a specific `Top Active` chip (or the active game badge in `FPS`) opens `Processes` → `Processes` tab sorted by the corresponding metric (`CPU ↓` for CPU/FPS, `Memory ↓` for Memory), expands ancestor branches if needed in `Tree` mode, scrolls the virtualized table to the target PID, and applies a temporary full-row visual spotlight—without locking the search input to a single PID.
  - If a transient PID exits before `Processes` finishes loading, keep the ranked table visible and show a calm toast notice (`"<name> (PID <pid>) has already exited."`).
- **Command Palette shortcuts:** Support `top cpu` and `top ram` (plus `top memory` alias) in `Alt+Space` / `Ctrl+K`.

### Non-Goals
- **Per-process GPU utilization in `Monitor`:** Windows user-mode per-PID GPU engine utilization requires enumerating wide PDH `GPU Engine(*)\Utilization Percentage` counter instances, which violates Caliber's low-overhead design goal. The `GPU` lens keeps its existing hardware metrics without a `Top Active` process strip.
- **Mutating processes directly inside `Monitor`:** `Monitor` remains strictly read-only. Priority adjustments and process termination stay inside `Processes` behind its existing `PinnedProcessIdentity` guards, confirmation dialog, and `AuditLog`.
- **Cross-module state coupling:** `Monitor` attribution works even when the `Processes` module is disabled in Settings; clicking through to a disabled `Processes` module lands on its `Enable Processes` state and applies the pending sort/spotlight immediately once the user enables it.

### Anti-Goals (Failure Conditions)
- Polling OS process tables inside `MonitorModule`'s background sampler thread while Caliber is minimized to the tray, parked in `Mini Mode`, or viewing `GPU`/`FPS`/other modules.
- Importing `crate::modules::processes` inside `crate::modules::monitor` (or `@/modules/processes` inside `src/modules/monitor`).
- Querying cross-process PEB command lines (`NtQueryInformationProcess`), TCP/UDP port tables, full image paths, or shell icons during `Monitor`'s lightweight top-consumer sample.
- Filtering `ProcessExplorerTab`'s search box to a raw PID string on jump (which hides sibling/child processes and produces a dead-end *"No matching processes"* empty state when a short-lived compiler/script process exits).

---

## 3. Hard Constraints & Architectural Invariants

- **Module isolation (`AGENTS.md`, `eslint.config.js`):**
  - Rust: Shared Win32 process-time/memory sampling primitives live in `src-tauri/src/core/platform/`, never across `modules/monitor` ↔ `modules/processes`.
  - TypeScript: Deep-link navigation types and query encoders/parsers live in `src/shared/navigation.ts`, imported cleanly by `src/app/`, `src/modules/monitor/`, and `src/modules/processes/`.
- **Zero-cost when disabled:**
  - Disabling `Monitor` (`MonitorModule::stop()`) or hiding UI consumers (`MonitorModule::set_ui_consumers_visible(false)`) clears and shrinks the top-consumer `CpuDeltaTracker` map to zero capacity.
  - Disabling `Processes` holds zero threads/caches as before and is never silently auto-enabled without user click.
- **Standard User & zero kernel drivers:** Use only `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS)`, `GetSystemTimes`, `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`, `GetProcessTimes`, and `K32GetProcessMemoryInfo`. Inaccessible elevated/PPL processes degrade cleanly to `0` CPU / `0` RAM without failing the sample.
- **Isolated `unsafe`:** All Win32 FFI stays inside `src-tauri/src/core/platform/` with `// SAFETY:` comments, hidden behind a pure-Rust trait (`ProcessUsageSampler`) so all rollup, staleness, and lifecycle tests run deterministically with mock data.
- **Contract-first IPC (`tauri-specta =2.0.0-rc.29`):**
  - All new IPC structs use `#[serde(rename_all = "camelCase")]`, remain strictly serde-symmetric (no `#[serde(default)]` or `skip_serializing_if`), avoid `u64`/`i64`/`usize` (use `f64` for bytes and timestamps, `u32` for PIDs/counts, `f32` for percentages), and avoid naming any command argument `options`.
  - Regenerate `src/shared/ipc/bindings.ts` via `CALIBER_UPDATE_BINDINGS=1`; never hand-edit.
- **Swiss Precision Foundry UI (`DESIGN.md` & `craft-floor.md`):**
  - Zero nested bordered cards inside `FocusLens`; `Top Active` renders as a `border-t border-[var(--border-subtle)]` row inside the existing console.
  - Zero uppercase eyebrow/kicker labels above headings; zero one-sided accent borders (`border-l-*`) on spotlighted rows; `tabular-nums` on every PID, count, percentage, and byte readout; crisp layout across `720px` snap, `1200×720` default (15.6" @ 125%), and `1440px+`.
  - Keep all user-facing copy free of Win32 jargon (`ToolHelp32`, `PDH`, `PEB`, `WorkingSet`, `HRESULT`).

---

## 4. Approaches Considered

| Approach | Summary | Trade-offs |
| :--- | :--- | :--- |
| **Approach A (Selected): Live `Top Active` Strip in `Monitor` + Contextual `Processes` Spotlight** | On-demand lightweight top-3 rolled-up consumers inside `FocusLens` (`CPU` & `Memory`) while visible, clickable FPS game chip, contextual sort + non-destructive row spotlight in `Processes`, and `top cpu` / `top ram` in `Alt+Space`. | Requires a lightweight `core/platform` sampler (~1–2 ms per 2s UI tick while viewing `Monitor` CPU/Memory) and virtual-table scroll/spotlight wiring, but delivers immediate causal answers at every load level with zero tray/background overhead. |
| **Approach B: Threshold-Triggered Spike Callout Only + Deep-Link** | Hide process names during normal operation; query and show culprits only when CPU ≥ 65%, RAM ≥ 80%, or RAM drift spikes. | Slightly quieter UI at idle, but fails the common everyday diagnostic case where a machine idles at 15%–25% CPU and a developer wants to glance at `Monitor` to see what background tool is running without switching views. |
| **Approach C: Navigation-Only Contextual Deep-Link (Frontend Only)** | Keep `Monitor` strictly hardware-only; fix `Inspect Processes` and `Alt+Space` (`top cpu` / `top ram`) to open `Processes` on the right tab and sort column. | Zero Rust changes, but leaves `Monitor` and `Processes` perceptually disconnected—users must always leave the live telemetry chart to learn which process is responsible. |
| *(Rejected)* **Continuous Process Scan Inside `Monitor` Sampler Thread** | Refresh `sysinfo` / Win32 process list on every 0.5s–1s background `HardwareCollector` tick. | Directly violates `HardwareCollector`'s minimal-footprint design (`collector.rs:47`) and wastes CPU while Caliber is minimized to the tray or only serving `MiniShell`. |

**Why Approach A was chosen:** It turns `Monitor` from a passive dashboard into a true diagnostic workbench in one glance while respecting every architectural and performance boundary in Caliber.

---

## 5. Detailed Technical Design

### 5.1 Shared Lightweight Platform Sampler (`src-tauri/src/core/platform/`)

Move `CpuDeltaTracker`, `CpuTickContext`, and `ProcessCacheKey` (currently private inside `src-tauri/src/core/platform/processes.rs`) into a shared internal helper `src-tauri/src/core/platform/cpu_tracker.rs` (or `pub(crate)` within `core/platform/processes.rs` re-exported inside `core/platform/`) so both `Win32ProcessesPlatform` and the lightweight monitor usage reader reuse the exact same tested delta math without duplicating code—while keeping **separate tracker instances** at runtime.

Define a pure-Rust trait in `src-tauri/src/core/platform/monitor.rs`:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawProcessUsage {
    pub pid: u32,
    pub parent_pid: Option<u32>,
    pub name: String,
    pub cpu_tenths: u16,
    pub memory_kb: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawProcessUsageBatch {
    /// `false` on a cold baseline tick (or after a stale gap > 10s) where two
    /// timestamps were not yet available to compute per-process CPU deltas.
    pub cpu_ready: bool,
    pub processes: Vec<RawProcessUsage>,
}

pub trait ProcessUsageReader: Send + Sync {
    fn sample_usage(&self) -> Result<RawProcessUsageBatch, AppError>;
    fn reset(&self);
}
```

#### Shared `CpuDeltaTracker` Stale-Baseline Guard
- **[Engineering Call]:** Enforce `STALE_BASELINE_TIMEOUT = Duration::from_secs(10)` inside the shared `CpuDeltaTracker` (or both `Win32ProcessUsageReader` and `Win32ProcessesPlatform`) using monotonic `Instant`. Whenever the previous tick is older than `10s` (e.g., returning to `CPU` or `Processes` after minutes away), clear `CpuDeltaTracker` before `begin_tick` so it primes a fresh baseline (`CpuTickContext::Initial`) instead of computing a stale multi-minute CPU average.

#### Win32 Implementation (`Win32ProcessUsageReader` in `core/platform/monitor.rs`)
- Holds `Mutex<UsageTrackerState>` containing `cpu: CpuDeltaTracker` and `last_sample_at: Option<Instant>`.
- When `CpuTickContext::Initial` occurs (either cold start or after the `10s` stale-baseline reset), `sample_usage()` returns `cpu_ready = false` so the frontend fires one fast `400ms` follow-up prime instead of displaying `0.0%` for 2 seconds.
- **Single lightweight pass:**
  1. Enumerate `(pid, parent_pid, name)` via `CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)` (`Process32FirstW` / `Process32NextW`).
  2. Query `GetSystemTimes` (idle + kernel + user 100ns ticks, identical to `Win32ProcessesPlatform` so multi-core scaling matches `0.0%–100.0%` total system capacity).
  3. Skip `pid == 0` (System Idle Process is unused CPU capacity, never an active consumer). For `pid == 4`, emit `RawProcessUsage { pid: 4, parent_pid, name, cpu_tenths: 0, memory_kb: 0 }` without calling `OpenProcess`.
  4. For all other PIDs, open `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)` directly (never request `PROCESS_TERMINATE` or `PROCESS_SET_INFORMATION`):
     - If `ERROR_INVALID_PARAMETER` (process exited mid-snapshot): skip entry.
     - If `AccessDenied` (protected system/PPL process): emit entry with `cpu_tenths: 0, memory_kb: 0` so parent-child tree links through intermediate elevated launchers remain intact where applicable, or zero metrics cleanly.
     - Otherwise query `GetProcessTimes` (`creation_time`, `kernel + user`) and `K32GetProcessMemoryInfo` (`WorkingSetSize / 1024`), update `CpuDeltaTracker`, and close the `HandleGuard` immediately.
  5. Prune dead `ProcessCacheKey` entries from `CpuDeltaTracker` at the end of every pass so memory stays `O(active_processes)`.
- `reset()` clears `CpuDeltaTracker`, calls `shrink_to_fit()`, and sets `last_sample_at = None`.

### 5.2 Process-Tree Rollup & Ranking (`src-tauri/src/modules/monitor/` & `src/modules/processes/processTree.ts`)

Define the canonical detached OS host launcher list in **both** `src-tauri/src/modules/monitor/culprits.rs` and `src/modules/processes/processTree.ts` (**[Engineering Call]**):

```text
OS_HOST_LAUNCHERS = [
  "explorer.exe",
  "wininit.exe",
  "services.exe",
  "svchost.exe",
  "winlogon.exe",
  "sihost.exe",
  "userinit.exe",
]
```

A child process `proc` with `parent` is detached into an independent root (`effective_parent = None`) when `OS_HOST_LAUNCHERS` contains `parent.name` (ASCII case-insensitive) **and** `!proc.name.eq_ignore_ascii_case(&parent.name)`.

Add a pure, deterministic submodule `src-tauri/src/modules/monitor/culprits.rs` (zero OS calls, 100% unit- and `proptest`-testable) that mirrors `src/modules/processes/processTree.ts`:

1. **Deduplicate & attach parents:** Index `RawProcessUsage` by `pid` (excluding `pid == 0`). Set `effective_parent(pid) = Some(parent_pid)` iff `parent_pid != pid`, `by_pid.contains_key(&parent_pid)`, and **not** a detached OS host launcher child as defined above.
2. **Cycle-safe spanning forest:** Run the iterative 3-color (`unvisited` / `visiting` / `done`) functional-graph pass, detaching the minimum `pid` in any cycle (`effective_parent.insert(min_pid, None)`).
3. **Subtree aggregation per root:**
   - `process_count: u32` = `1 + descendant_count` (saturating).
   - `sum_cpu_tenths: u32` = sum of `cpu_tenths` across root + descendants, clamped to `1000` (`100.0%`), converted to `cpu_usage_percent: f32 = (clamped_tenths as f32) / 10.0`.
   - `sum_memory_bytes: f64` = `(sum of u64::from(memory_kb) across root + descendants).saturating_mul(1024) as f64`.
   - Root identity uses the root process's `pid` and `name`.
4. **Top-3 selection (`MAX_TOP_CONSUMERS = 3`):**
   - `top_cpu`: If `!cpu_ready`, return `Vec::new()`. Otherwise filter roots with `sum_cpu_tenths > 0` (`>= 0.1%`), sort by `sum_cpu_tenths` desc → `sum_memory_kb` desc → ASCII case-insensitive `name` asc → `pid` asc, and take up to `3`.
   - `top_memory`: Filter roots with `sum_memory_kb > 0`, sort by `sum_memory_kb` desc → `sum_cpu_tenths` desc → ASCII case-insensitive `name` asc → `pid` asc, and take up to `3`.

#### Lifecycle Integration in `MonitorModule`
- `MonitorModule` holds `usage_reader: Arc<dyn ProcessUsageReader>`.
- `MonitorModule::top_consumers(&self) -> Result<MonitorTopConsumers, AppError>`:
  - Acquires `op_gate.read()`, checks `self.lifecycle.ensure_active("Monitor")?`, calls `self.usage_reader.sample_usage()?`, runs `rollup_top_consumers(...)`, and stamps `captured_at_ms = now_unix_ms()`.
- `MonitorModule::stop(&self)` and `MonitorModule::set_ui_consumers_visible(&self, false)` both invoke `self.usage_reader.reset()` so hiding Caliber to the tray or disabling `Monitor` immediately releases cached CPU delta baselines.

### 5.3 IPC Contract (`src-tauri/src/modules/monitor/types.rs` & `src-tauri/src/ipc/commands.rs`)

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TopConsumerEntry {
    pub pid: u32,
    pub name: String,
    pub process_count: u32,
    pub cpu_usage_percent: f32,
    pub memory_bytes: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MonitorTopConsumers {
    pub cpu_ready: bool,
    pub top_cpu: Vec<TopConsumerEntry>,
    pub top_memory: Vec<TopConsumerEntry>,
    pub captured_at_ms: f64,
}
```

New Tauri command in `src-tauri/src/ipc/commands.rs` (registered in `src-tauri/src/ipc/mod.rs` and binding generator test):

```rust
#[tauri::command]
#[specta::specta]
pub async fn get_monitor_top_consumers(
    state: State<'_, AppRuntime>,
) -> Result<MonitorTopConsumers, AppError> {
    let monitor = state.monitor();
    run_blocking("Monitor top consumers", move || monitor.top_consumers()).await
}
```

*(Read-only telemetry query: never writes to `AuditLog`.)*

### 5.4 Unified Navigation Deep-Link Grammar (`src/shared/navigation.ts`)

Create `src/shared/navigation.ts` to encode and parse `MainSection` query strings without changing the Rust `MainNavigateEvent { section, query }` wire schema:

```ts
export type ProcessesDeepLink =
  | { kind: "port"; portQuery: string }
  | {
      kind: "top";
      metric: "cpu" | "memory";
    }
  | {
      kind: "focus";
      metric: "cpu" | "memory";
      pid: number;
      processName: string;
    }
  | { kind: "raw_search"; query: string };
```

Canonical query formats for `section === "processes"`:
- `port:3000` → `{ kind: "port", portQuery: "3000" }` *(100% backward-compatible)*
- `top:cpu` → `{ kind: "top", metric: "cpu" }`
- `top:memory` → `{ kind: "top", metric: "memory" }`
- `focus:cpu:8820:cargo.exe` (using `encodeURIComponent(processName)`) → `{ kind: "focus", metric: "cpu", pid: 8820, processName: "cargo.exe" }`
- `focus:memory:4100:Code.exe` → `{ kind: "focus", metric: "memory", pid: 4100, processName: "Code.exe" }`

#### `AppShell.tsx` & Disabled-Module Preservation
- Update `AppShell.navigateTo(next, query)`:
  - When `next === "processes"`, parse via `parseProcessesDeepLink(query)`:
    - `kind === "port"` → `setProcessesTab("ports")`.
    - `kind === "top"` or `kind === "focus"` → `setProcessesTab("processes")`.
- Update `MonitorView` callbacks in `AppShell.tsx`:
  - Replace generic `onOpenProcesses={() => navigateTo("processes")}` with `onInspectProcesses={(deepLinkQuery) => navigateTo("processes", deepLinkQuery)}`.
- **Disabled `Processes` handoff:** In `ProcessesView.tsx`, only consume/clear `initialQuery` once `isModuleActive` is `true` (matching `HygieneView.tsx`'s deferred `lastConsumedKeyRef` pattern at lines 120–165!). Thus, if `Processes` is currently disabled (`Zero Cost`), clicking `[cargo.exe · 41.2%]` in `Monitor` navigates to `Processes`, shows the calm `Processes module is disabled` state, and as soon as the user clicks `Enable Processes`, the preserved `focus:cpu:8820:cargo.exe` intent executes automatically. Navigating away to another module clears any unconsumed `navRequest.query`.

### 5.5 Frontend UX: `MonitorView` & `FocusLens`

#### On-Demand Polling Hook (`useTopConsumers` in `src/modules/monitor/`)
- Active **only** when `isModuleActive && !paused && !docHidden && (selectedChannel === "cpu" || selectedChannel === "memory")`.
- Non-overlapping timer loop:
  - Immediately fetches `commands.getMonitorTopConsumers()` on activation.
  - If the response has `cpuReady === false` and `selectedChannel === "cpu"`, schedules one fast prime follow-up after **`400ms`**; otherwise schedules the next poll after **`2000ms`**.
  - Cancels in-flight results on unmount, module disable, pause, window hide (`visibilitychange`), or switching to `GPU` / `FPS`.
  - Transient errors never overwrite `MonitorView`'s main `actionError` banner or degrade `ModuleStateView`; they surface only as a calm muted fallback inside the `Top Active` strip.

#### `FocusLens.tsx` Visual & Interaction Spec
- **`CPU` and `Memory` channels:**
  - Header right action:
    - On `CPU`: `Inspect CPU` + `ArrowUpRight` → calls `onInspectProcesses("top:cpu")`.
    - On `Memory`: `Inspect Memory` + `ArrowUpRight` → calls `onInspectProcesses("top:memory")`.
  - Below the `<dl>` metric grid, render a single hairline-separated row (`border-t border-[var(--border-subtle)] pt-3`) with fixed minimum height (`min-h-7`) to prevent vertical layout shift:
    - Inline label `Top Active` (`text-xs font-medium text-[var(--ink-muted)]`, inline beside chips—never an uppercase eyebrow above a heading).
    - **Warming up state** (`selectedChannel === "cpu"` and `!cpuReady` or initial load with no prior data): muted inline text `Sampling active processes...`.
    - **Quiet idle state** (`topCpu.length === 0` once ready): muted inline text `No active processes above 0.1% CPU`.
    - **Unavailable state** (query error with no cached data): muted inline text `Process attribution unavailable`.
    - **Ready state:** Up to 3 tactile `<button type="button">` chips (`caliber-pressable inline-flex items-center gap-1.5 rounded-md border border-[var(--border-subtle)] bg-[var(--well)]/75 px-2 py-1 text-xs hover:border-[var(--border-default)] hover:bg-[var(--surface-hover)]`):
      - Process name (`max-w-[18ch] truncate font-medium text-[var(--ink-primary)]`),
      - Group count if `processCount > 1` (`font-mono tabular-nums text-[var(--ink-muted)]`, e.g., `(14)`),
      - Formatted metric (`font-mono font-medium tabular-nums text-[var(--ink-secondary)]`: `41.2%` on CPU; `formatBytes(entry.memoryBytes)` on Memory),
      - Trailing `ArrowUpRight` (`h-3 w-3 shrink-0 text-[var(--ink-muted)]`),
      - Accessible `aria-label`: e.g., `"Inspect cargo.exe (41.2% CPU) in Processes"`.
- **`FPS` channel:**
  - When `fps.status.state === "running" && fps.sample`, upgrade the static game badge (`Gamepad2` + `processName` + `#processId`) into a clickable `<button type="button">` with trailing `ArrowUpRight` (`aria-label="Inspect {processName} (PID {processId}) in Processes"`), invoking `onInspectProcesses(encodeProcessesFocusLink("cpu", fps.sample.processId, fps.sample.processName))`.

### 5.6 Frontend UX: `ProcessesView` & `ProcessExplorerTab` Spotlight

- **`ProcessesView.tsx`:**
  - When `isModuleActive` and a new `initialQuery` arrives (`initialQuery` + `initialQueryNonce`):
    - `port`: switch tab to `"ports"`, set `query = portQuery`, clear spotlight.
    - `top`: switch tab to `"processes"`, set `query = ""`, pass external sort request `{ sortKey: metric, sortDir: "desc", nonce }` to `ProcessExplorerTab`, clear spotlight.
    - `focus`: switch tab to `"processes"`, set `query = ""`, pass external sort request `{ sortKey: metric, sortDir: "desc", nonce }` and spotlight request `{ pid, processName, nonce }` to `ProcessExplorerTab`.
  - **[Engineering Call — Cold/Stale CPU Prime on `cpu` Deep-Link]:** Keep `ProcessesSnapshot` wire types untouched so existing `Port Finder` and `Memory` polling contracts stay unchanged. When `ProcessesView` consumes a `cpu`-metric deep-link (`top:cpu` or `focus:cpu:...`) and the first arrived `snapshot.processes` is non-empty with **all** `cpuTenths === 0` (cold baseline or `> 10s` stale reset on `Win32ProcessesPlatform`), schedule one fast `400ms` follow-up `refresh()` so live CPU percentages populate almost immediately instead of waiting a full `2000ms` interval.
- **`ProcessExplorerTab.tsx`:**
  - Sync `sortKey` and `sortDir` when an external sort request `nonce` changes (render-time state sync pattern matching `HygieneView.tsx`, avoiding `set-state-in-effect` lint violations).
  - **Spotlight resolution once `processes` snapshot is non-empty:**
    1. Locate `pid` in `processes`.
    2. If **found**:
       - In `Tree` view, walk `effectiveParent` ancestors of `pid`; for any ancestor that is currently collapsed (`defaultCollapsed ? !toggledPids.has(ancestorPid) : toggledPids.has(ancestorPid)`), toggle it open in `toggledPids` so the target row is guaranteed visible in `orderedRows`.
       - Scroll `scrollRef.current` so `targetRowIndex * ROW_HEIGHT_PX` is centered inside the table viewport (`behavior: prefersReducedMotion ? "auto" : "smooth"`). **[Engineering Call]:** If the initial scroll ran on an all-zero cold CPU snapshot (`metric === "cpu"` and all `cpuTenths === 0`), re-center the scroll once on the subsequent primed snapshot when real CPU deltas re-rank the table (provided the user has not manually scrolled, sorted, or searched in the meantime) so the spotlighted culprit never jumps out of view.
       - Apply spotlight state to `pid` for `6000ms` (or until the user manually changes sort, types in search, or clicks another row): full-row tint `bg-[color-mix(in_oklab,var(--accent)_12%,transparent)]` with `shadow-[inset_0_0_0_1px_color-mix(in_oklab,var(--accent)_35%,transparent)]` (zero one-sided accent bars, full Forced Colors compatibility via `outline` fallback).
    3. If **not found** (process already exited before snapshot arrived):
       - Clear spotlight, keep table at top sorted by requested `metric ↓`, and invoke `onTargetExited(processName, pid)` so `ProcessesView` shows a non-alarmist `ToastNotice`: `"{processName} (PID {pid}) has already exited."`.

### 5.7 Command Palette (`src/app/palette/commandParser.ts`)

Add two workbench/processes commands in `buildPaletteCommands`:
- When `ctx.processesEnabled` is `true`:
  - `top cpu` (`id: "processes-top-cpu"`, group `"Processes"`, description: `"Open Processes ranked by highest CPU usage"`, keywords: `"top cpu high processor culprit spike usage processes"`, action: `{ type: "navigate", section: "processes", query: "top:cpu" }`, `priorityMatch: /^top\s+cpu\b/.test(normalized)`).
  - `top ram` (`id: "processes-top-ram"`, group `"Processes"`, description: `"Open Processes ranked by highest memory usage"`, keywords: `"top ram memory high culprit leak usage processes"`, action: `{ type: "navigate", section: "processes", query: "top:memory" }`, `priorityMatch: /^top\s+(?:ram|mem|memory)\b/.test(normalized)`).
- When `ctx.processesEnabled` is `false`:
  - Extend `processes-enable` keywords with `"top cpu ram memory culprit"` and set `priorityMatch: Boolean(dynPort) || /^top\s+(?:cpu|ram|mem|memory)\b/.test(normalized)` so typing `top cpu` while `Processes` is disabled surfaces `Enable Processes module` first.

---

## 6. What Is Left to the Builder

The following implementation-level details are intentionally left to the builder's judgment within `docs/ENGINEERING_RULES.md`:

- Exact module file organization for the shared `CpuDeltaTracker` inside `src-tauri/src/core/platform/` (`cpu_tracker.rs` vs `pub(crate)` items in `core/platform/processes.rs`), provided zero `unsafe` escapes `core/platform/` and zero cross-module imports occur between `modules/monitor` and `modules/processes`.
- Exact helper hook filename inside `src/modules/monitor/` (`useTopConsumers.ts` vs integration inside `useMonitorState.ts`), provided polling strictly stops when `selectedChannel` is `"gpu"` or `"fps"`, when `paused` is `true`, when `document.visibilityState === "hidden"`, or when `Monitor` is disabled.
- Exact scroll-centering pixel clamp calculation on `scrollRef.current` in `ProcessExplorerTab.tsx` and exact test fixture process names.

---

## 7. Verification & Testing Strategy

All 9 sequential quality gates must pass with zero warnings or suppressions:

1. **Rust Unit & Property Tests (`cargo test`):**
   - `culprits.rs`: detached `OS_HOST_LAUNCHERS` child roots (`explorer.exe`, `wininit.exe → services.exe → svchost.exe → WindowsTerminal.exe → pwsh.exe → cargo.exe`), multi-level process-tree rollup (`Code.exe` + children), `proptest` shuffle-invariance & cycle-breaking parity with `processTree.ts`, `pid == 0` exclusion, top-3 ordering & tie-breaking, `!cpu_ready` cold-tick empty `top_cpu` with populated `top_memory`.
   - `Win32ProcessUsageReader` & `CpuDeltaTracker`: stale-baseline reset after `> 10s` gap across both `Monitor` and `Processes` trackers, `MonitorModule::stop()` and `set_ui_consumers_visible(false)` resetting tracker state, `ErrorCode::ModuleDisabled` when `Monitor` is stopped.
   - `ts_bindings_are_up_to_date`: clean `tauri-specta` TypeScript export with zero BigInt or serde-phase errors.
2. **Frontend Unit, Property & Component Tests (`pnpm test`):**
   - `processTree.test.ts`: parity tests verifying `wininit.exe` / `services.exe` / `svchost.exe` detach independent child services and DCOM-launched apps (`WindowsTerminal.exe`, `MsMpEng.exe`) instead of collapsing them into `wininit.exe`.
   - `navigation.test.ts` (`fast-check` round-trip property tests for `focus` / `top` / `port` deep-link encoding & decoding with arbitrary Unicode/special process names).
   - `MonitorView.test.tsx`: `Top Active` rendering on `CPU` and `Memory` channels, 400ms prime follow-up when `cpuReady: false`, zero polling when paused or switched to `GPU`/`FPS`, chip click emitting `focus:cpu:...` / `focus:memory:...`, clickable FPS game badge emitting `focus:cpu:...`.
   - `ProcessesView.test.tsx` & `AppShell.test.tsx`: navigating from `Monitor` opens `"processes"` tab (never `"ports"`), applies `CPU ↓` / `Memory ↓` sort, triggers one-shot `400ms` prime + scroll re-center when landing on an all-zero cold CPU snapshot, spotlights & expands parent branch for nested target PID, emits toast notice when target PID already exited, and preserves pending deep-link across `Enable Processes` when `Processes` starts disabled.
   - `commandParser.test.ts`: `top cpu`, `top ram`, `top memory` matching in both enabled and disabled `Processes` states.
3. **UI Craft Check:**
   - Run `impeccable detect --json --changed` after UI implementation and verify layout at `720px`, `1200×720`, and `1440px+` in Dark and Light themes.
