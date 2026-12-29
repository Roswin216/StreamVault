# Nhật ký phát triển (Changelog)

🌐 **Ngôn ngữ:** [English](./CHANGELOG.md) · **Tiếng Việt**

Tất cả các mốc phát triển quan trọng của **StreamVault** được ghi nhận theo trình tự thời gian để người dùng và cộng đồng GitHub theo dõi toàn bộ quá trình tiến hóa của ứng dụng.

---

## [v1.1.0] - 2026-12-29 — Hỗ trợ Linux x64, dọn mảnh rác Telegram, tối ưu Mica/độ mượt & tăng cường bảo mật

> **Lưu ý:** Gộp toàn bộ thay đổi từ `v1.0.6` và `v1.0.7` (được thay thế bằng `v1.1.0`) và bổ sung bản dựng **Linux x64** chính thức.

### Tính năng mới
- **Hỗ trợ Linux x64 native & đóng gói phát hành (`apps/desktop`, `crates/core-archive`, `crates/core-telegram`, `apps/server`, `packaging/linux/`, `.github/workflows/`)**:
  - Tự động build và phát hành gói `StreamVault-v1.1.0-linux-x64.tar.gz` (GUI GTK 3 + WebKit2GTK 4.1, `streamvault-cli`, `streamvault.desktop`, `streamvault.svg` và `install.sh`) song song với bản Windows x64 qua GitHub Actions (`ubuntu-22.04`, glibc 2.35+).
  - Dùng thanh tiêu đề native trên Linux/macOS (`__STREAMVAULT_CUSTOM_TITLEBAR__ = false`, bề mặt WebKitGTK đặc) và tự khóa/ẩn ghi chú Mica chỉ dành cho Windows.
  - Khôi phục cả quyền tệp Unix (`unix_mode`, loại bỏ bit setuid/setgid `0o6000` và bỏ qua mode `0000` lỗi) lẫn thời gian chỉnh sửa (`mtime`) khi giải nén (`core-archive/src/ntfs.rs`).
  - Liệt kê phân vùng thực tế, dung lượng trống và `Home` trên Linux qua `df -B1 -P` (`apps/server/src/fs_browse.rs`), kèm gợi ý rõ ràng khi gặp lỗi `PermissionDenied`.
  - Kiểm tra trước quyền đọc thư mục nguồn và quyền ghi thư mục khôi phục trước khi chạy tác vụ (tránh tạo bản sao lưu rỗng hoặc lỗi `EACCES` giữa chừng) và báo số thư mục con bị bỏ qua do thiếu quyền khi quét.
  - Thiết lập quyền `0o600` kèm `fsync` thư mục cha trên Unix cho `telegram_session.json`, `telegram_config.json`, `catalog.json`, `checkpoints.json`, `entries/*.json.gz` và `settings.json` để đảm bảo an toàn khi mất điện/crash trên ext4/btrfs/XFS.
  - Chuẩn hóa dấu `/` cuối đường dẫn trong `job_key` checkpoint, bỏ qua symlink/tệp đặc biệt khi tải trực tiếp, tự bật `WEBKIT_DISABLE_DMABUF_RENDERER=1` trên Wayland/NVIDIA (nếu chưa cấu hình) để tránh trắng màn hình WebKitGTK, và fallback sang `gio open` khi thiếu `xdg-open`.
