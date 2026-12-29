<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/streamvault-banner-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/assets/streamvault-banner-light.png" />
  <img src="./docs/assets/streamvault-banner-dark.png" alt="StreamVault — Zero-disk Telegram Cloud Drive for Windows" width="100%" />
</picture>

<br />

**Zero-disk streaming ZIP64 Telegram Cloud Drive & NTFS-preserving backup engine — Pure-Rust Core (no C/SQLite) + React 19 / TypeScript UI.**

[![Version](https://img.shields.io/badge/release-v1.1.0-0b57d0?style=flat-square)](https://github.com/Roswin216/StreamVault/releases)
[![Rust Core](https://img.shields.io/badge/Core-Pure%20Rust%20(No%20C%2FSQLite)-000000?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![React 19](https://img.shields.io/badge/UI-React%2019%20%2B%20TypeScript-20232A?style=flat-square&logo=react&logoColor=61DAFB)](https://react.dev/)
[![Platforms](https://img.shields.io/badge/Platforms-Windows%20x64%20%7C%20Linux%20x64-0078D6?style=flat-square)](https://github.com/Roswin216/StreamVault/releases/latest)
[![License](https://img.shields.io/badge/License-Apache--2.0-2ea44f?style=flat-square)](./LICENSE)

🌐 **Language:** **English** · [Tiếng Việt](./README.vi.md) &nbsp;|&nbsp; 📋 [Changelog (EN)](./CHANGELOG.md) · [Nhật ký (VI)](./CHANGELOG.vi.md) &nbsp;|&nbsp; 🔒 [Security](./SECURITY.md) · [Contributing](./CONTRIBUTING.md)

</div>

StreamVault combines a Google-Drive-style visual workspace (drag-and-drop folders, multi-vaults, instant HTTP 206 media streaming, QR/OTP Telegram sign-in, multi-category storage overview, deep Material 3 theming) with **Direct Uncompressed Upload** (2-way compatible with [`Mahmud0808/TeleDrive`](https://github.com/Mahmud0808/TeleDrive) & [`senapati484/teledrive`](https://github.com/senapati484/teledrive)) and a **Zero-Disk Streaming ZIP64** pipeline built specifically for backing up 100+ GB local folders on low-disk-space Windows machines while keeping **100% of NTFS metadata** (`CreationTime`, `LastWriteTime`, `LastAccessTime` at 100-ns precision, Win32 attributes, empty folders, and `\\?\` paths > 260 chars).

## Screenshots

| Native Windows Workspace (AMOLED + Aurora) | Multi-Category Storage Overview |
| :---: | :---: |
| ![StreamVault Drive Workspace](./docs/screenshots/drive-workspace.png) | ![StreamVault Storage Overview](./docs/screenshots/storage-overview.png) |

<p align="center">
  <img src="./docs/screenshots/appearance-themes.png" alt="StreamVault Appearance — 12 App Icons & 10 Material 3 Themes" width="88%" />
  <br />
  <sub><em>Expressive Material 3 Appearance — 12 App Icons, 10 Theme Colors, 4 Color Styles, Light / Dark / AMOLED & Liquid Glass</em></sub>
</p>

## Architecture at a Glance

```mermaid
flowchart LR
    Disk["Windows NTFS Folder (100+ GB, Long Paths)"] -->|Read 100-ns FILETIME| Zip["Streaming ZIP64 + Smart Codec (Zero Seek)"]
    Zip --> RAM["Ping-Pong Double RAM Buffer (0 MB Temp Disk)"]
    RAM -->|Optional AES-256-GCM E2EE| Sink["Telegram MTProto 2.0 Sink (512 KiB Parts + Checkpoints)"]
    Disk -->|Direct Uncompressed Mode| Direct["512 KiB Streaming File Uploader (td1 + gz index)"]
    Sink --> TG["Telegram Private Channel / Saved Messages"]
    Direct --> TG
    TG <--> Interop["2-Way Interop: Mahmud0808/TeleDrive & senapati484/teledrive"]
```

## Key Highlights

- **Zero-Disk Streaming ZIP64 (`crates/core-archive`)**
  - Forward-only PKWARE APPNOTE 6.3.10 writer (no `Seek`) supporting `> 4 GiB` files, `> 4 GiB` archives, `> 65,535` entries, and UTF-8 paths (`0x0800`).
  - **NTFS Extra Field `0x000A` (36 bytes)**: captures & restores exact 100-ns Windows `FILETIME` (`Mtime`, `Atime`, `Ctime`), Win32 attributes (`READONLY`/`HIDDEN`/`SYSTEM`/`ARCHIVE`), empty directories (restored bottom-up), and extended `\\?\` long paths.
  - **Ping-Pong Double-Buffered RAM Segmenter**: pre-allocates exactly **2 reusable RAM buffers** (`2 × segment_size`) with zero per-segment heap allocations, pipelining compression and hashing/uploading in parallel.
  - **Smart Codec**: automatically selects `Store (0)` for pre-compressed photos/videos/archives and `Deflate (8)` for text/JSON/DB files.
  - **Optional AES-256-GCM E2EE**: PBKDF2-HMAC-SHA256 key derivation + per-segment authenticated encryption (AAD bound to segment index). Leave disabled for direct 7-Zip / WinRAR compatibility.
  - **Direct Segmented Extraction (`SegmentedReader`)**: verifies and extracts directly from `.zip.001..N` without joining a monolithic `.zip` on disk first.

- **Virtual Drive Catalog & Vietnamese-Aware Search (`crates/core-catalog`)**
  - Multi-vault tree (Saved Messages, private Telegram channels, groups, and offline Local Vaults).
  - Drag-and-drop folder reorganization with cycle protection, Starred, Recent, and Trash.
  - Accent-insensitive full-text search (e.g. `"tai lieu du an"` matches `"Tài liệu dự án"`) across both drive items **and** indexed files inside ZIP64 backups without downloading them.
  - Crash-proof **Upload Checkpoints** so interrupted multi-gigabyte Telegram backups resume seamlessly by skipping already-uploaded RAM segments whose SHA-256 matches.

- **Pure-Rust Telegram MTProto Engine (`crates/core-telegram`)**
  - Powered by `grammers-client 0.12` with an atomic JSON session store wrapped in **Windows DPAPI** (`CryptProtectData` / `CryptUnprotectData`, zero SQLite / C compiler required). Legacy plaintext JSON sessions migrate automatically.
  - Supports **QR Code Login** and **Phone + OTP + 2FA Cloud Password**.
  - `TelegramSegmentSink` streams RAM buffers in parallel **512 KiB** `upload.saveBigFilePart` parts with automatic `FLOOD_WAIT` recovery, `FILE_PART_MISSING` part repair, exponential retry backoff, and live progress telemetry.
  - **Pinned Catalog Sync**: push & pull your entire virtual drive catalog via a pinned message inside your Telegram vault channel.

- **Direct Uncompressed Upload & Dual TeleDrive Interoperability (`crates/core-telegram/src/interop.rs`)**
  - Upload individual files or full folder trees **uncompressed** directly from disk (512 KiB streaming parts, zero full-file RAM buffer, auto-split > 1,900 MiB).
  - **2-way compatibility with BOTH [`Mahmud0808/TeleDrive`](https://github.com/Mahmud0808/TeleDrive) (`td1:` v1/v2 captions) and [`senapati484/teledrive`](https://github.com/senapati484/teledrive) (`teledrive_index gz:` v3 pinned index)**: files uploaded in StreamVault show up & download natively in both apps, and clicking **Scan TeleDrive Channel** imports files uploaded from either app into StreamVault.
  - *Compatibility & rate-limit note:* Tested against both upstream `main` branches as of December 2026. If either upstream project changes its caption/index schema, or multiple apps overwrite the same pinned index concurrently, run **Scan TeleDrive Channel** to rebuild the local tree. For **tens of thousands of small files**, prefer **Zero-Disk ZIP64 Backup** over Direct Uncompressed Upload to avoid Telegram `FLOOD_WAIT` limits.

- **Native Windows Desktop Client + Security & Deep Customization (`apps/desktop` + `apps/server` + `apps/web` + `apps/cli`)**
  - **Native Windows App (`StreamVault.exe`)**: Standalone Win32 GUI application (`tao` + embedded WebView2 `wry`, seamless Windows 10/11 Mica/Acrylic borderless titlebar, native icon sync, zero CMD console window, in-process Axum HTTP/SSE + `Range` video streaming server).
  - **Security Hardening:** Loopback-only (`127.0.0.1`) ephemeral server with `Host` / `Origin` / `Sec-Fetch-Site` validation and random per-launch `HttpOnly; SameSite=Strict` session token, **PBKDF2-HMAC-SHA256** (`600,000` iterations + random salt + 5-attempt lockout) App PIN lock, **Windows DPAPI** session encryption, and ZIP Slip / Windows reserved-name / reparse-point extraction checks (see [SECURITY.md](./SECURITY.md)).
  - **Authentic Google Drive / TeleDrive Material 3 UI**: Expressive 9-section Settings (`Account`, `Backup`, `Storage`, `Appearance`, `Playback`, `Notifications`, `Security`, `Advanced`, `About`), **12 App Icons**, **10 Material 3 Theme Colors**, **4 Color Styles** (`Vibrant`, `Tonal`, `Expressive`, `Monochrome`), **Light / Dark / AMOLED / System**, **Windows Mica/Acrylic**, **Compact Layout**, and configurable grid columns.
  - **Backward Compatibility:** Archives, manifests (`format_version: 1`, including legacy `100,000`-iteration PBKDF2 E2EE manifests), `SVEF01` files, and `catalog.json` snapshots from `v0.1.0–v0.2.5` remain readable and extractable in `v1.1.0`.
  - Full development history is tracked in [CHANGELOG.md](./CHANGELOG.md).

## Workspace Layout

```text
crates/
  core-archive/   # Streaming ZIP64, NTFS 0x000A, Ping-Pong RAM, AES-256-GCM, SegmentedReader
  core-catalog/   # Virtual Drive tree, Vietnamese FTS search, checkpoints, sync snapshots
  core-telegram/  # Pure-Rust MTProto (grammers 0.12), QR/OTP auth, TelegramSegmentSink
apps/
  web/            # React 19 + TypeScript + Vite + Tailwind CSS v4 (Material 3 / AMOLED UI)
  server/         # Axum REST/SSE API, Range media streamer, local FS browser, embedded SPA
  desktop/        # Native Windows GUI Client (`StreamVault.exe`, Win32 tao + WebView2 wry)
  cli/            # Command-line tool (`streamvault-cli.exe`) for headless backup/restore/verify
```

## Quick Start

### 1. Download Pre-built Binaries (Windows & Linux x64)

- **Windows x64:** Download **`StreamVault-v1.1.0-windows-x64.zip`** from [**GitHub Releases**](https://github.com/Roswin216/StreamVault/releases/latest), extract it anywhere (e.g. `C:\Program Files\StreamVault\` or `%LOCALAPPDATA%\StreamVault\`), and double-click **`StreamVault.exe`**.
- **Linux x64:** Download **`StreamVault-v1.1.0-linux-x64.tar.gz`**, extract, and run `./StreamVault` (or `./install.sh` to install binaries, icon, and `.desktop` entry into `~/.local`). Requires GTK 3 and WebKit2GTK 4.1 (`sudo apt install libgtk-3-0 libwebkit2gtk-4.1-0` on Debian/Ubuntu 22.04+).
  - *Linux notes:* Mount external/secondary drives with write permission via your file manager (`udisks`/polkit) before backing up or restoring to them. StreamVault stores data in `~/.streamvault` with `0o600` owner-only permissions and skips special files (FIFOs, sockets, device nodes, symlinks). On Wayland/NVIDIA setups where WebKitGTK shows a blank window, launch with `WEBKIT_DISABLE_DMABUF_RENDERER=1 ./StreamVault`.

> **Verify checksum (SmartScreen note):** Release binaries are unsigned, so Windows SmartScreen may warn on first run. Compare against the `SHA256SUMS.txt` attached to every release:
> ```powershell
> Get-FileHash .\StreamVault-v1.1.0-windows-x64.zip -Algorithm SHA256
> ```

Or after building from source, run:

```powershell
.\target\release\StreamVault.exe
```

### 2. CLI Zero-Disk Backup directly to Telegram

First, obtain your own Telegram `api_id` and `api_hash` at [my.telegram.org](https://my.telegram.org) → **API development tools** (stored locally inside `%APPDATA%\StreamVault\telegram_config.json` after first login).

```powershell
# Sign in to Telegram (QR code or Phone + OTP + 2FA)
.\streamvault-cli.exe login --api-id <YOUR_API_ID> --api-hash "<YOUR_API_HASH>" --qr

# Subsequent logins / sessions reuse saved credentials automatically
.\streamvault-cli.exe whoami

# (Optional) Create a private Telegram channel as your dedicated backup vault
.\streamvault-cli.exe vaults --create-channel "StreamVault Storage"

# Stream-backup a large folder straight from RAM to Telegram (0 MB temp archive on disk!)
.\streamvault-cli.exe backup `
  --source "$env:USERPROFILE\Documents\MyBackup" `
  --segment-mb 256 `
  --codec auto

# Restore later with 100% original Windows NTFS timestamps & folder tree
.\streamvault-cli.exe restore --node "MyBackup" --output "$env:USERPROFILE\Downloads\Restored"
```

### 3. Local Offline Archive & Verification Commands

```powershell
# Zero-disk benchmark (0 bytes written to disk)
.\streamvault-cli.exe pack --source "$env:USERPROFILE\Documents\Archive" --segment-mb 64 --discard

# Pack into local encrypted or plain ZIP64 segments
.\streamvault-cli.exe pack --source "$env:USERPROFILE\Documents\Archive" --output-dir ".\out" --segment-mb 64 --encrypt "my-passphrase"

# Verify SHA-256 + ZIP64 CRC-32 + NTFS 0x000A directly from segments
.\streamvault-cli.exe verify --input ".\out\Archive.manifest.json" --passphrase "my-passphrase"

# Extract directly from segments (no monolithic .zip join needed)
.\streamvault-cli.exe unpack --input ".\out\Archive.manifest.json" --output "$env:USERPROFILE\Downloads\Restored" --passphrase "my-passphrase"
```

## Building from Source

```powershell
# 1. Build frontend bundle (embedded into Rust binary via rust-embed)
cd apps/web
npm install
npm run build
cd ../..

# 2. Build both Native Windows Client (StreamVault.exe) and CLI (streamvault-cli.exe)
cargo build --release -p streamvault-desktop -p streamvault-cli
```

> **Windows GNU toolchain note (without Visual Studio Build Tools):** Run `.\build.ps1` (or `.\build.ps1 -Test`), which automatically locates `llvm-dlltool.exe` + Rust's bundled `ld.lld.exe` and compiles the entire app cleanly with zero MSVC/GCC dependencies.

## Development Note

This project was developed through human–AI collaboration: the author drove the concept, technical approach, feature direction, UX design, and real-world Windows/Telegram validation, while AI assisted with translating and implementing the core Rust algorithms/logic along with automated test suites.

## Credits & Inspiration

StreamVault is an independent codebase written from scratch with a pure-Rust backend/engine/desktop core (zero C/SQLite dependencies) and a React 19 + TypeScript frontend UI (licensed under [Apache-2.0](./LICENSE)), inspired by and designed to interoperate smoothly with two outstanding open-source Telegram Cloud Drive projects:

- [**Mahmud0808/TeleDrive**](https://github.com/Mahmud0808/TeleDrive) — Inspiration for the Expressive Material 3 Settings & Appearance layout (App Icons, Material 3 color palettes), multi-category `StorageBar` breakdown UX, and compatibility with the `td1:` media caption metadata protocol.
- [**senapati484/teledrive**](https://github.com/senapati484/teledrive) — Inspiration for the clean Google-Drive-style desktop workspace, multi-vault storage analytics, and compatibility with the `teledrive_index gz:` pinned channel index protocol.

If you enjoy StreamVault, please consider giving a ⭐ to both upstream projects as well!
