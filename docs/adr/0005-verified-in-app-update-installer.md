# ADR-0005: Verified Manual In-App Update Installer over Native WinHTTP and Minisign

## Status

Accepted

## Date

2026-12-20

## Context

Caliber `v1.1.0` introduced a strictly manual **Check for Updates** action in `Settings -> About & Updates` (`core/updates.rs` + `core/platform/updates.rs` via Windows WinHTTP) that queries GitHub Releases on explicit user click and opens the validated GitHub Releases page in the user's browser.

While this preserves Caliber's zero-background-network posture, requiring users to leave Caliber, download the NSIS `.exe` from GitHub, manually verify `SHA256SUMS.txt`, and click through the installer wizard creates avoidable friction on every release—even though Caliber already ships as a per-user NSIS installer (`installMode: "currentUser"`, no UAC elevation required).

At the same time, Caliber is Windows-only, keeps its Rust dependency tree minimal (`opt-level = "s"`, audited via `cargo-audit` and `cargo-deny`), and manages stateful local resources (`PresentMon-2.4.1-x64.exe` inside the installation directory, `Keep Awake`, `active-session.json`, tray icon, single-instance lock) that must be shut down cleanly before an installer replaces binaries on disk.

## Decision Drivers

- **Zero background traffic:** Update checks and downloads must remain 100% user-initiated.
- **Cryptographic authenticity (fail-closed):** An in-app downloader must never execute an installer without verifying an offline-generated Ed25519/Minisign signature and signed version binding (anti-downgrade and anti-substitution protection), even though Windows Authenticode signing is not yet purchased.
- **Minimal supply chain & native Windows networking:** Avoid pulling `reqwest`, `hyper`, `h2`, `rustls`, `zip`, and `tar` (~80+ transitive crates) solely to download a single Windows NSIS `.exe` when WinHTTP is already wired and honors Windows TLS and enterprise proxy settings.
- **Deterministic shutdown handoff:** Spawn the verified NSIS installer detached from the staging directory (so launch failures leave `AppRuntime` intact and recoverable), then immediately record an `AuditLog` entry, stop all modules (including the contained `PresentMon` child process) via `AppRuntime::shutdown()`, and exit cleanly.
- **Graceful fallback:** Releases without a matching `.exe.sig` asset (such as `v1.1.1` and earlier) must cleanly fall back to opening the validated GitHub Releases page.

## Considered Options

### Option 1: Adopt `tauri-plugin-updater`

- **Pros:** Standard Tauri v2 plugin with built-in Minisign verification, `latest.json` manifest support, and cross-platform installer handoff.
- **Cons:** Adds `reqwest`, `hyper`, `rustls`, `zip`, `tar`, and dozens of transitive crates to a Windows-only, NSIS-only binary; increases binary footprint and CI `cargo-audit` churn; requires maintaining a separate `latest.json` release manifest alongside GitHub Releases; still requires explicit custom pre-exit shutdown logic to stop `PresentMon`.

### Option 2: Extend Native WinHTTP Updater with `minisign-verify` and Tauri CLI Signing

