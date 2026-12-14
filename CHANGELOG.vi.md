# Nhật ký phát triển (Changelog)

🌐 **Ngôn ngữ:** [English](./CHANGELOG.md) · **Tiếng Việt**

Tất cả các mốc phát triển quan trọng của **StreamVault** được ghi nhận theo trình tự thời gian để người dùng và cộng đồng GitHub theo dõi toàn bộ quá trình tiến hóa của ứng dụng.

---

## [v0.2.1] - 2026-12-14 — Thanh tiến độ 2 tầng + ETA, Tạm dừng/Tiếp tục E2EE & Tổng quan bộ nhớ

### Tính năng mới
- **Thanh tiến độ 2 tầng chính xác & ETA trực tiếp (`apps/server/src/jobs.rs`, `InspectorAndPreview.tsx`, `App.tsx`):**
  - Quét trước tổng dung lượng và tổng số tệp nguồn (`scanning`, có thể hủy tức thì) để hiển thị chính xác `0.0% – 100.0%`, `Đã lên Telegram / Tổng GiB`, số mảnh `X / ~Y`, tốc độ mạng thực và **ETA (thời gian còn lại)**.
  - Tách biệt telemetry nén RAM (producer) và tải lên Telegram (consumer) — không còn bị ghi đè phase hay treo ở `15%`. Hiển thị riêng thanh tiến độ mảnh hiện tại (`Đang đẩy Mảnh #13: 842 MiB / 1.86 GiB · 44%`) và dòng tệp đang nén vào RAM.
  - Chặn chạy trùng 2 tác vụ backup giống nhau cùng lúc (tránh tốn gấp đôi RAM Ping-Pong).
- **Tạm dừng & Tiếp tục bất cứ lúc nào — kể cả với mã hóa đầu cuối AES-256-GCM (`core-archive`, `core-catalog`, `routes.rs`):**
  - Lưu sẵn `encryption_meta` (`salt` + `nonce_prefix`) và `passphrase_verifier` vào `checkpoints.json` ngay trước khi tải mảnh #1. Khi tiếp tục sau khi tạm dừng / đóng app / khởi động lại máy, mật khẩu được xác thực tức thì và tái tạo đúng khóa + luồng nonce gốc.
  - Thêm API `GET /api/checkpoints`, `POST /api/checkpoints/{job_key}/resume`, `DELETE /api/checkpoints/{job_key}` và khu vực **Bản sao lưu đang tạm dừng** với nút **Tiếp tục** 1 chạm ngay trong tab **Truyền tải**.
  - Chế độ **Tải tệp / thư mục không nén** cũng tự động bỏ qua các tệp đã tồn tại cùng tên & dung lượng khi chạy lại.
- **Tổng quan bộ nhớ chuyên sâu (`StorageOverviewView.tsx`, `GET /api/storage/overview`):**
  - Kết hợp `StorageCard` + `StorageBar` đa màu (Ảnh, Video, Âm thanh, Tài liệu, Bản sao lưu ZIP64, Khác) + `StorageLegend` của **Mahmud0808/TeleDrive** với bảng thống kê đa kho, tỉ lệ tiết kiệm nén Smart Codec, dung lượng đang tải trong checkpoint, thùng rác, Top 6 tệp lớn nhất và dung lượng ổ đĩa Windows của **senapati484/teledrive**.
  - Nâng cấp thẻ **Bộ nhớ** ở thanh bên trái hiển thị dung lượng thực (kèm thanh đa màu + dung lượng checkpoint đang chạy) và bấm để mở thẳng màn hình **Tổng quan bộ nhớ**.

---

## [v0.2.0] - 2026-12-14 — Tải không nén, Tương thích 2 chiều TeleDrive & Tùy biến Material 3 chuyên sâu

### Tính năng mới
- **Tải tệp / thư mục không nén (`POST /api/jobs/upload-direct`):**
  - Tải thẳng từng tệp hoặc toàn bộ cây thư mục từ máy tính lên Telegram **không nén ZIP** (stream trực tiếp từng khối 512 KiB từ ổ đĩa, tính SHA-256 on-the-fly, tự động chia nhiều mảnh nếu file > 1,900 MiB).
  - Nâng cấp `FolderBrowserModal` hỗ trợ chọn nhiều tệp + thư mục cùng lúc (`mode="multi"`) và thêm `DirectUploadModal`.
