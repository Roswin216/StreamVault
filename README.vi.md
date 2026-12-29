<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/streamvault-banner-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/assets/streamvault-banner-light.png" />
  <img src="./docs/assets/streamvault-banner-dark.png" alt="StreamVault — Ổ đĩa đám mây Telegram Zero-Disk cho Windows" width="100%" />
</picture>

<br />

**Ổ đĩa đám mây Telegram & công cụ sao lưu Streaming ZIP64 không tốn ổ tạm, giữ nguyên 100% metadata Windows NTFS — Lõi Pure Rust (không C/SQLite) + Giao diện React 19 / TypeScript.**

[![Phiên bản](https://img.shields.io/badge/release-v1.1.0-0b57d0?style=flat-square)](https://github.com/Roswin216/StreamVault/releases)
[![Rust Core](https://img.shields.io/badge/Lõi-Pure%20Rust%20(Không%20C%2FSQLite)-000000?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![React 19](https://img.shields.io/badge/UI-React%2019%20%2B%20TypeScript-20232A?style=flat-square&logo=react&logoColor=61DAFB)](https://react.dev/)
[![Nền tảng](https://img.shields.io/badge/Platforms-Windows%20x64%20%7C%20Linux%20x64-0078D6?style=flat-square)](https://github.com/Roswin216/StreamVault/releases/latest)
[![Giấy phép](https://img.shields.io/badge/License-Apache--2.0-2ea44f?style=flat-square)](./LICENSE)

🌐 **Ngôn ngữ:** [English](./README.md) · **Tiếng Việt** &nbsp;|&nbsp; 📋 [Changelog (EN)](./CHANGELOG.md) · [Nhật ký (VI)](./CHANGELOG.vi.md) &nbsp;|&nbsp; 🔒 [Bảo mật](./SECURITY.md) · [Đóng góp](./CONTRIBUTING.md)

</div>

StreamVault kết hợp trải nghiệm ổ đĩa đám mây kiểu Google Drive (kéo-thả thư mục, đa kho lưu trữ, xem trước ảnh/video HTTP 206 Range, đăng nhập Telegram QR/OTP, tổng quan bộ nhớ đa màu, tùy biến giao diện Material 3 sâu) với chế độ **Tải tệp/thư mục không nén** (tương thích 2 chiều với [`Mahmud0808/TeleDrive`](https://github.com/Mahmud0808/TeleDrive) & [`senapati484/teledrive`](https://github.com/senapati484/teledrive)) và động cơ **Zero-Disk Streaming ZIP64** chuyên sao lưu thư mục 100+ GB trên máy Windows ít dung lượng trống mà vẫn giữ nguyên **100% metadata NTFS** (`CreationTime`, `LastWriteTime`, `LastAccessTime` chính xác 100 ns, thuộc tính ẩn/hệ thống, thư mục rỗng và đường dẫn dài `\\?\` > 260 ký tự).

## Hình ảnh thực tế

| Không gian làm việc Windows Native (AMOLED + Aurora) | Tổng quan bộ nhớ đa loại tệp |
| :---: | :---: |
| ![Giao diện chính StreamVault](./docs/screenshots/drive-workspace.png) | ![Tổng quan bộ nhớ StreamVault](./docs/screenshots/storage-overview.png) |

<p align="center">
  <img src="./docs/screenshots/appearance-themes.png" alt="Tùy biến giao diện StreamVault — 12 App Icons & 10 màu Material 3" width="88%" />
  <br />
  <sub><em>Tùy biến Material 3 chuyên sâu — 12 App Icons, 10 màu chủ đề, 4 phong cách màu, Light / Dark / AMOLED & Liquid Glass</em></sub>
</p>

## Kiến trúc tổng quan

```mermaid
flowchart LR
    Disk["Thư mục Windows NTFS (100+ GB, Đường dẫn dài)"] -->|Đọc FILETIME 100 ns| Zip["Streaming ZIP64 + Smart Codec (Không Seek)"]
    Zip --> RAM["Bộ đệm RAM Ping-Pong 2 buffer (0 MB ổ tạm)"]
    RAM -->|Tùy chọn AES-256-GCM E2EE| Sink["Telegram MTProto 2.0 Sink (Mảnh 512 KiB + Checkpoint)"]
    Disk -->|Chế độ tải không nén| Direct["Stream từng tệp 512 KiB (td1 + gz index)"]
    Sink --> TG["Private Channel / Saved Messages Telegram"]
    Direct --> TG
    TG <--> Interop["Tương thích 2 chiều: Mahmud0808/TeleDrive & senapati484/teledrive"]
```

## Tính năng nổi bật

- **Zero-Disk Streaming ZIP64 (`crates/core-archive`)**
  - Ghi ZIP64 một chiều (không cần `Seek`), hỗ trợ tệp > 4 GiB, gói > 4 GiB, > 65.535 tệp và đường dẫn UTF-8.
  - **Trường mở rộng NTFS `0x000A` (36 byte):** bảo toàn & khôi phục chính xác dấu thời gian 100 ns của Windows, thuộc tính Win32 (`READONLY`/`HIDDEN`/`SYSTEM`/`ARCHIVE`), thư mục rỗng và đường dẫn dài `\\?\`.
  - **Ping-Pong Double-Buffered RAM:** cấp phát cố định đúng 2 buffer RAM (`2 × segment_size`) — nén và tải lên Telegram song song với **0 MB file tạm trên ổ đĩa**.
  - **Smart Codec & AES-256-GCM E2EE:** tự chọn `Store` cho ảnh/video/file nén và `Deflate` cho văn bản/DB; tùy chọn mã hóa đầu cuối từng mảnh (hỗ trợ tạm dừng & nối tiếp bất cứ lúc nào nhờ lưu `salt`/`nonce_prefix` trong checkpoint).
- **Tải tệp / thư mục không nén & Tương thích 2 chiều TeleDrive (`crates/core-telegram/src/interop.rs`)**
  - Upload thẳng từng tệp hoặc cây thư mục không nén ZIP (stream 512 KiB, tự chia mảnh khi file > 1,900 MiB).
  - Tự ghi caption chuẩn `td1:` (v1/v2) của **Mahmud0808/TeleDrive** và tự cập nhật chỉ mục ghim `teledrive_index gz:` (v3) của **senapati484/teledrive**, kèm nút **Quét & đồng bộ TeleDrive** 1 chạm.
  - *Lưu ý tương thích & giới hạn tốc độ:* Đã kiểm thử với nhánh `main` của cả 2 repo gốc đến tháng 12/2026; nếu upstream đổi schema hoặc ghi đè pinned index đồng thời, hãy bấm **Quét kênh TeleDrive** để đồng bộ lại. Khi đẩy **hàng chục nghìn file nhỏ**, nên dùng **Backup ZIP64** thay vì Direct Uncompressed để tránh bị Telegram giới hạn `FLOOD_WAIT`.
- **Ứng dụng Windows Native, Bảo mật & Tùy biến sâu (`apps/desktop`, `apps/web`, `apps/server`, `apps/cli`)**
  - File chạy độc lập **`StreamVault.exe`** (`tao` + `wry` WebView2), thanh tiêu đề Mica/Acrylic liền mạch trên Windows 10/11, đồng bộ icon app native, không hiện cửa sổ CMD.
  - **Bảo mật:** Session Telegram bọc bằng **Windows DPAPI** (`SVDPAPI1:`), khóa PIN **PBKDF2-HMAC-SHA256** (`600,000` vòng + salt ngẫu nhiên + khóa tạm sau 5 lần sai), API nội bộ chỉ bind `127.0.0.1` kèm kiểm tra `Host`/`Origin` + token phiên ngẫu nhiên (`HttpOnly; SameSite=Strict`), và chặn ZIP Slip / tên thiết bị Windows / reparse point (xem [SECURITY.md](./SECURITY.md)).
  - **Tương thích ngược:** Toàn bộ bản sao lưu, manifest (`format_version: 1`, gồm cả E2EE PBKDF2 `100,000` vòng cũ), tệp `SVEF01` và snapshot `catalog.json` từ `v0.1.0–v0.2.5` vẫn tải, giải mã và giải nén bình thường trên `v1.1.0`.
  - Thanh tiến độ 2 tầng + ETA chính xác, tạm dừng & tiếp tục checkpoint không cộng trùng, tự tải bù `FILE_PART_MISSING`, **Tổng quan bộ nhớ** đa màu, 9 mục Cài đặt, **12 App Icons**, **10 màu Material 3**, **4 phong cách màu**, **Light / Dark / AMOLED**, **Windows Mica/Acrylic**.

## Tải về & Khởi chạy nhanh

### 1. Tải bản đóng gói sẵn (Windows & Linux x64)

- **Windows x64:** Tải gói **`StreamVault-v1.1.0-windows-x64.zip`** tại [**GitHub Releases**](https://github.com/Roswin216/StreamVault/releases/latest), giải nén vào bất kỳ thư mục nào (vd `%LOCALAPPDATA%\StreamVault\`) và mở **`StreamVault.exe`**.
- **Linux x64:** Tải gói **`StreamVault-v1.1.0-linux-x64.tar.gz`**, giải nén rồi chạy `./StreamVault` (hoặc chạy `./install.sh` để cài vào `~/.local/bin` kèm icon và `.desktop` entry). Cần có GTK 3 và WebKit2GTK 4.1 (`sudo apt install libgtk-3-0 libwebkit2gtk-4.1-0` trên Debian/Ubuntu 22.04+).
  - *Lưu ý Linux:* Nếu lưu/khôi phục sang ổ đĩa khác, hãy mount ổ đĩa đó kèm quyền ghi qua trình quản lý tệp (`udisks`/polkit) trước. Dữ liệu nằm ở `~/.streamvault` với quyền `0o600` (chỉ chủ sở hữu), tự bỏ qua FIFO/socket/symlink/device node. Nếu WebKitGTK trắng màn hình trên Wayland/NVIDIA, chạy bằng `WEBKIT_DISABLE_DMABUF_RENDERER=1 ./StreamVault`.

> **Kiểm tra mã băm SHA-256 (lưu ý SmartScreen):** File `.exe` chưa có chữ ký số EV nên Windows SmartScreen có thể cảnh báo lần đầu. Đối chiếu với file `SHA256SUMS.txt` đính kèm trên trang Release:
> ```powershell
> Get-FileHash .\StreamVault-v1.1.0-windows-x64.zip -Algorithm SHA256
> ```

> **Dùng CLI với Telegram:** Lấy `api_id` và `api_hash` của riêng bạn tại [my.telegram.org](https://my.telegram.org) → **API development tools**, sau đó đăng nhập lần đầu bằng:
> ```powershell
> .\target\release\streamvault-cli.exe login --api-id <YOUR_API_ID> --api-hash "<YOUR_API_HASH>" --qr
> ```

### 2. Hoặc biên dịch trực tiếp từ mã nguồn

```powershell
# 1. Biên dịch frontend React 19 & toàn bộ Rust workspace (hỗ trợ tự động GNU + lld không cần Visual Studio)
.\build.ps1 -RebuildWeb

# 2. Mở ứng dụng Windows Native
.\target\release\StreamVault.exe

# 3. Hoặc dùng công cụ CLI
.\target\release\streamvault-cli.exe --help
```

Xem chi tiết toàn bộ tiến trình phát triển tại [CHANGELOG.vi.md](./CHANGELOG.vi.md) (hoặc [CHANGELOG.md](./CHANGELOG.md)).

## Ghi chú phát triển

Dự án được xây dựng theo hình thức kết hợp giữa người và AI: tác giả lên ý tưởng, phương án kỹ thuật, định hướng tính năng, thiết kế trải nghiệm và kiểm thử thực tế trên Windows/Telegram; AI hỗ trợ biên dịch/hiện thực hóa các thuật toán và logic cốt lõi bằng Rust cùng bộ kiểm thử tự động.

## Ghi nguồn & Cảm hứng (Credits & Inspiration)

StreamVault được viết mới hoàn toàn từ đầu với lõi/engine/desktop thuần Rust (không phụ thuộc C/SQLite) và giao diện frontend React 19 + TypeScript (giấy phép [Apache-2.0](./LICENSE)), lấy cảm hứng thiết kế và xây dựng chuẩn tương thích dữ liệu 2 chiều với 2 dự án mã nguồn mở xuất sắc:

- [**Mahmud0808/TeleDrive**](https://github.com/Mahmud0808/TeleDrive) — Cảm hứng về bố cục Cài đặt & Giao diện Material 3 Expressive (App Icons, bảng màu Material 3), thanh `StorageBar` phân loại dung lượng, và tương thích chuẩn caption `td1:`.
- [**senapati484/teledrive**](https://github.com/senapati484/teledrive) — Cảm hứng về giao diện ổ đĩa phong cách Google Drive gọn gàng, thống kê dung lượng đa kho, và tương thích chuẩn chỉ mục ghim `teledrive_index gz:`.

Nếu bạn thích StreamVault, hãy dành tặng ⭐ cho cả 2 dự án gốc trên để ủng hộ các tác giả nhé!
