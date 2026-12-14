# Changelog

🌐 **Language:** **English** · [Tiếng Việt](./CHANGELOG.vi.md)

All notable milestones in **StreamVault** are documented chronologically here so users and contributors can follow the full evolution of the project.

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
