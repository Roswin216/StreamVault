# Changelog

🌐 **Language:** **English** · [Tiếng Việt](./CHANGELOG.vi.md)

All notable milestones in **StreamVault** are documented chronologically here so users and contributors can follow the full evolution of the project.

---

## [v1.1.0] - 2026-12-29 — Linux x64 Support, Orphan Segment Cleaner, Refined Mica, Smoothness & Security Hardening

> **Note:** Consolidates `v1.0.6` and `v1.0.7` (which have been replaced by `v1.1.0`) and introduces native **Linux x64** desktop + CLI support and release builds.

### Added
- **Native Linux x64 support & release packaging (`apps/desktop`, `crates/core-archive`, `crates/core-telegram`, `apps/server`, `packaging/linux/`, `.github/workflows/`)**:
  - Builds and ships portable `StreamVault-v1.1.0-linux-x64.tar.gz` (GTK 3 + WebKit2GTK 4.1 GUI, `streamvault-cli`, `streamvault.desktop`, `streamvault.svg`, and `install.sh`) alongside Windows x64 in GitHub Actions (`ubuntu-22.04`, glibc 2.35+).
  - Uses native window decorations on Linux/macOS (`__STREAMVAULT_CUSTOM_TITLEBAR__ = false`, opaque WebKitGTK surface) and hides/disables Windows-only Mica controls cleanly.
  - Restores both Unix permissions (`unix_mode`, stripping setuid/setgid `0o6000` bits and skipping corrupt `0000` modes) and modification timestamps (`mtime`) on extraction (`core-archive/src/ntfs.rs`).
  - Lists real mounted partitions, free space, and `Home` on Linux via `df -B1 -P` (`apps/server/src/fs_browse.rs`), with clear `PermissionDenied` hints for unmounted/protected drives.
  - Pre-validates source readability and restore destination writability before starting jobs (avoiding empty 0-file archives or silent `EACCES` failures) and reports skipped unreadable subdirectories during pre-scan.
  - Enforces owner-only `0o600` permissions + parent-directory `fsync` on Unix for `telegram_session.json`, `telegram_config.json`, `catalog.json`, `checkpoints.json`, `entries/*.json.gz`, and `settings.json` for crash safety on ext4/btrfs/XFS.
  - Normalizes trailing slashes in checkpoint `job_key` paths, skips special files/symlinks cleanly during direct uploads, defaults `WEBKIT_DISABLE_DMABUF_RENDERER=1` on Wayland/NVIDIA (when unset) to avoid blank WebKitGTK windows, and falls back to `gio open` if `xdg-open` is unavailable.
- **Telegram Orphan Segment Scanner & Cleaner (`core-telegram`, `apps/server/src/routes.rs`, `StorageOverviewView.tsx`)**: Added `POST /api/vaults/{vault_id}/orphans/scan` and `POST /api/vaults/{vault_id}/orphans/delete` to find and remove leftover internal StreamVault segment/manifest messages (`[StreamVault]`, `[StreamVault Manifest]`, `[SV-E2EE-V1] seg:`, `[SV-E2EE-V1] file`) from failed/retried uploads. Regular media, `td1:` (TeleDrive) captions, Senapati indexes, and catalog snapshots are never touched.
- **2-layer safety guard & active-job lock for orphan cleanup**: Messages referenced by any Drive node (active or trashed), `pinned_catalog_msg_id`, or saved local checkpoint are disabled in the UI and filtered out server-side. Deleting orphans is also blocked with `409 Conflict` while the target vault has a running upload/backup job.
- **Delete checkpoint with optional Telegram cleanup (`App.tsx`, `routes.rs`)**: Deleting a paused checkpoint now offers **Local only** or **Delete + N TG segs** (`DELETE /api/checkpoints/{job_key}?delete_remote=true`) with the same server-side protection against deleting referenced catalog messages.
- **Seamless borderless Windows titlebar (`apps/desktop` + `WindowTitlebar.tsx`)**: Replaces Windows 10's opaque black caption bar and protruding side frame with a unified `30px` Acrylic/Mica titlebar while keeping native Aero Snap, drop shadow, maximize work-area sizing, double-click maximize/restore, right-click system menu, and 8-direction resize handles.
- **Independent Windows Mica / Acrylic toggle**: Uses native `DWMWA_SYSTEMBACKDROP_TYPE` on Windows 11 and falls back to `SetWindowCompositionAttribute` (`ACCENT_ENABLE_ACRYLICBLURBEHIND`) on Windows 10.
- **Native window & taskbar icon sync**: Changing the app icon in Appearance updates both the window icon and Windows taskbar icon via IPC.
- **In-app update checker**: Automatically checks GitHub Releases on launch (silently ignoring offline/rate-limit errors) and supports manual checks with a release-notes dialog.
- **Community & security docs**: Added `SECURITY.md` and `CONTRIBUTING.md`, updated README wording (`Pure-Rust Core + React 19 / TypeScript UI`), `api_id`/`api_hash` CLI guide, SHA-256 verification steps, interop baseline notes, and `FLOOD_WAIT` guidance.