- **Tương thích 2 chiều với cả `Mahmud0808/TeleDrive` & `senapati484/teledrive` (`crates/core-telegram/src/interop.rs`):**
  - Tự động ghi caption chuẩn `td1:{...}` (v1 & v2 multi-part) của **Mahmud0808/TeleDrive** trên từng tin nhắn media.
  - Tự động xuất & ghim chỉ mục nén `teledrive_index gz:<base64(gzip(json))>` (chuẩn v3, tự chia nhiều mảnh < 3,850 ký tự) của **senapati484/teledrive**.
  - Thêm nút **Quét & đồng bộ TeleDrive** (`POST /api/vaults/{vault_id}/sync/scan`) để quét ngược toàn bộ tệp/thư mục đã upload từ 2 app TeleDrive kia hoặc tệp Telegram thô vào cây thư mục StreamVault.
- **Cài đặt tổng quan chuyên sâu & Theme Engine (`apps/server/src/settings.rs`, `apps/web/src/themeEngine.ts`, `SettingsView.tsx`):**
  - Lưu bền vững vào `%APPDATA%\StreamVault\settings.json` qua `GET/PATCH /api/settings`.
  - **9 nhóm cài đặt Material 3 Expressive:** Tài khoản & Đồng bộ, Sao lưu & Tải lên, Bộ nhớ & Dọn dẹp, Giao diện, Phát media, Thông báo, Bảo mật (khóa ứng dụng bằng mã PIN SHA-256 có muối), Nâng cao (worker, retry, interop toggles, proxy), Giới thiệu.
  - **Tùy biến giao diện sâu:** 12 App Icons, 10 màu chủ đề Material 3, 4 phong cách màu (*Vibrant, Tonal, Expressive, Monochrome*), 4 chế độ nền (*System, Light, Dark, AMOLED*), **Liquid Glass**, **Bố cục thu gọn**, tùy chỉnh số cột Grid.

### Sửa lỗi
- **Sửa triệt để lỗi `rpc error 400: CHANNEL_INVALID caused by messages.sendMedia` khi upload vào Private Channel:** Serialize `access_hash` 64-bit dạng chuỗi không mất độ chính xác (`opt_i64_str`) và tự chữa lành peer cũ (`resolve_and_heal_vault_peer`).
- **Sửa triệt để lỗi tác vụ kẹt `Initializing Ping-Pong RAM pipeline...` không bấm Hủy được:** Loại bỏ zombie job, gắn `tokio::select!` + `cancel_notify` ngắt RPC trong < 10 ms, fast-fail lỗi 400 vĩnh viễn và thêm nút **Dọn**.

---

## [v0.1.5] - 2026-12-13 — Nâng cấp Wizard đăng nhập Telegram 4 bước

### Thay đổi
- Xây dựng lại toàn bộ luồng đăng nhập Telegram thành **Wizard 4 bước**: xác thực `api_id`/`api_hash` trực tiếp + `ApiGuideDialog` → quét QR kèm nút mở nhanh `tg://login` / đăng nhập số điện thoại → nhập OTP 5 ô tự nhảy + đếm ngược gửi lại mã → 2FA & chọn kho kênh mặc định.

---

## [v0.1.2] - 2026-12-13 — Native Windows Client & Giao diện Google Drive / TeleDrive

### Tính năng mới
- **Native Windows Desktop Client (`apps/desktop` → `StreamVault.exe`):** Ứng dụng Win32 độc lập dùng `tao` + `wry` (Edge WebView2), tiêu đề Windows 11 dark mode, không hiện cửa sổ CMD, nhúng sẵn server Axum và React 19 SPA (`rust-embed`).
- Thiết kế lại toàn bộ giao diện React 19 theo phong cách **Google Drive / TeleDrive** (Light, Dark, AMOLED), hỗ trợ kéo-thả, chuột phải tại vị trí con trỏ và xem trước ảnh/video HTTP 206 Range.

---

## [v0.1.0] - 2026-12-13 — Lõi Streaming ZIP64 Zero-Disk & MTProto Pure Rust

### Tính năng mới
- **`crates/core-archive`:** Bộ đóng gói **Streaming ZIP64** một chiều (không `Seek`), bảo toàn 100% metadata Windows NTFS (`0x000A`, 100 ns, thuộc tính ẩn/hệ thống, thư mục rỗng, đường dẫn dài `\\?\`), bộ đệm RAM **Ping-Pong 2 buffer** (0 MB ổ tạm), Smart Codec, mã hóa **AES-256-GCM E2EE**, và `SegmentedReader`.
- **`crates/core-catalog`:** Cây ổ đĩa ảo đa kho, tìm kiếm tiếng Việt không dấu (tìm sâu vào bên trong ZIP64) và checkpoint nối tiếp.
- **`crates/core-telegram`:** Động cơ MTProto 2.0 100% Pure Rust (`grammers-client 0.12`, không cần SQLite/C++ Build Tools), upload song song 512 KiB với xử lý `FLOOD_WAIT` tự động.
- **`apps/cli` & `apps/server`:** Công cụ dòng lệnh `streamvault-cli.exe` và máy chủ REST/SSE cục bộ.
