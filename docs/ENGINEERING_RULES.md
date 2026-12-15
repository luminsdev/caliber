# Engineering Rules — Caliber

These rules govern design, implementation, testing, code review, and release engineering for Caliber. They apply equally to human contributors and AI coding agents.

## 1. Design & Architecture Rules

1. **ADR Before Irreversible Structure:** Any new module, persistence engine, IPC transport, privilege boundary, or third-party binary requires an ADR in `docs/adr/` before implementation begins.
2. **Strict Vertical Isolation:** Modules in `src-tauri/src/modules/` and `src/modules/` must never import internals from sibling modules. Cross-module coordination flows only through `core/event_bus` or `core/` traits.
3. **Zero-Cost Disabled Guarantee:** Every module must implement `start()` and `stop()` cleanly. When disabled in `AppConfig`, it must consume zero background threads, timers, or OS handles.
4. **Safe-by-Default System Mutations:** Every mutating Windows operation must follow:
   `Inspect / Dry-Run -> Explicit User Confirmation -> Safe Execution -> AuditLog Entry`.
   - File deletion defaults to Recycle Bin (`trash`), never irreversible `remove_dir_all` without explicit opt-in.
   - Canonicalize paths and verify allowlist containment before deleting anything (guard against junctions/symlinks).
5. **Performance Budget:**
   - Idle CPU (Shell in tray, default modules): **≤ 1%**.
   - Rust backend working set (excluding WebView2 shared browser runtime): **≤ 50 MB**.
   - Cold start to tray/usable main window: **≤ 1.5s** on SSD.
   - Any change introducing background polling must justify its interval and show self-diagnostics impact.
6. **Cohesion Over Length-Driven Splits:** Treat file length as a review signal, never as a standalone reason to refactor (many Rust files include large inline `#[cfg(test)]` modules). Avoid premature abstraction and file fragmentation; split only when it establishes a concrete responsibility boundary, ownership split, reuse seam, or testability gain.

## 2. Implementation Rules

### Rust Backend
- **No Panics in Production Paths:** Enable workspace/crate lints denying `clippy::unwrap_used`, `clippy::expect_used`, and `clippy::panic` outside `#[cfg(test)]`.
- **Isolated `unsafe`:** Every `unsafe` block must reside in `core/platform/` (or an explicit OS adapter module) and include a `// SAFETY:` comment explaining the exact Win32/memory invariants upheld.
- **Minimal Lock Scopes:** Never hold `Mutex`, `RwLock`, or `RefCell` across file IO, network IO, process spawning, `thread::sleep`, or Tauri event emission. Clone small snapshots or use lock-free/watch channels.
- **No Blocking the UI Thread:** All Win32 enumeration (processes, TCP/UDP tables, disk scans, registry reads) and external-tool IO (`PresentMon` stdout streaming) run on background worker threads or async blocking pools (`spawn_blocking`).
- **Typed Errors Only:** Return `Result<T, AppError>` across internal services and IPC commands. Never return raw ad-hoc `String` errors in new code.
- **Structured Tracing:** Use `tracing::{info, warn, error, debug}` with structured fields. Never commit `println!`, `eprintln!`, or `dbg!`. Never log secrets or unnecessary PII.
- **Atomic Persistence:** Never write directly over `config.json`. Always write temp → flush → rename.

### TypeScript & React Frontend
- **Strict Type Safety:** Enable `strict: true`, `noUncheckedIndexedAccess: true`, `exactOptionalPropertyTypes: true` (where library types permit), and forbid `any`.
- **No Silent Bar-Lowering:** Never add `@ts-ignore`, `@ts-expect-error`, `eslint-disable`, or `#[allow(...)]` to paper over a broken check. Fix the root cause or document an explicit justified exception.
- **Generated IPC Only:** Never call raw `@tauri-apps/api/core` `invoke` inside feature modules; use generated wrappers in `src/shared/ipc/`.
- **Complete UI State Matrix:** Every module view must explicitly render all five states:
  1. `loading` (skeleton/progress, no layout jump)
  2. `ready` (live or loaded data)
  3. `empty` (clear explanation when nothing matches or no items exist)
  4. `degraded` (missing GPU, HWiNFO not running, partial access — never pretend data is zero)
  5. `error` (structured error code + actionable recovery step)
- **No Speculative Memoization:** Avoid adding `useMemo`/`useCallback` by default; add them only for referential stability required by an effect/subscription or a measured render hotspot.
- **UI Restraint:** Follow `PRODUCT.md` design tokens and `tabular-nums` for changing numeric telemetry.

## 3. Testing Rules

Caliber uses a pragmatic four-layer test pyramid:

