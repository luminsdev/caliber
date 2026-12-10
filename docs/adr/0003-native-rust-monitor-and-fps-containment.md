# ADR-0003: Native Rust Monitor & FPS Engine with Win32 Job Object Containment

## Status

Accepted

## Date

2026-12-09

## Context

[ADR-0001](0001-modular-workbench-architecture.md) originally proposed porting Pulse's (`../hardware-monitoring`) `.NET` `fps-sidecar` intact into `src-tauri/sidecar/` for Milestone 3 (`monitor`).

Inspection of the sibling `../hardware-monitoring` repository before starting Milestone 3 revealed two important facts:

1. **`.NET` `fps-sidecar` is a thin ~950-line wrapper, not a complex native library:**
   - `RtssSharedMemoryReader.cs` (~340 LOC) simply calls Win32 `OpenFileMappingW("RTSSSharedMemoryV2")` + `MapViewOfFile` and decodes little-endian `u32` offsets — the exact same read-only shared-memory pattern already written in pure Rust for `hwinfo_sensors.rs`.
   - `PresentMonService.cs` (~550 LOC) simply discovers and spawns Intel's MIT-licensed C++ console binary (`PresentMon-2.4.1-x64.exe`, 905 KB), parses CSV rows from `stdout`, filters non-game processes, and aggregates 1-second FPS / frame time / 1% low / 0.1% low metrics.
   - Carrying `.NET 10` (`<SelfContained>false</SelfContained>`) forces every end user to install the .NET 10 Runtime (or adds ~60–70 MB self-contained installer bloat), requires the .NET SDK in CI and local builds, adds ~25–40 MB CLR RAM overhead, and introduces unnecessary double-process nesting (`caliber -> fps-sidecar -> presentmon`) plus JSON-over-stdout IPC.
2. **Windows CPU temperature has an OS security boundary:**
   - Direct CPU package/core temperature reads on x86-64 Windows require Ring-0 instructions (`RDMSR` on Intel, PCI/SMN SMU access on AMD), which require a WHQL/EV-signed kernel driver. Bundling kernel drivers (`WinRing0`, `PawnIO`) violates Caliber's non-negotiable Zero-Kernel-Driver & Standard-User-Default invariant.
   - Read-only **HWiNFO64 Shared Memory** (`Global\HWiNFO_SENS_SM2`) remains the highest-accuracy zero-driver source for CPU package, per-core temperatures, package power, and GPU hotspot.
   - On laptops whose firmware exposes valid ACPI thermal zones, Windows Win32 PDH `\Thermal Zone Information(*)\Temperature` works under Standard User with zero external apps — provided static desktop BIOS placeholders (e.g., stuck `27.8°C` / `301 K` stubs) are strictly filtered out and approximate readings are clearly labeled.

## Decision Drivers

- **Single-language backend & zero `.NET` dependency:** Eliminate `.NET SDK` from CI/dev builds and `.NET Runtime` from end-user machines while reducing idle/active memory footprint.
- **Zero-cost when disabled & zero orphan processes:** Disabled `monitor` or disabled FPS tracking must hold zero threads, timers, handles, or child processes; any spawned `PresentMon` child must be guaranteed to terminate even if `caliber.exe` crashes abruptly.
- **Zero kernel drivers & Standard User default:** Never bundle Ring-0 drivers (`WinRing0`, `PawnIO`), never require default UAC elevation, and keep HWiNFO64 and RTSS access strictly read-only.
- **Accurate, honest telemetry:** Keep Intel's proven MIT-licensed `PresentMon-2.4.1-x64.exe` ETW consumer rather than building an error-prone custom DXGI/D3D/DWM ETW state machine; never display fake desktop ACPI placeholder temperatures as real CPU die sensors.
- **Bounded scope & safe-bundle verifiability:** Keep vendored assets minimal, license-documented, SHA-256 verified, and passing `pnpm verify:safe-bundle`.

## Considered Options

### Option 1: Port Pulse's `.NET` `fps-sidecar` Intact (Original ADR-0001 Plan)

Copy `src-tauri/sidecar/fps-sidecar` (.NET 10) into Caliber, add a PowerShell build script, and wrap `fps-sidecar.exe` in a Win32 Job Object.

- **Pros:** Minimal code translation from Pulse.
- **Cons:** Permanently drags `.NET 10 SDK` into CI/builds, imposes `.NET 10 Runtime` prerequisite (or ~65 MB self-contained bloat) on users, adds CLR RAM overhead, and maintains a redundant process hop (`caliber -> fps-sidecar -> presentmon`).

### Option 2: Separate Rust `fps-sidecar` Binary (`externalBin`)

Rewrite `fps-sidecar` in Rust as a standalone executable bundled via Tauri `externalBin`.

- **Pros:** Eliminates `.NET` and isolates RTSS/CSV parsing in a child process.
- **Cons:** Unnecessary complexity — Rust parses copied, bounds-checked byte slices safely in-process (identical to `hwinfo_sensors`), while `PresentMon-2.4.1-x64.exe` is already an isolated external OS process. Still requires extra `externalBin` staging scripts and stdout JSON IPC.

