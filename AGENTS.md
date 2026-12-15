# AGENTS.md

Execution contract and routing map for coding agents working in **Caliber**.

## Sources of Truth

Read the authoritative doc before proposing structural or UI changes:

| Concern | Canonical Source |
| :--- | :--- |
| Product scope, non-goals, UX & accessibility | [PRODUCT.md](PRODUCT.md) |
| Visual system, colors, typography & surfaces | [DESIGN.md](DESIGN.md) |
| Module boundaries, kernel, IPC, windows & security | [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) |
| Implementation, testing, review & release rules | [docs/ENGINEERING_RULES.md](docs/ENGINEERING_RULES.md) |
| Post-v1.0 roadmap, Standard-User scope & anti-features | [docs/ROADMAP.md](docs/ROADMAP.md) |
| Architectural decisions & rationale | [docs/adr/README.md](docs/adr/README.md) |

## Ownership & Change Coupling

| Change Type | Primary Owner | Coupled Updates |
| :--- | :--- | :--- |
| Product scope or new module | `PRODUCT.md` + `docs/adr/` | ADR before structural code; update `docs/ARCHITECTURE.md` |
| Shared kernel & Win32 adapters | `src-tauri/src/core/` | Unit + failure-mode tests; migration fixture if `config.rs` schema changes |
| Feature domain logic (Rust) | `src-tauri/src/modules/<id>/` | Thin IPC in `src-tauri/src/ipc/`; regenerate `bindings.ts`; re-export new types in `src/shared/ipc/index.ts`; unit + failure-mode tests |
| Feature UI (React) | `src/modules/<id>/` | Component/hook tests; verify all 5 UI states (`loading`, `ready`, `empty`, `degraded`, `error`) |
| Shell, Palette, tray, windows | `src/app/` + `src-tauri/src/runtime/` | Verify least-privilege permissions in `src-tauri/capabilities/` |
| Vendored assets & scripts | `src-tauri/vendor/presentmon/` + `scripts/` | FPS contract/property tests + `THIRD_PARTY_NOTICES.md` + safe-bundle check |

## Invariants & Gotchas

- **Rust module isolation:** Never import internals across sibling modules under `src-tauri/src/modules/` (TS boundaries are enforced by ESLint). Coordinate via `core/event_bus`, `core/` traits, or `src/shared/navigation.ts`.
- **Zero-cost when disabled:** Every module must cleanly `start()`/`stop()` and hold zero threads, timers, child processes, or OS handles while disabled.
- **Standard User & zero kernel drivers:** Never bundle ring-0 drivers, never require default UAC elevation (keep `asInvoker` in `src-tauri/build.rs`), and keep HWiNFO64/RTSS SHM access strictly read-only.
- **Isolated `unsafe`:** `#![allow(unsafe_code)]` is permitted **only** inside `src-tauri/src/core/platform/`.
- **Safe mutations & sandboxed tests:** Destructive/mutating actions must preview/confirm, validate canonical paths (Recycle Bin default via `trash`), and write an `AuditLog` entry. Runtime state lives under `%APPDATA%\Caliber\`; tests must use `tempfile::TempDir` and mocks, never real user directories or registry keys.
- **IPC (`tauri-specta`) gotchas:**
  - Never hand-edit `src/shared/ipc/bindings.ts`; regenerate it and re-export new types in `src/shared/ipc/index.ts`.
  - Never name a Rust IPC parameter `options` (collides with generated `options?: InvokeOptions`).
  - Keep IPC structs serde-symmetric (no `#[serde(default)]` or `skip_serializing_if` — `.disable_serde_phases()` is active).
  - Rust floats (`f64`/`f32`) export as `number | null` in TypeScript — format null-safely.
- **Check integrity:** Never skip or weaken tests, or bypass checks with unjustified suppressions.
- **Cohesion over length-driven splits:** Treat file length only as a review signal (inline Rust `#[cfg(test)]` inflates totals)—never split files or add abstractions without a concrete boundary, reuse, or testability benefit.
- **Living docs & Git naming:** Keep transient specs/plans outside the repo (use `docs/adr/`, `docs/ARCHITECTURE.md`, and PR descriptions). Name branches, commit subjects, PR titles, and code comments after technical scope/behavior — never `Wave`, `Phase`, `Milestone`, `Step`, or `Task` labels.

## Validation

Always use `pnpm` (never `npm`/`npx`). Run the narrowest relevant checks first, then broaden to match the change scope:

| Scope | Minimum Verification |
| :--- | :--- |
| **Focused iteration** | `pnpm exec vitest run <file>` or `cargo test --manifest-path src-tauri/Cargo.toml <filter>` |
| **Frontend (`src/`)** | `pnpm typecheck` → `pnpm lint` → `pnpm test` → `pnpm build` |
| **Rust (`src-tauri/`)** | `cargo fmt --manifest-path src-tauri/Cargo.toml --check` → `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` → `cargo test --manifest-path src-tauri/Cargo.toml` → `cargo build --manifest-path src-tauri/Cargo.toml` |
| **IPC signature change** | Regenerate bindings (PowerShell) → re-export in `src/shared/ipc/index.ts` → run Frontend + Rust checks |
| **Pre-PR / security parity** | Above + `pnpm verify:safe-bundle` + `cargo audit --file src-tauri/Cargo.lock` + `cargo deny --locked --manifest-path src-tauri/Cargo.toml --config src-tauri/deny.toml check` |

- **Clean checkout note:** If `dist/` does not exist yet, run `pnpm build` before Rust commands so `tauri::generate_context!()` resolves `frontendDist`.
- **Regenerate IPC bindings (PowerShell):**
  `$env:CALIBER_UPDATE_BINDINGS='1'; cargo test --manifest-path src-tauri/Cargo.toml ts_bindings_are_up_to_date; Remove-Item Env:CALIBER_UPDATE_BINDINGS`
- **Runtime smoke check (UI/window/lifecycle changes):** `pnpm tauri dev` (verify single-instance focus, tray hide/restore, Mini Mode & Command Palette toggles, clean exit).