- **Quét & dọn mảnh dở trên Telegram (`core-telegram`, `apps/server/src/routes.rs`, `StorageOverviewView.tsx`)**: Thêm `POST /api/vaults/{vault_id}/orphans/scan` và `POST /api/vaults/{vault_id}/orphans/delete` để tìm và xóa các tin nhắn mảnh/manifest nội bộ StreamVault (`[StreamVault]`, `[StreamVault Manifest]`, `[SV-E2EE-V1] seg:`, `[SV-E2EE-V1] file`) còn sót lại từ các lần upload lỗi. Không bao giờ đụng tới ảnh/video thường, caption `td1:` (TeleDrive), index Senapati hay catalog snapshot.
- **Bảo vệ 2 lớp & khóa theo tác vụ đang chạy**: Mọi mảnh thuộc node trong catalog (kể cả Thùng rác), `pinned_catalog_msg_id` hoặc checkpoint đang lưu đều bị khóa checkbox ở UI và loại bỏ phía server. Server cũng trả `409 Conflict` nếu kho đó đang có tác vụ backup/upload chạy dở.
- **Xóa checkpoint kèm tùy chọn dọn mảnh trên Telegram (`App.tsx`, `routes.rs`)**: Khi bấm xóa checkpoint tạm dừng, có thể chọn **Chỉ xóa trên máy** hoặc **Xóa cả N mảnh TG** (`DELETE /api/checkpoints/{job_key}?delete_remote=true`) với cùng cơ chế bảo vệ các `msg_id` còn tham chiếu trong catalog.
- **Thanh tiêu đề Windows liền mạch không viền đen (`apps/desktop` + `WindowTitlebar.tsx`)**: Thay thanh caption đen mặc định và viền lòi 2 bên trên Windows 10 bằng thanh tiêu đề `30px` dùng chung nền Acrylic/Mica, giữ nguyên Aero Snap, bóng đổ native, vùng làm việc maximize chuẩn, double-click phóng to/thu nhỏ, menu chuột phải hệ thống và vùng kéo resize 8 hướng.
- **Công tắc nền Mica độc lập**: Dùng `DWMWA_SYSTEMBACKDROP_TYPE` native trên Windows 11 và tự fallback sang `SetWindowCompositionAttribute` (`ACCENT_ENABLE_ACRYLICBLURBEHIND`) trên Windows 10.
- **Đồng bộ icon ứng dụng native**: Đổi App Icon trong Appearance sẽ cập nhật cả icon cửa sổ lẫn taskbar Windows qua IPC.
- **Kiểm tra cập nhật trong ứng dụng**: Tự động kiểm tra GitHub Releases khi mở app (ẩn lỗi mạng/rate-limit ở chế độ nền) và hỗ trợ kiểm tra thủ công kèm hộp thoại ghi chú phát hành.
- **Tài liệu bảo mật & cộng đồng**: Thêm `SECURITY.md` và `CONTRIBUTING.md`, cập nhật mô tả trung thực (`Lõi Pure Rust + Giao diện React 19 / TypeScript`), hướng dẫn lấy `api_id`/`api_hash` cho CLI, hướng dẫn kiểm tra `SHA256SUMS.txt`, lưu ý tương thích TeleDrive và `FLOOD_WAIT`.

### Cải tiến
- **Tách lớp nền Mica rõ ràng (`apps/web/src/index.css`, `App.tsx`)**: Giữ khung ngoài (titlebar, header, sidebar) đồng nhất trong suốt trên nền Acrylic/Mica native, đồng thời nâng vùng nội dung chính với lớp kính mờ tối hơn kèm viền hairline mảnh để phân vùng rõ ràng.
- **Giảm mật độ bo góc hợp desktop hơn**: Hạ thang bo góc (`3xl/2xl/xl/lg/md` xuống `12/10/8/6/4px`) trên thẻ/panel/nút sidebar và nút hành động, giữ nguyên thanh tìm kiếm dạng pill (`rounded-full`) và nút `+ Tạo mới` (`16px`).
- **Tối ưu độ mượt UI & desktop**: Gỡ pass `backdrop-filter: blur()` kép trên `.mica .sv-glass-bar`, ngừng gọi `SetWindowCompositionAttribute` và `evaluate_script` trên mỗi pixel khi kéo resize, cache IPC Mica/icon trong `themeEngine.ts`, chặn SSE tự bật lại drawer đang thu gọn, chuyển tra cứu `searchHits` sang `Map` (`useMemo`), và thu gọn `transition-all` sang `transition-[width]` / `transition-colors`.