### Option 3: In-Process Rust Monitor & FPS Engine + Direct Win32 Job Object Containment for Optional Bundled `PresentMon` (Selected)

Eliminate `fps-sidecar` completely. Implement RTSS shared-memory reading and PresentMon CSV stdout aggregation natively in Rust inside `src-tauri/src/modules/monitor/fps/`, with Win32 FFI isolated in `src-tauri/src/core/platform/`:

1. **RTSS Shared Memory (Priority #1, in-process, no admin):** Read-only `OpenFileMappingW("RTSSSharedMemoryV2")` via shared `core/platform/monitor.rs` helper; zero child processes.
2. **Intel `PresentMon-2.4.1-x64.exe` (Fallback #2, lazy child in Win32 Job Object):** Vendor official 905 KB MIT-licensed `PresentMon-2.4.1-x64.exe` + `LICENSE-PresentMon.txt` in `src-tauri/vendor/presentmon/`, staged via Tauri `bundle.resources` (no `externalBin` pre-copy script, no `tauri-plugin-shell`). Spawned directly by Rust only when FPS tracking is enabled and RTSS is absent, immediately assigned to a Win32 Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`), and auto-stopped after 120 seconds with no detected game.
3. **Composable `SensorProvider` Chain:** Read-only **HWiNFO64 Shared Memory** primary (`Global\HWiNFO_SENS_SM2` / `Local\HWiNFO_SENS_SM2`) → strictly filtered **Win32 PDH ACPI Thermal Zone** best-effort fallback for laptops (explicitly tagged as `ACPI` approximate; desktop static stubs rejected).
4. **Core Diagnostics & Config-Driven Prometheus:** Promote self-footprint process-tree diagnostics to `src-tauri/src/core/diagnostics.rs`, host the localhost-only (`127.0.0.1`) Prometheus exporter (`caliber_*` metrics) inside `modules/monitor/prometheus.rs` controlled by `AppConfig` v5, and stream live telemetry to `MonitorView` and `MiniShell`.

- **Pros:** 100% Rust backend (zero `.NET`), zero intermediate sidecar process, minimal RAM/installer footprint, direct Job Object containment of `PresentMon`, clean `SensorProvider` trait for future extensions (e.g., LHM WMI or AMD ADLX), and simpler CI.
- **Cons:** Supersedes the `.NET fps-sidecar` clause of ADR-0001; requires porting RTSS/PresentMon logic (~500 LOC) to Rust with full unit and property-based test parity.

### Option 4: 100% Pure-Rust ETW Frame-Time Tracer (Eliminate `PresentMon.exe` Too)

Replace Intel `PresentMon-2.4.1-x64.exe` with a custom Rust ETW consumer listening to `DXGI`/`D3D9`/`DxgKrnl`/`Dwm-Core`.

- **Pros:** Zero third-party executables in `vendor/`.
- **Cons:** Massive maintenance burden (~15,000+ LOC of subtle DX9/11/12/Vulkan/DWM flip-model state tracking across Windows versions) with zero privilege advantage (still requires `Performance Log Users` or Admin for ETW).

## Decision

Adopt **Option 3: In-Process Rust Monitor & FPS Engine + Direct Win32 Job Object Containment for Optional Bundled `PresentMon`**, superseding the `.NET fps-sidecar` portion of [ADR-0001](0001-modular-workbench-architecture.md) and bumping `AppConfig` to schema version `5`.

## Rationale

1. **Maximum reliability per line of code:** Rewriting the ~950-line `.NET` wrapper in Rust removes an entire runtime ecosystem (`.NET 10`) while keeping Intel's MIT-licensed 905 KB `PresentMon` binary avoids re-implementing years of Windows graphics ETW heuristics.
2. **Stronger process containment:** Assigning `PresentMon-2.4.1-x64.exe` directly from Rust into a `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` Job Object guarantees zero orphaned ETW trace processes on clean exit, module disable, 120-second idle auto-stop, or abrupt host crash.
3. **Honest thermal telemetry under zero-driver constraints:** HWiNFO64 SHM delivers exact package/per-core/power readings when running; a strictly filtered PDH ACPI fallback gives laptop users out-of-the-box approximate temperature without ever misleading desktop users with stuck `27.8°C` BIOS placeholders.

## Consequences

### Positive

- Caliber's entire backend and CI remain 100% Rust + Node/pnpm — zero `.NET SDK`, zero `.NET Runtime`, zero `src-tauri/sidecar/` project.
- Lower memory footprint and faster FPS activation (no CLR startup, no JSON stdout hop).
- Tauri `bundle.resources` stages `PresentMon-2.4.1-x64.exe` + `LICENSE-PresentMon.txt` directly from `src-tauri/vendor/presentmon/` without custom pre-build copy scripts or `tauri-plugin-shell` permissions.
- Existing `v1`–`v4` `config.json` files migrate forward automatically and atomically to `v5`.

### Negative

- Introduces two new Rust crates (`nvml-wrapper = "0.10"`, `httparse = "1.10"`) and three additional `windows` crate features (`Win32_System_Performance`, `Win32_System_JobObjects`, `Win32_System_Diagnostics_Etw`), all MIT/Apache-2.0 compatible with `src-tauri/deny.toml`.
- Adds a 905 KB MIT-licensed Intel binary (`PresentMon-2.4.1-x64.exe`) and its license text to `src-tauri/vendor/presentmon/` plus `THIRD_PARTY_NOTICES.md`.

### Risks & Mitigations

- **Risk:** Corrupt or maliciously crafted shared memory in `HWiNFO_SENS_SM2` or `RTSSSharedMemoryV2` causes out-of-bounds reads or huge allocations.
  - **Mitigation:** `core/platform/monitor.rs` enforces a strict 16 MB upper bound, maps header first to validate offsets/entry sizes with checked arithmetic, copies into a bounded `Vec<u8>`, and immediately unmaps/closes handles via RAII guards. Pure-Rust parsers operate exclusively on `&[u8]` slices and are covered by `proptest` fuzz suites.
- **Risk:** `PresentMon-2.4.1-x64.exe` fails to assign to the Job Object, hangs on exit, or leaves an active `CaliberFPS` Windows ETW kernel trace session running if killed abruptly.
  - **Mitigation:** If `AssignProcessToJobObject` fails immediately after spawn, the child is terminated and reaped synchronously before returning an error. On graceful stops (module disable, FPS toggle off, 120s idle pause, app exit), Caliber calls Win32 `ControlTraceW(EVENT_TRACE_CONTROL_STOP)` on the named `CaliberFPS` ETW session first (stopping kernel event collection cleanly and allowing `PresentMon` to exit within `<= 150ms`), then drops the `Win32JobObject` handle to guarantee zero orphan processes even if `PresentMon` stalls, followed by a defensive ETW stop check. On abrupt host crash, `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` kills `PresentMon` immediately and `--stop_existing_session` cleans up any stale session on next launch.
- **Risk:** Desktop ACPI thermal zones emit bogus static temperatures (e.g., `27.8°C` / `301 K`).
  - **Mitigation:** `AcpiThermalSensorProvider` enforces plausible Celsius bounds (`20.0..=115.0`), rejects well-known static BIOS dummy values (`~26.85°C` / `~27.85°C`), detects frozen counters across changing CPU loads, and explicitly tags all ACPI readings as approximate (`TemperatureSource::AcpiThermalZone`).
- **Risk:** Prometheus exporter accidentally exposed to LAN or abused by slow/malformed HTTP clients.
  - **Mitigation:** Strictly enforces `Ipv4Addr::LOCALHOST` (`127.0.0.1`), caps request buffer at 8 KB, enforces 2-second read/write deadlines, parses strictly via `httparse`, and refuses chunked/malformed requests (`400`/`405`).

## Security, Privilege & Reversibility

- **Privilege impact:** Standard User by default. Zero kernel drivers. Read-only `FILE_MAP_READ` access to HWiNFO64 and RTSS. `PresentMon` ETW capture works when the user belongs to Windows' `Performance Log Users` group (or runs elevated) and degrades cleanly with actionable guidance when denied.
- **Data/system mutation impact:** Monitor telemetry, HWiNFO64/RTSS reads, ACPI PDH queries, and Self-Footprint Diagnostics are strictly read-only. Configuration changes (`update_monitor_config`, `set_fps_tracking`) are persisted atomically via `AppConfig` and recorded in `AuditLog`.
- **Reversibility:** High — `modules/monitor/` is strictly isolated behind the `Module` trait; disabling Monitor stops all samplers, FPS workers, `PresentMon` child processes, and the Prometheus listener with zero residual OS handles.

## Implementation Notes

- Implementation lives in `src-tauri/src/modules/monitor/`, `src-tauri/src/core/diagnostics.rs`, `src-tauri/src/core/platform/{job_object,monitor}.rs`, and `src/modules/monitor/` (transient working design spec retired from the repository per `docs/ENGINEERING_RULES.md`).
- Update `docs/ARCHITECTURE.md` and `docs/ENGINEERING_RULES.md` once Milestone 3 ships to reflect the removal of the `.NET` sidecar references.
- Verify `PresentMon-2.4.1-x64.exe` SHA-256 (`D74183E7AE630F72CD3690BE0373ECBFDC6CBB86578148AAB8FA2A7166068F34`), keep `LICENSE-PresentMon.txt` alongside it, add `THIRD_PARTY_NOTICES.md`, and run `pnpm verify:safe-bundle`.

## Related Decisions

- [ADR-0001: Rebrand and Rebuild as a Modular Windows System Workbench](0001-modular-workbench-architecture.md)
- [PRODUCT.md](../../PRODUCT.md)
- [docs/ARCHITECTURE.md](../ARCHITECTURE.md)
- [docs/ENGINEERING_RULES.md](../ENGINEERING_RULES.md)
- [DESIGN.md](../../DESIGN.md)