### Improved
- **Refined layered Mica surface (`apps/web/src/index.css`, `App.tsx`)**: Keeps the outer frame (titlebar, header, left sidebar) uniform and translucent over the native Windows Acrylic/Mica backdrop while raising the main workspace sheet with a darker frosted tint and subtle hairline border for clear visual separation.
- **Tighter native desktop corner scale**: Reduced oversized corner radii (`3xl/2xl/xl/lg/md` to `12/10/8/6/4px`) on cards, panels, sidebar items, and action buttons while keeping the classic pill search bar and `16px` `+ New` button.
- **UI & desktop smoothness**: Removed redundant double `backdrop-filter: blur()` on `.mica .sv-glass-bar`, stopped calling `SetWindowCompositionAttribute` and `evaluate_script` on every drag-resize pixel tick, cached Mica/icon IPC updates in `themeEngine.ts`, stopped SSE progress ticks from reopening a dismissed floating drawer, switched search-hit lookup to a memoized `Map`, and narrowed heavy `transition-all` rules to targeted `transition-[width]` / `transition-colors`.

### Security
- **App PIN Lock (`apps/server/src/settings.rs`)**: Upgraded from static-salt SHA-256 to **PBKDF2-HMAC-SHA256** (`600,000` iterations, random 16-byte per-PIN salt, constant-time verify) with automatic migration from legacy hashes and exponential brute-force lockout after 5 consecutive failed attempts.
- **Windows DPAPI session protection (`crates/core-telegram/src/session.rs`)**: Wraps `telegram_session.json` with Windows `CryptProtectData` / `CryptUnprotectData` (`SVDPAPI1:` envelope) and transparently migrates legacy plaintext JSON sessions. On Unix/Linux, enforces owner-only `0o600` file permissions.
- **Local Axum HTTP/SSE protection (`apps/server`)**: Enforces loopback `Host` and `Origin` / `Sec-Fetch-Site` validation plus a cryptographically random per-launch session token (`HttpOnly; SameSite=Strict` cookie bootstrapped via `?sv_token=`, immediately stripped from the URL bar).
- **Archive extraction hardening (`crates/core-archive`)**: Blocks ZIP Slip (`..`), NUL bytes, drive letters and NTFS Alternate Data Streams (`:`), UNC prefixes, Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1–9`, `LPT1–9`), and symlinks / NTFS reparse points, with unit tests.

### Fixed
- **Checkpoint double-counting on resume (`apps/server/src/jobs.rs`, `core-catalog`, `core-telegram`)**: Tracked uploaded progress per segment index (`BTreeMap<u32, u64>`) and invalidated stale checkpoint segments from the divergence index onward on SHA-256 mismatch — fixing inflated displays like `65.8 GiB / 39.5 GiB · Seg 65/40` and sidebar `In-progress` totals.
- **Pause mistakenly shown as `failed` (`core-archive/src/pingpong.rs`, `lib.rs`, `jobs.rs`)**: Preserved `ArchiveError::Cancelled` across the Ping-Pong consumer/producer channel boundary instead of wrapping it into `"I/O error: operation cancelled by user"`.
- **Automatic `FILE_PART_MISSING` repair (`crates/core-telegram/src/transfer.rs`)**: Detects `FILE_PART_MISSING (value: N)` on `messages.sendMedia`, re-uploads missing 512 KiB part(s) from the in-memory segment buffer, and falls back to one fresh full segment upload if Telegram expired the upload session.
- **Surfaced Telegram `FLOOD_WAIT`** in direct-upload progress and cleared stale transfer speed while Telegram waits.
- **Windows 10 Acrylic blur & white rectangle**: Fixed the stale pre-maximize white rectangle using `with_no_redirection_bitmap(true)` and restored frosted dark Acrylic blur (`0x78000000`) instead of `0x00000000`.
- **Liquid Glass toggle**: Temporarily locked `disabled` (`false`) with accurate UI copy and disabled cursor while Mica styling is refined.
- **Backward compatibility verified**: Added regression tests confirming legacy `v0.1.0–v0.2.5` manifests (`100,000`-iteration PBKDF2) and `CatalogSnapshot` JSON (without `purged_*` tombstones and integer `access_hash`) still load, decrypt, and extract cleanly.
- **Build reliability (`build.ps1`)**: Always rebuilds the React frontend before packaging and uses `--locked` Cargo builds.

---

## [v0.2.5] - 2026-12-19 — Native Multi-Folder Drag-and-Drop, Zero-Knowledge E2EE (`SVEF01`), Tombstone Purge & Network/Speed Overhaul

### Added
- **Native Windows Explorer Multi-Folder Drag-and-Drop & Pointer Drag (`apps/desktop`, `core-archive`, `apps/server/src/jobs.rs`, `DropUploadModal.tsx`, `App.tsx`):**
  - Integrated `wry`'s native Win32 `with_drag_drop_handler` (`CF_HDROP` + `IShellItemArray` long-path fallback) inside `StreamVault.exe` to receive real filesystem paths for dropped folders and files (fixing `Failed to read the file` when dropping directories from Explorer).
  - Added **`DropUploadModal`**: choose **Zero-Disk ZIP64 Backup** (either separate queued ZIP64 archives per folder or combined into a single multi-source archive via `pack_sources_to_sink`) or **Direct Uncompressed Upload**, with target vault, RAM buffer presets, Smart Codec, and optional E2EE.
  - Serializes concurrent ZIP64 backups with a semaphore (`queued` stage) so dropping multiple large folders at once never multiplies Ping-Pong RAM consumption.
  - Replaced HTML5 `draggable` (disabled by WebView2 when `IDropTarget` is overridden on Windows) with pointer-based drag-and-drop (`data-sv-drop-target`) for reorganizing files/folders onto folders, breadcrumbs, and sidebar nav items.
  - Added graceful browser-mode folder-drop detection (`webkitGetAsEntry().isDirectory`).
- **Zero-Knowledge E2EE Hardening (`core-archive/src/crypto.rs`, `core-telegram/src/transfer.rs`, `interop.rs`):**
  - Upgraded PBKDF2-HMAC-SHA256 to `600,000` iterations (backward-compatible with legacy `100,000` manifests) and added volatile key zeroization on `Drop`.
  - Added streaming authenticated **`SVEF01`** encryption (4 MiB AES-256-GCM chunks with anti-truncation `is_final` AAD) for direct uploads, blinded `sv_*.bin` filenames, omitted plaintext captions, and excluded encrypted/trashed nodes from `teledrive_index gz:`.
  - Added passphrase confirmation + strong key generator in backup/upload modals, locked preview modal, and download passphrase prompt.
- **SOCKS5 Proxy / DNS / VPN & Live Connectivity Test (`apps/server/src/routes.rs`, `SettingsView.tsx`):**
  - Enabled `grammers-mtsender` `proxy` feature (plus `critical-section/std` for Windows GNU linking), wired real MTProto `proxy_url`, DNS mode (`System / Cloudflare / Google / Quad9 / Custom`), VPN/Tunnel config, and `POST /api/network/test`.
- **Configurable RAM Buffer & Throughput Optimizations (`core-archive`, `core-telegram/src/transfer.rs`, `settings.rs`):**
  - Added RAM buffer presets (`16M–1024M` + custom `8–1900 MiB`), default Deflate level `3`, `512 KiB` I/O buffers, single-pass disk streaming upload, concurrent `SaveFilePart` (`<= 10 MiB`), concurrent MTProto download workers, and `1–16` parallel upload/download worker sliders (default `6`).

### Fixed
- **Permanent Delete Resurrection on Channel Sync (`core-catalog`, `core-telegram`, `routes.rs`):**
  - Added persisted `purged_node_ids` and `purged_msg_ids` tombstones across `catalog.json` and `CatalogSnapshot`, filtered purged entries during `scan_channel_interop` / `merge_snapshot_json`, and refreshed/deleted old pinned snapshots on Telegram after permanent delete or empty trash.

---

## [v0.2.1] - 2026-12-14 — Accurate 2-Stage Progress + ETA, Deterministic E2EE Pause/Resume & Storage Overview

### Added
- **Accurate 2-Stage Progress Telemetry & Live ETA (`apps/server/src/jobs.rs`, `InspectorAndPreview.tsx`, `App.tsx`):**
  - Performs a fast, cancellable pre-scan of the source folder (`scanning` stage) before packing to display accurate `0.0% – 100.0%` progress, `Uploaded / Total GiB`, segment counts (`X / ~Y`), real network upload throughput, and **ETA (estimated time remaining)**.
  - Separates RAM packing telemetry (producer) from Telegram upload telemetry (consumer) so active segment uploads are never overwritten or stuck at `15%`. Renders a dedicated sub-progress bar for the active segment (e.g. `Uploading Segment #13: 842 MiB / 1.86 GiB · 44%`) alongside live RAM packing counters (`files_processed / files_total · current_entry`).
  - Guards against accidentally launching duplicate concurrent backups for the same source & configuration (preventing double Ping-Pong RAM allocation).
