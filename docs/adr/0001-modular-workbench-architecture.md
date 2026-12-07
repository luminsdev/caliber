# ADR-0001: Rebrand and Rebuild as a Modular Windows System Workbench

## Status

Accepted

## Date

2026-12-07

## Context

The predecessor project (**Pulse**, maintained in the sibling `hardware-monitoring` repository) successfully proved a low-overhead Windows hardware telemetry stack using Tauri v2, Rust, React 19, external read-only HWiNFO64 shared memory, a lazy `.NET` FPS sidecar (RTSS + bundled PresentMon), Mini Mode overlay, self-footprint diagnostics, and an opt-in local Prometheus exporter.

However, passive telemetry alone hits a utility ceiling in daily desktop use. Expanding the product into an everyday Windows system workbench (combining telemetry with power/awake controls, process/port management, safe dev/system cleanup, startup management, and a global Command Palette) changes the core product identity and architectural requirements:

- Pulse's current backend wires ad-hoc `AppState` structs, `Result<_, String>` commands, env-var feature flags (`PULSE_METRICS_ENABLED`), and a single-screen dashboard.
- Adding mutating Windows controls (killing processes, modifying startup entries, cleaning caches, switching power plans) introduces much higher safety, auditability, error-modeling, and lifecycle-isolation requirements than read-only monitoring.
- The product will be dogfooded as a personal daily driver first, then prepared for public open-source release.

## Decision Drivers

- **Zero-cost modularity:** Disabled utilities must consume zero background threads and zero CPU.
- **Trust-by-design safety:** Standard User execution by default, zero bundled kernel drivers, dry-run/Recycle-Bin-first mutations, and complete local audit logging.
- **Type-safe Rust ↔ TypeScript boundary:** Eliminate hand-synchronized IPC contracts as command and event counts grow.
- **Maintainable open-source structure:** New contributors (and coding agents) must be able to understand module boundaries and test behavior without touching live OS state.
- **Preserve proven engineering work:** Do not discard battle-tested HWiNFO64, RTSS/PresentMon sidecar, Prometheus exporter, or visual design assets unnecessarily.

## Considered Options

### Option 1: Clean-Room Modular Monolith (`Caliber`) with Selective Porting from Pulse

Create a clean repository (`caliber`) built around a strict vertical-slice Modular Monolith (`core/` + isolated `modules/{monitor,power,processes,hygiene}`), typed `AppError`, `tauri-specta` IPC bindings, versioned atomic `AppConfig`, `AuditLog`, isolated `core/platform/` Win32 adapters, and Win32 Job Object sidecar containment. Port proven telemetry engines from Pulse into `modules/monitor/` incrementally.

- **Pros:**
  - Establishes strict boundaries, lints, CI gates, and safety primitives (`AppError`, `AuditLog`, `ModuleRegistry`) from commit one.
  - Keeps Pulse completely intact as a working reference and rollback baseline during migration.
  - Clean git history and naming (`Caliber`) ready for future open-source publication.
- **Cons:**
  - Upfront scaffolding cost (Milestone 0) before daily usage begins.
  - Requires disciplined porting of `monitor` components to avoid regressing edge cases already solved in Pulse.

### Option 2: Evolve Pulse In-Place on a Feature Branch

Keep the `hardware-monitoring` repository, rename identifiers in place, and gradually refactor `src-tauri/src/` and `src/features/` into modular slices.

- **Pros:**
  - Preserves continuous git history and immediately compiles existing code.
  - Lower initial setup effort.
- **Cons:**
  - Legacy coupling (`Result<_, String>`, hand-maintained `src/types/stats.ts`, single-window dashboard assumptions, Pulse-specific scripts/docs/runtime artifacts) creates drag and makes strict lints (`deny(unwrap_used)`, module isolation) harder to enforce cleanly.
  - Higher risk of breaking the working Pulse tool while experimenting with new architecture.

### Option 3: Multi-Process / Micro-Plugin Architecture (Separate Binaries per Utility)

Build each Windows utility as a standalone executable coordinated by a thin launcher.

- **Pros:**
  - Hard OS-level fault isolation between utilities.
