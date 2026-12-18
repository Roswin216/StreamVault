<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./docs/assets/streamvault-banner-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="./docs/assets/streamvault-banner-light.png" />
  <img src="./docs/assets/streamvault-banner-dark.png" alt="StreamVault — Ổ đĩa đám mây Telegram Zero-Disk cho Windows" width="100%" />
</picture>

<br />

**Ổ đĩa đám mây Telegram & công cụ sao lưu Streaming ZIP64 không tốn ổ tạm, giữ nguyên 100% metadata Windows NTFS — viết bằng 100% Pure Rust + React 19.**

[![Phiên bản](https://img.shields.io/badge/release-v0.2.5-0b57d0?style=flat-square)](https://github.com/Roswin216/StreamVault/releases)
[![Rust](https://img.shields.io/badge/Rust-100%25%20Pure%20Rust-000000?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![React 19](https://img.shields.io/badge/React-19%20%2B%20Tailwind%20v4-20232A?style=flat-square&logo=react&logoColor=61DAFB)](https://react.dev/)
[![Windows Native](https://img.shields.io/badge/Windows-WebView2%20Native-0078D6?style=flat-square&logo=windows)](https://github.com/Roswin216/StreamVault/blob/main/apps/desktop/src/main.rs)
[![Giấy phép](https://img.shields.io/badge/License-Apache--2.0-2ea44f?style=flat-square)](./LICENSE)

🌐 **Ngôn ngữ:** [English](./README.md) · **Tiếng Việt** &nbsp;|&nbsp; 📋 [Changelog (EN)](./CHANGELOG.md) · [Nhật ký (VI)](./CHANGELOG.vi.md)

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
  - Tự ghi caption chuẩn `td1:` của **Mahmud0808/TeleDrive** và tự cập nhật chỉ mục ghim `teledrive_index gz:` của **senapati484/teledrive**, kèm nút **Quét & đồng bộ TeleDrive** 1 chạm.
- **Ứng dụng Windows Native & Tùy biến sâu (`apps/desktop`, `apps/web`, `apps/server`, `apps/cli`)**
  - File chạy độc lập **`StreamVault.exe`** (`tao` + `wry` WebView2), không hiện cửa sổ CMD.
  - Thanh tiến độ 2 tầng + ETA chính xác, tạm dừng & tiếp tục checkpoint 1 chạm, **Tổng quan bộ nhớ** đa màu, 9 mục Cài đặt, **12 App Icons**, **10 màu Material 3**, **4 phong cách màu**, **Light / Dark / AMOLED**, **Liquid Glass** và khóa ứng dụng bằng **mã PIN**.

## Tải về & Khởi chạy nhanh

### 1. Tải bản đóng gói sẵn cho Windows (Khuyên dùng)

Tải gói **`StreamVault-v0.2.5-windows-x64.zip`** tại [**GitHub Releases**](https://github.com/Roswin216/StreamVault/releases/latest), giải nén vào bất kỳ thư mục nào (vd `%LOCALAPPDATA%\StreamVault\`) và mở **`StreamVault.exe`**.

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

StreamVault được viết mới hoàn toàn từ đầu bằng Pure Rust và React 19 (giấy phép [Apache-2.0](./LICENSE)), lấy cảm hứng thiết kế và xây dựng chuẩn tương thích dữ liệu 2 chiều với 2 dự án mã nguồn mở xuất sắc:

- [**Mahmud0808/TeleDrive**](https://github.com/Mahmud0808/TeleDrive) — Cảm hứng về bố cục Cài đặt & Giao diện Material 3 Expressive (App Icons, bảng màu Material 3), thanh `StorageBar` phân loại dung lượng, và tương thích chuẩn caption `td1:`.
- [**senapati484/teledrive**](https://github.com/senapati484/teledrive) — Cảm hứng về giao diện ổ đĩa phong cách Google Drive gọn gàng, thống kê dung lượng đa kho, và tương thích chuẩn chỉ mục ghim `teledrive_index gz:`.

Nếu bạn thích StreamVault, hãy dành tặng ⭐ cho cả 2 dự án gốc trên để ủng hộ các tác giả nhé!