- **Pros:** Adds only a single zero-dependency pure-Rust MIT crate (`minisign-verify`); reuses Caliber's existing WinHTTP transport, SemVer parser, and strict URL allowlist; uses `@tauri-apps/cli`'s built-in `tauri signer sign --app-version` in `release.yml` (100% format-compatible with Tauri's Minisign keypair if we ever migrate later); gives full control over streaming progress, cancellation, redirect validation, `AuditLog` recording, and `AppRuntime::shutdown()` prior to NSIS passive handoff (`/P /UPDATE /R`).
- **Cons:** Requires maintaining ~300 lines of isolated WinHTTP streaming download, signature verification, and NSIS handoff code with unit and failure-mode tests.

## Decision

Adopt **Option 2**: extend `src-tauri/src/core/updates.rs` and `src-tauri/src/core/platform/updates.rs` with streaming WinHTTP download, `minisign-verify` Ed25519 verification against an embedded Minisign public key, signed `version:` / `file:` trusted-comment validation, clean `AppRuntime` shutdown, and passive NSIS update handoff (`/P /UPDATE /R`). Sign `Caliber_<version>_x64-setup.exe` in `.github/workflows/release.yml` using `pnpm exec tauri signer sign --app-version <version>` and publish the companion `.exe.sig` asset alongside `SHA256SUMS.txt`.

## Rationale

Caliber targets a single OS and installer format (Windows x64 per-user NSIS). Extending the existing WinHTTP adapter with `minisign-verify` delivers the exact same 1-click verified update UX as `tauri-plugin-updater` while keeping the dependency graph razor-thin, leveraging native Windows TLS/proxy resolution, enforcing strict pre-install shutdown of `PresentMon`, and staying 100% key-format compatible with Tauri's signer CLI.

## Consequences

### Positive

- One-click **Download & Install** in `Settings -> About & Updates` with live progress, cancellation, cryptographic verification, passive NSIS install, and automatic relaunch.
- Zero new HTTP/TLS/archive crates; only `minisign-verify` (MIT, zero transitive dependencies) is added.
- Strong rollback/substitution defense: signatures bind both the exact installer bytes and `file:` + `version:` in Minisign's authenticated `trusted_comment`, and installation is refused unless `signed_version == announced_version > current_version`.
- `AuditLog` records every verified update handoff (`shell` / `update.install`).

### Negative

- Maintainers must safeguard the Minisign private key and password (`TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` in GitHub Secrets). Losing the private key would require users on older builds to perform one manual browser upgrade to receive a new embedded public key.
- In-app installation applies starting with upgrades *from* the first release that ships this updater (`v1.1.1` -> next release remains a one-time browser upgrade).

### Risks & Mitigations

- **Risk:** Compromised CDN redirect or oversized payload during asset download.
  - **Mitigation:** WinHTTP enforces HTTPS-only redirects (max 5 hops, disallowing HTTPS->HTTP downgrade, loopback/private-IP host literals, and responses exceeding 150 MiB). Downloads stream to `%TEMP%\Caliber\updates\*.part` (rejecting reparse points), and no file is renamed or executed until Ed25519 verification passes.
- **Risk:** `PresentMon-2.4.1-x64.exe` or host handles remain open when NSIS overwrites the install directory, or a blocked installer launch leaves Caliber torn down.
  - **Mitigation:** After verification passes, Caliber spawns the verified NSIS installer with `/P /UPDATE /R` and `.current_dir` set to `%TEMP%\Caliber\updates\` (never holding a handle on the install directory). If `CreateProcessW` fails (for example under Smart App Control), Caliber deletes the staged `.exe`, records `AuditOutcome::Failed`, and leaves `AppRuntime` intact. Only after spawn succeeds does Caliber record `AuditOutcome::Success`, immediately execute `AppRuntime::shutdown()` (stopping all modules and closing the `PresentMon` Job Object before the command returns), and exit cleanly via `app_handle.exit(0)`.
- **Risk:** Unsigned Windows Authenticode builds may still be scanned or blocked by Windows Defender / Smart App Control in strict environments.
  - **Mitigation:** Retain the validated **Open Release Page** button as a visible fallback alongside **Download & Install**, and continue publishing `SHA256SUMS.txt` on every GitHub Release.
- **Risk:** Stale temporary installers accumulate in `%TEMP%\Caliber\updates\`.
  - **Mitigation:** Best-effort startup cleanup removes leftover `.exe` and `.part` files in `%TEMP%\Caliber\updates\` older than the current process launch (never touching directories outside the scoped update cache).

## Security, Privilege & Reversibility

- **Privilege impact:** Standard User (`asInvoker` + NSIS `installMode: "currentUser"`, zero UAC prompts, zero kernel drivers).
- **Data/system mutation impact:** Downloads strictly into `%TEMP%\Caliber\updates\`, verifies cryptographic signature before executing, writes an `AuditLog` entry before handoff, and preserves user data (`%APPDATA%\Caliber\`) and autostart registration via NSIS `/UPDATE`.
- **Reversibility:** Fully reversible; the release workflow continues publishing standalone installers and `SHA256SUMS.txt`, and the key format matches `tauri-plugin-updater` if a future migration is ever desired.

## Implementation Notes

- Embed the production Minisign public key in `src-tauri/src/core/updates.rs`; unit tests must inject ephemeral test keypairs and mock download transports.
- Keep `check_for_updates`, `download_and_install_update`, and `cancel_update_download` strictly user-triggered with single-flight gating (`update_check_gate` / active download cancellation token).
- Ensure `.github/workflows/release.yml` passes signing secrets exclusively through step-scoped `env:` variables without printing or interpolating them in scripts, and fails the release build if signing secrets are missing when publishing a stable release (or skips gracefully only if explicitly documented—fail-closed on tag builds is preferred).

## Related Decisions

- [ADR-0001](0001-modular-workbench-architecture.md)
- [ADR-0003](0003-native-rust-monitor-and-fps-containment.md)
- [ADR-0004](0004-post-v1-causal-workbench-and-zero-write-flight-recorder.md)
