# AGENTS.md

Execution contract and routing map for coding agents working in **Caliber**.

> **Repository Stage:** `Milestone 2.5 + Cache Cleaner v2 Complete` (Tauri v2 + React 19 + `pnpm` scaffold, hardened `core/` kernel with `atomic_io`, `AppConfig` v4 recovery/sanitization, ring-buffered `AuditLog`, RAII `StoppableThread`, serialized `ModuleRegistry`, lazy `mini` + non-destructive `Alt+F4` + unified `tauri-specta` IPC, Swiss Precision Foundry UI, native Win32 `processes` collector with pinned-handle mutations + windowed Process Tree & Port Finder, `hygiene` 3-Layer Cache Cleaner v2 — live `C:\`/Recycle Bin telemetry, Tier 1/2 dynamic multi-root catalog with `%TEMP%` age guard, 7-kind manifest-verified Project Artifacts, strictly read-only Space Radar, scoped STA Explorer reveal, STA batched Recycle Bin, & Reversible Startup Manager — hardened `power` module, code-split Command Palette, and 6 `proptest`/`fast-check` property-testing suites). Next: Milestone 3 (`monitor` selective port from `../hardware-monitoring` + Win32 Job Object sidecar containment).

## Sources of Truth

Read the authoritative document before proposing structural changes:

| Concern | Canonical Source |
| :--- | :--- |
| Product identity, v1.0 scope, non-goals, UX & accessibility | [PRODUCT.md](PRODUCT.md) |
| Module boundaries, core kernel, IPC, multi-window & security model | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Design, Rust/TS implementation, testing, CI & review gates | [docs/ENGINEERING_RULES.md](docs/ENGINEERING_RULES.md) |
| Architectural decisions & rationale | [docs/adr/README.md](docs/adr/README.md) |
| Reference implementation for selective `monitor` porting | Sibling Pulse repo (`../hardware-monitoring`, read-only reference) |

## Ownership & Work Routing (Target Layout)

| Change Type | Primary Owner | Coupled Updates |
| :--- | :--- | :--- |
| Product scope or module addition | `PRODUCT.md` + `docs/adr/` | ADR before structural code; update `docs/ARCHITECTURE.md` |
| Shared kernel (`config`, `error`, `event_bus`, `module`, `audit`, `platform`) | `src-tauri/src/core/` | Unit + failure-mode tests; config migration fixture if schema changes |
| Feature domain logic (Rust) | `src-tauri/src/modules/<id>/` | Thin IPC command in `src-tauri/src/ipc/`; regenerate TS bindings; unit + failure-mode tests |
| Feature UI (React) | `src/modules/<id>/` | Component/hook tests; verify all 5 UI states (`loading`, `ready`, `empty`, `degraded`, `error`) |
| Shell, Command Palette, tray, windows | `src/app/` + `src-tauri/src/runtime/` | Verify `src-tauri/capabilities/` least-privilege permissions |
| Sidecar (`fps-sidecar`) or vendored assets | `src-tauri/sidecar/` + `scripts/` | .NET contract tests + `THIRD_PARTY_NOTICES.md` + safe-bundle check |

## Non-Negotiable Invariants

- **Module isolation:** Never import internals across sibling modules (`modules/a` <-> `modules/b`) in Rust or TypeScript. Coordinate only through `core/event_bus` or `core/` traits.
- **Zero-cost when disabled:** Every module must cleanly `start()`/`stop()` and hold zero threads, timers, or OS handles while disabled.
- **Zero kernel drivers & Standard User default:** Never bundle ring-0 drivers (e.g., `WinRing0`, `PawnIO`), never require default UAC elevation, and keep HWiNFO64/RTSS access strictly read-only.
- **Isolated `unsafe`:** All Win32 `unsafe` code belongs in `src-tauri/src/core/platform/` (or an explicit OS adapter) with a `// SAFETY:` comment.
- **Safe system mutations:** Every destructive/mutating action (process kill, cache cleanup, startup toggle, power change) must preview/confirm, validate canonical paths (Recycle Bin default via `trash`), and write an `AuditLog` entry.
- **Contract-first IPC:** Never hand-edit generated IPC bindings (`src/shared/ipc/bindings.ts`) and never call raw Tauri `invoke()` inside feature modules.
- **No silent bar-lowering:** Never add unjustified `#[allow(...)]`, `@ts-ignore`, `@ts-expect-error`, `eslint-disable`, or skip/weaken tests.
- **Never commit secrets or machine-local data:** User configs, audit logs, and runtime state belong under `%APPDATA%\Caliber\`.

## Validation

Run the narrowest relevant checks first after every edit (always using `pnpm`, never `npm`/`npx`):

- **Frontend (`src/`):**
  - `pnpm typecheck` (`tsc --noEmit`)
  - `pnpm lint` (`eslint . --max-warnings 0` — also enforces zero cross-module imports and forbids raw Tauri `invoke()`)
  - `pnpm test` (`vitest run`)
  - `pnpm build` (`tsc --noEmit && vite build`)
- **Rust backend (`src-tauri/`):**
  - `cargo fmt --manifest-path src-tauri/Cargo.toml --check`
  - `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
  - `cargo test --manifest-path src-tauri/Cargo.toml` *(includes `ts_bindings_are_up_to_date` IPC drift check)*
  - `cargo build --manifest-path src-tauri/Cargo.toml`
  - Regenerate IPC bindings when Rust command/event signatures change (PowerShell):
    `$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS`
- **Security & safe bundle:**
  - `pnpm verify:safe-bundle`
  - CI (`.github/workflows/ci.yml`) additionally enforces `cargo audit` and `cargo deny check --config src-tauri/deny.toml`.
- **Runtime smoke check:** `pnpm tauri dev` (verify single-instance focus, tray hide/restore, Mini Mode & Command Palette toggles, clean exit).
