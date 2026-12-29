# Contributing to StreamVault

Thanks for contributing to **StreamVault**!

## Repository Layout

- `crates/core-archive` — Pure-Rust streaming ZIP64 writer/extractor, NTFS `0x000A`, Ping-Pong RAM segmenter, AES-256-GCM / `SVEF01` crypto.
- `crates/core-catalog` — Virtual drive tree, Vietnamese accent-insensitive search, checkpoints, sync snapshots & tombstones.
- `crates/core-telegram` — Pure-Rust MTProto 2.0 (`grammers-client 0.12`), DPAPI-wrapped session store, chunked upload/download, TeleDrive interop.
- `apps/server` — Local Axum REST/SSE API with loopback security middleware, PBKDF2 PIN lock, Range streaming, and embedded React SPA.
- `apps/desktop` — Native Windows Win32 (`tao`) + WebView2 (`wry`) shell with seamless Acrylic/Mica titlebar and native drag-and-drop.
- `apps/cli` — Headless CLI (`streamvault-cli`).
- `apps/web` — React 19 + TypeScript + Tailwind CSS v4 frontend.

## Development Setup

### Prerequisites
- Rust stable toolchain (MSVC or `x86_64-pc-windows-gnu` on Windows; GCC/Clang + `pkg-config` on Linux)
- Node.js 22+ (for `apps/web`)
- Windows WebView2 Runtime (pre-installed on Windows 11 and modern Windows 10)
- On Linux: `libgtk-3-dev`, `libwebkit2gtk-4.1-dev`, `libjavascriptcoregtk-4.1-dev`, `libsoup-3.0-dev`, `librsvg2-dev`

### Build & Test

```powershell
# Frontend type-check & production bundle
cd apps/web
npm ci
npm run build
cd ../..

# Rust formatting, tests & release build
cargo fmt --all -- --check
cargo test --workspace --locked
.\build.ps1 -RebuildWeb
```

## Pull Request Checklist

- Keep changes minimal and focused; do not commit personal Telegram sessions, credentials, `catalog.json`, `checkpoints.json`, `settings.json`, or temporary screenshots/logs.
- Maintain **backward compatibility** for existing ZIP64 archives, `ArchiveManifest`, `SVEF01` blobs, `catalog.json`, and `checkpoints.json`. Add regression tests when touching serialization, crypto, or archive parsing.
- Do not change the `td1:` or `teledrive_index gz:` wire formats without testing against upstream `Mahmud0808/TeleDrive` and `senapati484/teledrive`.
- Run `cargo fmt --all -- --check`, `cargo test --workspace --locked`, and `npm run build` before opening a PR.
- For security issues, follow [SECURITY.md](./SECURITY.md) instead of filing a public issue.