### Bảo mật
- **Khóa mã PIN (`apps/server/src/settings.rs`)**: Nâng cấp từ SHA-256 salt tĩnh lên **PBKDF2-HMAC-SHA256** (`600,000` vòng, salt ngẫu nhiên 16 byte mỗi mã PIN, so sánh constant-time), tự nâng cấp hash cũ khi mở khóa thành công và khóa tạm theo cấp số nhân sau 5 lần nhập sai liên tiếp.
- **Mã hóa session Telegram (`crates/core-telegram/src/session.rs`)**: Trên Windows, bọc `telegram_session.json` qua **Windows DPAPI** (`CryptProtectData` / `CryptUnprotectData`, `SVDPAPI1:`) và tự chuyển đổi file JSON plaintext cũ. Trên Unix/Linux, giới hạn quyền `0o600`.
- **Bảo vệ Axum HTTP/SSE nội bộ (`apps/server`)**: Kiểm tra `Host` loopback, `Origin` / `Sec-Fetch-Site` và yêu cầu token phiên ngẫu nhiên mỗi lần mở app (cookie `HttpOnly; SameSite=Strict` cấp qua `?sv_token=` và xóa ngay khỏi thanh địa chỉ).
- **Chống ZIP Slip & tên thiết bị Windows (`crates/core-archive`)**: Chặn `..`, ký tự NUL, ký tự ổ đĩa / NTFS ADS (`:`), đường dẫn UNC, tên thiết bị Windows (`CON`, `PRN`, `AUX`, `NUL`, `COM1–9`, `LPT1–9`), symlink / reparse point kèm unit test đầy đủ.

### Sửa lỗi
- **Sửa lỗi cộng dồn Checkpoint khi resume (`apps/server/src/jobs.rs`, `core-catalog`, `core-telegram`)**: Theo dõi tiến độ theo từng chỉ số mảnh (`BTreeMap<u32, u64>`) và tự hủy các mảnh checkpoint cũ từ vị trí lệch SHA-256 trở đi — hết hẳn tình trạng hiển thị `65.8 GiB / 39.5 GiB · Seg 65/40` và sai tổng `In-progress` ở sidebar.
- **Sửa lỗi bấm Tạm dừng lại báo `failed` (`core-archive/src/pingpong.rs`, `lib.rs`, `jobs.rs`)**: Giữ nguyên `ArchiveError::Cancelled` xuyên qua kênh Ping-Pong thay vì bị gói thành `"I/O error: operation cancelled by user"`.
- **Tự sửa lỗi `FILE_PART_MISSING` (`crates/core-telegram/src/transfer.rs`)**: Khi `messages.sendMedia` trả về `FILE_PART_MISSING (value: N)`, tự tải bù mảnh 512 KiB bị thiếu trực tiếp từ RAM; nếu Telegram hết hạn phiên upload thì tự upload lại mảnh 1 lần với `file_id` mới.
- **Hiển thị `FLOOD_WAIT` của Telegram** trong tiến độ tải trực tiếp và đặt lại tốc độ cũ trong lúc chờ.
- **Blur Acrylic & mảng trắng trên Windows 10**: Xóa hẳn mảng trắng khi maximize bằng `with_no_redirection_bitmap(true)` và khôi phục tint tối `0x78000000` (trước đó `0x00000000` làm tắt hẳn blur).
- **Công tắc Liquid Glass**: Tạm khóa (`false`, `disabled`) kèm mô tả rõ ràng và con trỏ `not-allowed` trong lúc hoàn thiện nền Mica.
- **Kiểm tra tương thích ngược**: Bổ sung test xác nhận manifest cũ (`v0.1.0–v0.2.5`, PBKDF2 `100,000` vòng) và `CatalogSnapshot` cũ (chưa có `purged_*`, `access_hash` kiểu số nguyên) vẫn tải, giải mã và giải nén bình thường.
- **Ổn định build (`build.ps1`)**: Luôn build lại frontend trước khi đóng gói và chạy Cargo với `--locked`.

---

## [v0.2.5] - 2026-12-19 — Kéo thả nhiều thư mục native, E2EE Zero-Knowledge (`SVEF01`), Chống đồng bộ lại khi xóa & Tối ưu mạng/tốc độ