| Layer | What Must Be Tested | Required Tools |
| :--- | :--- | :--- |
| **1. Pure Unit Tests** | Parsers (HWiNFO, RTSS, PresentMon CSV, Prometheus HTTP/text, `netstat`/IP tables), cleanup path allowlist & symlink guards, config migration, hysteresis/idle state machines, UI formatting & hooks | `cargo test`, `vitest` |
| **2. Contract & Property Tests** | Rust ↔ TypeScript binding parity (`ts_bindings_are_up_to_date`), native Rust FPS engine contracts & property tests (RTSS SHM layout, PresentMon CSV parsing, FPS/1% low window invariants), `AppConfig` backward-compatibility fixtures | `cargo test` (`proptest`), `vitest` (`fast-check`) |
| **3. Failure-Mode Tests** | Access Denied / UAC-protected PIDs, locked files during cleanup, corrupt `config.json` recovery, missing GPU/NVML, HWiNFO stopped mid-session, PID exiting before kill, malformed PresentMon CSV or stale RTSS SHM | `cargo test` (mocked platform traits), `vitest` |
| **4. Smoke & Manual Runtime Verification** | Single-instance focus, tray hide/restore, Mini Mode transparency & click-through/drag, Command Palette hotkey, clean shutdown leaving zero orphaned `PresentMon` processes | `pnpm tauri dev` / packaged build |

### Mandatory Testing Invariants
- Never weaken assertions, skip failing tests, or delete tests to make a build green.
- Every bug fix must include a regression test reproducing the bug before the fix is considered complete.
- Cleanup and Startup modules must **never** run destructive tests against real user directories (`%TEMP%`, `HKCU\...\Run`); always inject temporary sandboxes (`tempfile::TempDir`) and mock adapters.

## 4. Automated Quality Gates (CI & Local)

Once Milestone 0 scaffolding lands, every PR and release branch must pass all gates without warnings:

- **Rust (including native FPS contract & property tests):** `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test` *(includes `ts_bindings_are_up_to_date` IPC drift check)*, `cargo build`
- **Security & Licenses (Rust):** `cargo audit`, `cargo deny check`
- **Frontend:** `pnpm typecheck`, `pnpm lint`, `pnpm test`, `pnpm build`
- **Safe Bundle Check:** `pnpm verify:safe-bundle` — verifies zero forbidden kernel drivers (e.g., `WinRing0*.sys`, `PawnIO*`) exist in `src-tauri/vendor`, `src-tauri/binaries`, or bundled outputs.
- **Vendored Provenance:** Keep vendored MIT Intel `PresentMon-2.4.1-x64.exe` checksum, upstream URL, and license text synchronized in `THIRD_PARTY_NOTICES.md` and `src-tauri/vendor/presentmon/LICENSE-PresentMon.txt`.

## 5. Code Review Checklist (6-Point Gate)

Before merging any feature branch or accepting an AI-generated change, verify all six axes:

1. **Architecture & Boundaries:** Does the change stay within its vertical module? Is IPC thin? Are cross-module imports absent?
2. **Safety & Privilege:** Is every `unsafe` block isolated and justified? Are destructive actions previewed, path-validated, Recycle-Bin-first, and refusing protected Windows processes?
3. **Lifecycle & Performance:** When the module stops or a window hides, are all threads, timers, Win32 handles, and frontend event listeners cleaned up? Are locks held strictly outside IO/sleeps?
4. **Degraded & Error Paths:** Does the feature degrade gracefully on Access Denied, missing hardware, locked files, or missing external providers without panicking?
5. **Auditability & Reversibility:** Does every mutating action write an `AuditLog` entry and preserve undo/restore information where applicable?
6. **Fresh Verification Evidence:** Were the narrowest relevant automated checks run *after* the final edit and confirmed green?

## 6. Git, Versioning & Open-Source Release Rules

- **Branches, Commits & PR Titles:** Use short-lived descriptive branches (e.g., `feat/process-taming-lock-inspector`, `fix/deep-link-replay`, `docs/repo-hygiene-rules`) and atomic Conventional Commits (`feat(power): ...`, `fix(processes): ...`, `docs(adr): ...`, `refactor(core): ...`, `test(hygiene): ...`). Describe technical scope and user/system behavior—never include roadmap or execution sequence labels (`Wave`, `Phase`, `Milestone`, `Step`, `Task`) in branch names, commit subjects, PR titles, or code comments. Mention `docs/ROADMAP.md` briefly in the PR body only when traceability helps reviewers.
- **Living Documentation vs. Working Artifacts:** Commit durable project documentation (`PRODUCT.md`, `docs/ARCHITECTURE.md`, `docs/ENGINEERING_RULES.md`, `docs/ROADMAP.md`, and `docs/adr/`) into the repository. Do **not** commit transient design specs, step-by-step implementation plans, dated task checklists, or scratch notes into `main`—keep them outside the repository during active work and summarize design trade-offs and verification evidence in the PR description.
- **Versioning:** Follow Semantic Versioning (`0.x.y` during personal dogfooding; `1.0.0` only after daily-driver stability across all four v1.0 modules).
- **Clean Repository:** Never commit machine-local paths, secrets, `.env` credentials, user configs, or runtime artifacts.
- **Reproducible Open-Source Releases:**
  - Build installers via GitHub Actions, publish `SHA256SUMS.txt`, and maintain third-party license notices (e.g., PresentMon) in `THIRD_PARTY_NOTICES.md`.
  - Document unsigned SmartScreen expectations transparently during early releases; pursue open-source code signing (e.g., SignPath Foundation or Azure Trusted Signing) prior to broad public launch.