- **Cons:**
  - Excessive packaging, IPC serialization, memory overhead, and Windows Defender false-positive surface for a personal/open-source desktop app.
  - Poor fit for shared live telemetry streams (`EventBus`) across `monitor`, `power`, and future automation.

## Decision

Adopt **Option 1: Clean-Room Modular Monolith (`Caliber`) with Selective Porting from Pulse**, locking v1.0 scope to four modules (`monitor`, `power`, `processes`, `hygiene`) plus the App Shell (`main`, `mini`, `palette` windows, persistent `AppConfig`, and `AuditLog`).

## Rationale

Option 1 provides the cleanest long-term foundation for a production-ready open-source Windows utility:

1. Safety invariants (`AppError`, `AuditLog`, isolated `unsafe` in `core/platform/`, atomic `AppConfig`, Win32 Job Objects) are far cheaper and more reliable to establish at the root of a fresh architecture than to retrofit into a single-purpose telemetry app.
2. Keeping Pulse untouched eliminates migration anxiety and provides a verified reference implementation when porting HWiNFO64 shared-memory parsing, `fps-sidecar`, and Prometheus metrics.
3. A single modular Rust binary (plus only the existing lazy `.NET` FPS sidecar where Windows PresentMon/RTSS integration demands it) keeps footprint, installer simplicity, and AV cleanliness optimal.

## Consequences

### Positive

- Clear vertical-slice ownership across Rust and React makes features independently testable and easy to disable at zero runtime cost.
- Generated IPC contracts (`tauri-specta`) eliminate manual Rust/TS type drift.
- Repository stays clean of personal configs, legacy migration noise, and Pulse-specific experiments, making eventual open-source release straightforward.

### Negative

- Milestone 0 requires building the App Shell, `core/` kernel, and CI quality gates before new user-facing features ship.
- Selective porting from Pulse must be paired with regression tests to ensure subtle Windows edge cases (transparent mini-window shadow, sensor lease lifecycle, PresentMon discovery) are preserved.

### Risks & Mitigations

- **Risk:** Over-engineering the `core/` kernel before shipping usable tools leads to stalled momentum.
  - **Mitigation:** Keep Milestone 0 minimal (Shell + `ModuleRegistry` + `AppConfig` + `AppError` + `AuditLog` + CI), then ship `power` and `processes` immediately for daily dogfooding alongside porting `monitor`.
- **Risk:** `tauri-specta` version compatibility with Tauri v2 / Rust toolchain changes.
  - **Mitigation:** Verify exact `tauri-specta` release compatibility against Tauri v2 during Milestone 0 scaffold; fall back to `ts-rs` + thin generated wrapper if `tauri-specta` blocks compilation.

## Security, Privilege & Reversibility

- **Privilege impact:** Standard User execution by default; no kernel drivers; HWiNFO64 and RTSS remain external read-only providers.
- **Data/system mutation impact:** Mutating modules (`power`, `processes`, `hygiene`) require preview/confirmation, Recycle-Bin-first deletion, path canonicalization checks, and `AuditLog` entries.
- **Reversibility:** High — Pulse remains intact in the sibling `hardware-monitoring` repository, and modular vertical slices allow individual modules to be removed or replaced independently.

## Implementation Notes

- **Milestone 0:** Initialize Tauri v2 + Rust + React 19 + pnpm scaffold, `core/` kernel, CI quality gates (`fmt`, `clippy`, `test`, `audit`, `deny`, `typecheck`, `lint`, `vitest`), and empty Modular Shell.
- **Milestone 1:** Implement `power` (Keep Awake + Power Plan) and Command Palette (`palette` window + global hotkey) for immediate daily value.
- **Milestone 2:** Implement `processes` (Process Explorer + Port Finder & Killer) and `hygiene` (Dry-run Dev/System Cache Cleaner + Startup Manager).
- **Milestone 3:** Port `monitor` from Pulse (CPU/RAM/GPU, HWiNFO64, lazy `fps-sidecar` with Win32 Job Object, Mini Mode, Prometheus exporter, self-diagnostics).

## Related Decisions

- [PRODUCT.md](../../PRODUCT.md)
- [docs/ARCHITECTURE.md](../ARCHITECTURE.md)
- [docs/ENGINEERING_RULES.md](../ENGINEERING_RULES.md)
