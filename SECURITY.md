# Security Policy

StreamVault handles sensitive user data including Telegram MTProto sessions, optional AES-256-GCM end-to-end encrypted backups, local filesystem browsing, and an embedded loopback HTTP API. Security reports are taken seriously.

## Supported Versions

| Version | Supported |
| --- | --- |
| `v1.0.6` (latest) | Yes |
| `v0.2.x` and earlier | Upgrade to `v1.0.6` |

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities.

Instead, report suspected vulnerabilities privately via **GitHub Security Advisories** ("Security" → "Report a vulnerability") on [`Roswin216/StreamVault`](https://github.com/Roswin216/StreamVault/security/advisories).

Include:
1. Affected version, OS build, and component (`core-archive`, `core-telegram`, `apps/server`, `apps/desktop`, `apps/cli`, or `apps/web`).
2. Steps to reproduce or a minimal proof of concept.
3. Expected vs. actual impact.

Please allow up to 7 days for an initial response.

## Security Model & Hardening Summary

- **Telegram session at rest (`crates/core-telegram/src/session.rs`)**: On Windows, `telegram_session.json` is wrapped with **Windows DPAPI** (`CryptProtectData` / `CryptUnprotectData`, bound to the current Windows user account) under the `SVDPAPI1:` envelope. Legacy plaintext JSON sessions are transparently migrated on first open.
- **App PIN Lock (`apps/server/src/settings.rs`)**: Uses **PBKDF2-HMAC-SHA256** (`600,000` iterations, random 16-byte per-PIN salt, constant-time compare) with exponential brute-force lockout after 5 consecutive failed attempts (`30s` up to `300s`). Legacy v0.2.x SHA-256 PIN hashes are auto-upgraded on successful unlock.
- **Local Axum HTTP/SSE API (`apps/server`)**: Binds `127.0.0.1` on an ephemeral port in desktop mode, enforces loopback `Host` and `Origin` / `Sec-Fetch-Site` checks (mitigating DNS rebinding and cross-site requests), and requires a cryptographically random per-launch session token (`HttpOnly; SameSite=Strict` cookie bootstrapped via `?sv_token=`, stripped immediately from the URL bar).
- **Backup & Direct File E2EE (`crates/core-archive/src/crypto.rs`)**:
  - Segmented ZIP64: PBKDF2-HMAC-SHA256 (`600,000` iterations; legacy `100,000`-iteration manifests remain decryptable) + per-segment AES-256-GCM with `segment_index` AAD and volatile key zeroization on `Drop`.
  - Direct Uncompressed E2EE (`SVEF01`): 4 MiB AES-256-GCM chunks with anti-truncation `is_final` AAD and blinded `sv_*.bin` Telegram filenames.
- **Archive Extraction (`crates/core-archive/src/zip64.rs`, `extract.rs`)**: Rejects `..` path traversal (ZIP Slip), NUL bytes, drive letters / NTFS Alternate Data Streams (`:`), UNC prefixes (`\\` / `//`), Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1–9`, `LPT1–9`, including with extensions or trailing dots/spaces), and refuses to traverse or overwrite symlinks / NTFS reparse points.
- **Release Integrity**: Windows builds are compiled in GitHub Actions without EV code signing, so Windows SmartScreen may display an unrecognized-app prompt. Always verify downloads against the published `SHA256SUMS.txt`.