- **Pause & Resume Anytime — Including AES-256-GCM E2EE Backups (`core-archive`, `core-catalog`, `routes.rs`):**
  - Persists `encryption_meta` (`salt` + `nonce_prefix`) and a non-reversible `passphrase_verifier` inside `checkpoints.json` before Segment #1 uploads. Resuming after a pause, app close, or Windows reboot immediately verifies the passphrase and reconstructs the exact original key & nonce stream.
  - Added `GET /api/checkpoints`, `POST /api/checkpoints/{job_key}/resume`, `DELETE /api/checkpoints/{job_key}`, and a **Paused Backups** section with 1-click **Resume** inside the **Transfers** tab.
  - **Direct Uncompressed Upload** automatically skips files already present in the target folder with identical filename and byte size when re-run.
- **Comprehensive Multi-Category Storage Overview (`StorageOverviewView.tsx`, `GET /api/storage/overview`):**
  - Combines the multi-color pill `StorageBar` (Photos, Videos, Audio, Documents, ZIP64 Backups & Archives, Other) and `StorageLegend` from **Mahmud0808/TeleDrive** with per-vault analytics, Smart Codec compression savings, in-progress checkpoint storage, trash cleaner, Top 6 largest items, and local Windows disk/cache metrics from **senapati484/teledrive**.
  - Upgraded the left sidebar **Storage** card to display live total storage (including in-progress checkpoint bytes) with a mini multi-color category bar; clicking opens **Storage Overview**.

