<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/streamvault-banner-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/assets/streamvault-banner-light.png" />
  <img src="./docs/assets/streamvault-banner-dark.png" alt="StreamVault — Zero-disk Telegram Cloud Drive for Windows" width="100%" />
</picture>

<br />

**Zero-disk streaming ZIP64 Telegram Cloud Drive & NTFS-preserving backup engine — built in 100% pure Rust + React 19.**

[![Version](https://img.shields.io/badge/release-v0.2.5-0b57d0?style=flat-square)](https://github.com/Roswin216/StreamVault/releases)
[![Rust](https://img.shields.io/badge/Rust-100%25%20Pure%20Rust-000000?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![React 19](https://img.shields.io/badge/React-19%20%2B%20Tailwind%20v4-20232A?style=flat-square&logo=react&logoColor=61DAFB)](https://react.dev/)
[![Windows Native](https://img.shields.io/badge/Windows-WebView2%20Native-0078D6?style=flat-square&logo=windows)](https://github.com/Roswin216/StreamVault/blob/main/apps/desktop/src/main.rs)
[![License](https://img.shields.io/badge/License-Apache--2.0-2ea44f?style=flat-square)](./LICENSE)

🌐 **Language:** **English** · [Tiếng Việt](./README.vi.md) &nbsp;|&nbsp; 📋 [Changelog (EN)](./CHANGELOG.md) · [Nhật ký (VI)](./CHANGELOG.vi.md)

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

- **100% Pure-Rust Telegram MTProto Engine (`crates/core-telegram`)**
  - Powered by `grammers-client 0.12` with a pure-Rust atomic JSON session store (zero SQLite / C compiler required).
  - Supports **QR Code Login** and **Phone + OTP + 2FA Cloud Password**.
  - `TelegramSegmentSink` streams RAM buffers in parallel **512 KiB** `upload.saveBigFilePart` parts with automatic `FLOOD_WAIT` recovery, exponential retry backoff, and live progress telemetry.
  - **Pinned Catalog Sync**: push & pull your entire virtual drive catalog via a pinned message inside your Telegram vault channel.

- **Direct Uncompressed Upload & Dual TeleDrive Interoperability (`crates/core-telegram/src/interop.rs`)**
  - Upload individual files or full folder trees **uncompressed** directly from disk (512 KiB streaming parts, zero full-file RAM buffer, auto-split > 1,900 MiB).
  - **2-way compatibility with BOTH [`Mahmud0808/TeleDrive`](https://github.com/Mahmud0808/TeleDrive) (`td1:` media captions) and [`senapati484/teledrive`](https://github.com/senapati484/teledrive) (`teledrive_index gz:` pinned index)**: files uploaded in StreamVault show up & download natively in both apps, and clicking **Scan TeleDrive Channel** imports files uploaded from either app into StreamVault.

- **Native Windows Desktop Client + Deep Customization (`apps/desktop` + `apps/server` + `apps/web` + `apps/cli`)**
  - **Native Windows App (`StreamVault.exe`)**: Standalone Win32 GUI application (`tao` + embedded WebView2 `wry`, native Windows 11 dark titlebar, taskbar icon, zero CMD console window, in-process Axum HTTP/SSE + `Range` video streaming server).
  - **Authentic Google Drive / TeleDrive Material 3 UI**: Expressive 9-section Settings (`Account`, `Backup`, `Storage`, `Appearance`, `Playback`, `Notifications`, `Security` with salted SHA-256 PIN lock, `Advanced`, `About`), **12 App Icons**, **10 Material 3 Theme Colors**, **4 Color Styles** (`Vibrant`, `Tonal`, `Expressive`, `Monochrome`), **Light / Dark / AMOLED / System**, **Liquid Glass**, **Compact Layout**, and configurable grid columns.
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

### 1. Download Pre-built Windows Binaries (Recommended)

Download the latest **`StreamVault-v0.2.5-windows-x64.zip`** from [**GitHub Releases**](https://github.com/Roswin216/StreamVault/releases/latest), extract it anywhere (e.g. `C:\Program Files\StreamVault\` or `%LOCALAPPDATA%\StreamVault\`), and double-click **`StreamVault.exe`**.

Or after building from source, run:

```powershell
.\target\release\StreamVault.exe
```

### 2. CLI Zero-Disk Backup directly to Telegram

```powershell
# Sign in to Telegram (QR code or Phone + OTP + 2FA)
.\streamvault-cli.exe login --qr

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

StreamVault is an independent codebase written from scratch in pure Rust and React 19 (licensed under [Apache-2.0](./LICENSE)), inspired by and designed to interoperate smoothly with two outstanding open-source Telegram Cloud Drive projects:

- [**Mahmud0808/TeleDrive**](https://github.com/Mahmud0808/TeleDrive) — Inspiration for the Expressive Material 3 Settings & Appearance layout (App Icons, Material 3 color palettes), multi-category `StorageBar` breakdown UX, and compatibility with the `td1:` media caption metadata protocol.
- [**senapati484/teledrive**](https://github.com/senapati484/teledrive) — Inspiration for the clean Google-Drive-style desktop workspace, multi-vault storage analytics, and compatibility with the `teledrive_index gz:` pinned channel index protocol.

If you enjoy StreamVault, please consider giving a ⭐ to both upstream projects as well!