### Tính năng mới
- **Kéo thả nhiều thư mục / tệp trực tiếp từ Windows Explorer & kéo-thả nội bộ bằng con trỏ (`apps/desktop`, `core-archive`, `apps/server/src/jobs.rs`, `DropUploadModal.tsx`, `App.tsx`):**
  - Tích hợp native Win32 `with_drag_drop_handler` của `wry` (`CF_HDROP` + `IShellItemArray` hỗ trợ đường dẫn dài) trong `StreamVault.exe`, sửa triệt để lỗi `Failed to read the file` khi kéo thư mục từ Explorer thả vào ứng dụng.
  - Thêm hộp thoại **`DropUploadModal`**: chọn **Backup ZIP64 (nén RAM)** (tạo riêng từng bản ZIP64 xếp hàng nối tiếp, hoặc gộp chung 1 bản multi-source qua `pack_sources_to_sink`) hay **Tải trực tiếp (không nén)**, kèm chọn kho đích, mức RAM đệm, codec và mã hóa E2EE.
  - Xếp hàng tuần tự các tác vụ ZIP64 bằng semaphore (`queued`) để kéo thả 4+ thư mục lớn cùng lúc không bị nhân RAM Ping-Pong.
  - Thay HTML5 `draggable` (bị WebView2 vô hiệu hóa khi ghi đè `IDropTarget` trên Windows) bằng kéo-thả dựa trên Pointer Events (`data-sv-drop-target`) để sắp xếp tệp/thư mục vào thư mục, breadcrumb và thanh bên mượt mà.
  - Hỗ trợ phát hiện thư mục khi kéo thả ở chế độ trình duyệt (`webkitGetAsEntry().isDirectory`).
- **Tăng cường mã hóa đầu cuối Zero-Knowledge (`core-archive/src/crypto.rs`, `core-telegram/src/transfer.rs`, `interop.rs`):**
  - Nâng PBKDF2-HMAC-SHA256 lên `600,000` vòng (vẫn tương thích giải mã manifest cũ `100,000` vòng) và tự động xóa khóa trên RAM khi `Drop`.
  - Thêm định dạng **`SVEF01`** mã hóa stream theo khối 4 MiB AES-256-GCM (chống cắt xén bằng AAD `is_final`) cho chế độ tải trực tiếp, ẩn tên tệp thành `sv_*.bin`, không gửi caption rõ và loại bỏ tệp mã hóa/thùng rác khỏi `teledrive_index gz:`.
  - Thêm xác nhận mật khẩu, nút tạo khóa mạnh, màn hình khóa xem trước và hỏi mật khẩu khi tải xuống.
- **Proxy SOCKS5 / DNS / VPN & Kiểm tra kết nối trực tiếp (`apps/server/src/routes.rs`, `SettingsView.tsx`):**
  - Bật tính năng `proxy` trên `grammers-mtsender` (kèm `critical-section/std` khi build Windows GNU), kết nối thật `proxy_url`, cấu hình DNS (`System / Cloudflare / Google / Quad9 / Custom`), VPN/Tunnel và endpoint `POST /api/network/test`.
- **Tùy chọn RAM đệm & Tối ưu tốc độ truyền tải (`core-archive`, `core-telegram/src/transfer.rs`, `settings.rs`):**
  - Thêm preset RAM đệm (`16M–1024M` + nhập tay `8–1900 MiB`), mặc định Deflate mức `3`, bộ đệm I/O `512 KiB`, đọc ổ đĩa 1 lượt khi upload, gửi song song `SaveFilePart` (`<= 10 MiB`), tải xuống song song nhiều luồng và thanh chỉnh `1–16` luồng upload/download (mặc định `6`).

### Sửa lỗi
- **Xóa vĩnh viễn không bị đồng bộ lại khi quét kênh (`core-catalog`, `core-telegram`, `routes.rs`):**
  - Bổ sung danh sách tombstone (`purged_node_ids`, `purged_msg_ids`) lưu bền vững trong `catalog.json` & `CatalogSnapshot`, lọc sạch khi `scan_channel_interop` / `merge_snapshot_json`, và tự cập nhật/xóa snapshot ghim cũ trên Telegram sau khi xóa vĩnh viễn hoặc dọn thùng rác.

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