---

## [v0.2.0] - 2026-12-14 — Direct Uncompressed Upload, Dual TeleDrive Interop & Deep Material 3 Customization

### Added
- **Direct Uncompressed File & Folder Upload (`POST /api/jobs/upload-direct`):**
  - Streams individual files or complete folder hierarchies straight from disk to Telegram **without ZIP archiving** (512 KiB chunks, zero full-file RAM buffering, on-the-fly SHA-256, automatic multi-part splitting above 1,900 MiB).
  - Enhanced `FolderBrowserModal` with multi-select (`mode="multi"`) for picking files and folders together, plus a dedicated `DirectUploadModal`.
- **Bidirectional Interoperability with Both `Mahmud0808/TeleDrive` & `senapati484/teledrive` (`crates/core-telegram/src/interop.rs`):**
  - Writes standard **`Mahmud0808/TeleDrive`** `td1:{...}` media captions (single-part v1 and multi-part v2) on every uploaded file.
  - Publishes and pins compressed **`senapati484/teledrive`** `teledrive_index gz:<base64(gzip(json))>` v3 indexes (auto-chunked under 3,850 characters).
  - Added 1-click **Scan TeleDrive Channel** (`POST /api/vaults/{vault_id}/sync/scan`) to import files and folder trees uploaded from either TeleDrive app (or raw Telegram media) into StreamVault.
