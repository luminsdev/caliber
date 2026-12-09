# Security Policy

## Security Model

Caliber is designed as a local-first Windows workbench with minimal privilege:

- **Zero kernel drivers:** Caliber never bundles ring-0 drivers (such as `WinRing0` or `PawnIO`). CI enforces this via `pnpm verify:safe-bundle`.
- **Standard User default:** No default UAC elevation. External HWiNFO64 and RTSS integrations are strictly read-only.
- **Contained subprocesses:** Bundled MIT Intel `PresentMon-2.4.1-x64.exe` (SHA-256 verified in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)) runs inside a Win32 Job Object so it terminates cleanly with Caliber.
- **Safe system mutations:** Disk cleanup validates canonical paths against junctions/symlinks and routes deletions through the Windows Recycle Bin by default. Every mutating action writes to the local Audit Log under `%APPDATA%\Caliber\`.
- **Loopback-only networking:** The optional Prometheus exporter binds strictly to `127.0.0.1`. Caliber makes zero outbound telemetry or cloud calls.

## Reporting a Vulnerability

Please **do not** open a public issue for security vulnerabilities.

Instead, report vulnerabilities privately through [GitHub Security Advisories](https://github.com/luminsdev/caliber/security/advisories/new). Include:

- A clear description of the issue and affected module or IPC boundary
- Minimal reproduction steps (Windows version, privilege level, and Caliber commit/version)
- Any proof-of-concept details or suggested mitigations

You can expect an acknowledgment within 72 hours and coordinated disclosure once a fix is verified.
