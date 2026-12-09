## Summary

<!-- Explain the *why* behind this change in 1–3 bullets. Reference related issues with `Closes #123`. -->

## Scope & Impact

- **Modules touched:** <!-- e.g. `core`, `monitor`, `power`, `processes`, `hygiene`, `shell`, `docs` -->
- **IPC / Config schema changed:** <!-- Yes (regenerated `src/shared/ipc/bindings.ts` / migration fixture) or No -->
- **User-facing impact:** <!-- Added / Changed / Fixed / Security — mirror in `CHANGELOG.md` when applicable -->

## 6-Point Review Checklist

- [ ] **Architecture & boundaries:** No cross-module imports (`modules/a` <-> `modules/b`); thin IPC handlers; no hand-edited `bindings.ts` or raw `invoke()`.
- [ ] **Safety & privilege:** Zero ring-0 drivers; any Win32 `unsafe` isolated in `core/platform/` with `// SAFETY:`; destructive actions previewed, path-validated, and Recycle-Bin-first.
- [ ] **Lifecycle & performance:** Disabled modules hold zero threads, timers, or OS handles; locks are never held across IO or sleeps.
- [ ] **Degraded & error paths:** Handles Access Denied, missing hardware, locked files, and offline providers cleanly across all 5 UI states (`loading`, `ready`, `empty`, `degraded`, `error`).
- [ ] **Auditability & reversibility:** Mutating actions write an `AuditLog` entry and preserve undo/restore context where applicable.
- [ ] **Verification:** All relevant frontend (`typecheck`, `lint`, `test`, `build`, `verify:safe-bundle`) and Rust (`fmt`, `clippy`, `test`, `build`) gates passed locally after the final edit.