- **Deep Persistent Settings & Theme Engine (`apps/server/src/settings.rs`, `apps/web/src/themeEngine.ts`, `SettingsView.tsx`):**
  - Atomically persisted in `%APPDATA%\StreamVault\settings.json` via `GET/PATCH /api/settings`.
  - **9 Expressive Material 3 sections:** Account & Sync, Backup & Upload, Storage, Appearance, Playback, Notifications, Security (salted SHA-256 App PIN Lock), Advanced (workers, retries, interop toggles, proxy), and About.
  - **Deep Appearance Customization:** 12 App Icons (*Classic, Light, Midnight, Frosted Glass, Clay, Neon, Blueprint, Papercraft, Pixel, Sunset, Aurora, Gold*), 10 Material 3 Theme Colors, 4 Color Styles (*Vibrant, Tonal, Expressive, Monochrome*), 4 Theme Modes (*System, Light, Dark, AMOLED*), **Liquid Glass**, **Compact Layout**, and configurable grid columns.
- **Storage & Transfer Maintenance APIs:** `GET /api/storage/usage`, `POST /api/storage/clear-cache`, `POST /api/vaults/{vault_id}/empty-trash`, and `POST /api/jobs/clear`.

### Fixed
- **Fixed `rpc error 400: CHANNEL_INVALID caused by messages.sendMedia` on Private Channels:**
  - *Root cause:* Telegram's 64-bit `access_hash` (`i64`) exceeds JavaScript's `Number.MAX_SAFE_INTEGER` ($2^{53}-1$), causing silent precision rounding through JSON.
  - *Fix:* Serialized `access_hash` losslessly as a string (`opt_i64_str`) and added self-healing peer resolution (`resolve_and_heal_vault_peer`) to automatically repair existing vault entries in `catalog.json`.
- **Fixed Un-cancellable Stuck Jobs (`Initializing Ping-Pong RAM pipeline...`):**
  - Deferred job registration until Telegram connection and peer resolution succeed (eliminating zombie jobs), wired `tokio::select!` + `cancel_notify` to abort in-flight MTProto RPCs in < 10 ms, fast-failed permanent 400 RPC errors, and added a **Clear** button for finished jobs.

---

## [v0.1.5] - 2026-12-13 — Telegram Auth Wizard Overhaul

### Changed
- Rebuilt Telegram authentication into a guided **4-step wizard**:
  1. Live verification of `api_id` / `api_hash` against Telegram (`POST /api/auth/credentials`) with an interactive `ApiGuideDialog`.
  2. Instant QR login with 1-tap `tg://login` deep-link launcher (`ShellExecuteW`) or Phone login.
  3. 5-box auto-advancing OTP input with resend countdown and delivery-channel detection (Telegram app / SMS / Call / Email).
  4. 2FA Cloud Password support and immediate Private Channel / Saved Messages vault picker.

---

## [v0.1.2] - 2026-12-13 — Native Windows Desktop Client & Google Drive / TeleDrive UI

### Added
- **Native Windows Desktop Client (`apps/desktop` → `StreamVault.exe`):** Standalone Win32 GUI built with `tao` + `wry` (Edge WebView2), native Windows 11 dark titlebar, zero console window, embedding the Axum server and React 19 SPA via `rust-embed`.
- Redesigned the React 19 interface around a clean **Google Drive / TeleDrive** layout with Light, Dark, and AMOLED themes, drag-and-drop folder management, cursor-positioned context menu, and HTTP 206 Range media previews.

---

## [v0.1.0] - 2026-12-13 — Zero-Disk Streaming ZIP64 & Pure-Rust MTProto Core

### Added
- **`crates/core-archive`:** Forward-only **Streaming ZIP64** writer (zero `Seek`) preserving 100% Windows NTFS metadata (`0x000A` at 100-ns precision, Win32 attributes, empty directories, `\\?\` long paths), fixed 2-buffer **Ping-Pong RAM** segmenter (0 MB temp disk), Smart Codec (`Store`/`Deflate`), optional **AES-256-GCM E2EE**, and direct segmented extraction (`SegmentedReader`).
- **`crates/core-catalog`:** Multi-vault virtual drive tree, accent-insensitive Vietnamese full-text search (including deep search inside ZIP64 archives), and resumable upload checkpoints.
- **`crates/core-telegram`:** 100% Pure-Rust MTProto 2.0 engine (`grammers-client 0.12`, zero SQLite/C++ compiler required) with parallel 512 KiB uploads and automatic `FLOOD_WAIT` recovery.
- **`apps/cli` & `apps/server`:** Headless CLI (`streamvault-cli.exe`) and local Axum REST/SSE server.
