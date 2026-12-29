#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, ResizeDirection, WindowBuilder};
use wry::{DragDropEvent, WebContext, WebViewBuilder};

#[derive(Debug)]
enum DesktopEvent {
    DragDrop(DragDropEvent),
    Mica(bool),
    AppIcon { small: Vec<u8>, big: Vec<u8> },
    WinAction(String),
    WinResize(String),
}

#[derive(Serialize)]
struct DroppedPathInfo {
    path: String,
    name: String,
    is_dir: bool,
    size: u64,
}

fn inspect_dropped_paths(paths: &[PathBuf]) -> String {
    let items: Vec<DroppedPathInfo> = paths
        .iter()
        .map(|p| {
            let meta = std::fs::metadata(p)
                .or_else(|_| std::fs::symlink_metadata(p))
                .ok();
            let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
            let size = meta
                .as_ref()
                .filter(|m| m.is_file())
                .map(|m| m.len())
                .unwrap_or(0);
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .map(ToString::to_string)
                .unwrap_or_else(|| p.to_string_lossy().into_owned());
            DroppedPathInfo {
                path: p.to_string_lossy().into_owned(),
                name,
                is_dir,
                size,
            }
        })
        .collect();
    serde_json::to_string(&items)
        .unwrap_or_else(|_| "[]".into())
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("StreamVault");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".streamvault");
    }
    PathBuf::from(".streamvault")
}

/// Generate a crisp `size x size` RGBA rounded Aurora-Blue icon with a white paper-plane emblem
/// for the native Windows titlebar (`ICON_SMALL`) and taskbar (`ICON_BIG`).
fn build_app_icon_sized(size: usize) -> Option<Icon> {
    let mut rgba = vec![0u8; size * size * 4];
    let s = size as f32;
    let scale = s / 32.0;
    let radius = 7.0 * scale;
    let half = s * 0.5;
    let box_half = 15.0 * scale;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            let cx = (fx - half).abs() - (box_half - radius);
            let cy = (fy - half).abs() - (box_half - radius);
            let outside =
                (cx.max(0.0).powi(2) + cy.max(0.0).powi(2)).sqrt() + cx.max(cy).min(0.0) - radius;

            if outside <= 0.5 {
                let alpha = ((0.5 - outside).clamp(0.0, 1.0) * 255.0) as u8;
                let idx = (y * size + x) * 4;
                let nx = fx / scale;
                let ny = fy / scale;

                let in_plane = is_in_triangle(nx, ny, (24.0, 9.0), (7.5, 16.0), (19.5, 22.5))
                    && !is_in_triangle(nx, ny, (22.0, 11.2), (12.0, 17.5), (14.2, 19.6));

                if in_plane {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 255;
                    rgba[idx + 2] = 255;
                    rgba[idx + 3] = alpha;
                } else {
                    // Subtle Aurora-Blue gradient (#1D4ED8 -> #0EA5E9)
                    let t = ((fx + fy) / (2.0 * s)).clamp(0.0, 1.0);
                    rgba[idx] = (0x1D as f32 + (0x0E as f32 - 0x1D as f32) * t) as u8;
                    rgba[idx + 1] = (0x4E as f32 + (0xA5 as f32 - 0x4E as f32) * t) as u8;
                    rgba[idx + 2] = (0xD8 as f32 + (0xE9 as f32 - 0xD8 as f32) * t) as u8;
                    rgba[idx + 3] = alpha;
                }
            }
        }
    }

    Icon::from_rgba(rgba, size as u32, size as u32).ok()
}

fn is_in_triangle(
    px: f32,
    py: f32,
    (ax, ay): (f32, f32),
    (bx, by): (f32, f32),
    (cx, cy): (f32, f32),
) -> bool {
    let d1 = (px - bx) * (ay - by) - (ax - bx) * (py - by);
    let d2 = (px - cx) * (by - cy) - (bx - cx) * (py - cy);
    let d3 = (px - ax) * (cy - ay) - (cx - ax) * (py - ay);
    let has_neg = (d1 < 0.0) || (d2 < 0.0) || (d3 < 0.0);
    let has_pos = (d1 > 0.0) || (d2 > 0.0) || (d3 > 0.0);
    !(has_neg && has_pos)
}

#[cfg(windows)]
fn apply_windows_mica(window: &tao::window::Window, enabled: bool) {
    use std::ffi::c_void;
    use tao::platform::windows::WindowExtWindows;

    #[link(name = "dwmapi", kind = "raw-dylib")]
    extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: isize,
            dw_attribute: u32,
            pv_attribute: *const c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct AccentPolicy {
        accent_state: u32,
        accent_flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }

    #[repr(C)]
    struct WindowCompositionAttributeData {
        attribute: u32,
        data: *mut c_void,
        size: usize,
    }

    const ACCENT_DISABLED: u32 = 0;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;
    const WCA_ACCENT_POLICY: u32 = 19;

    fn set_accent(window: &tao::window::Window, enabled: bool) {
        let policy = AccentPolicy {
            accent_state: if enabled {
                ACCENT_ENABLE_ACRYLICBLURBEHIND
            } else {
                ACCENT_DISABLED
            },
            accent_flags: 0,
            // On Windows 10 21H2, ACCENT_ENABLE_ACRYLICBLURBEHIND disables blur entirely
            // when gradient_color alpha is 0x00 (rendering a clear transparent window).
            // Use 0xAABBGGRR dark frosted tint (a=120) matching ExplorerBlurMica's config.
            gradient_color: if enabled { 0x78000000 } else { 0x00000000 },
            animation_id: 0,
        };
        let mut data = WindowCompositionAttributeData {
            attribute: WCA_ACCENT_POLICY,
            data: &policy as *const AccentPolicy as *mut c_void,
            size: std::mem::size_of::<AccentPolicy>(),
        };
        #[link(name = "user32", kind = "raw-dylib")]
        extern "system" {
            fn SetWindowCompositionAttribute(
                hwnd: isize,
                data: *mut WindowCompositionAttributeData,
            ) -> i32;
        }
        unsafe {
            let _ = SetWindowCompositionAttribute(window.hwnd(), &mut data);
        }
    }

    let value: i32 = if enabled { 2 } else { 1 };
    let caption: u32 = if enabled { 0xFFFFFFFE } else { 0xFFFFFFFF };
    unsafe {
        let _ = DwmSetWindowAttribute(
            window.hwnd(),
            35,
            (&caption as *const u32).cast::<c_void>(),
            std::mem::size_of::<u32>() as u32,
        );
    }
    let ok = unsafe {
        let result = DwmSetWindowAttribute(
            window.hwnd(),
            38,
            (&value as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
        result >= 0
    };
    if !ok {
        // Windows 10 does not expose DWMWA_SYSTEMBACKDROP_TYPE. Acrylic blur
        // produces the same soft blurred desktop backdrop in app windows.
        set_accent(window, enabled);
    }
}
#[cfg(not(windows))]
fn apply_windows_mica(_window: &tao::window::Window, _enabled: bool) {}

#[cfg(windows)]
mod win_frame {
    use std::sync::atomic::{AtomicIsize, Ordering};
    use tao::platform::windows::WindowExtWindows;

    static PREV_WNDPROC: AtomicIsize = AtomicIsize::new(0);

    const GWLP_WNDPROC: i32 = -4;
    const WM_NCCALCSIZE: u32 = 0x0083;
    const WM_NCPAINT: u32 = 0x0085;
    const WM_NCACTIVATE: u32 = 0x0086;
    const WM_SYSCOMMAND: u32 = 0x0112;
    const SC_RESTORE: u32 = 0xF120;
    const SC_MAXIMIZE: u32 = 0xF030;
    const SM_CXSIZEFRAME: i32 = 32;
    const SM_CYSIZEFRAME: i32 = 33;
    const SM_CXPADDEDBORDER: i32 = 92;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    const TPM_LEFTALIGN: u32 = 0x0000;
    const TPM_TOPALIGN: u32 = 0x0000;
    const TPM_RETURNCMD: u32 = 0x0100;
    const MF_BYCOMMAND: u32 = 0x0000;
    const MF_ENABLED: u32 = 0x0000;
    const MF_GRAYED: u32 = 0x0001;

    #[repr(C)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct NcCalcSizeParams {
        rgrc: [Rect; 3],
        lppos: isize,
    }

    #[repr(C)]
    struct Margins {
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    }

    type WndProc = Option<unsafe extern "system" fn(isize, u32, usize, isize) -> isize>;

    #[link(name = "user32", kind = "raw-dylib")]
    extern "system" {
        fn SetWindowLongPtrW(hwnd: isize, index: i32, new_long: isize) -> isize;
        fn CallWindowProcW(
            prev: WndProc,
            hwnd: isize,
            msg: u32,
            wparam: usize,
            lparam: isize,
        ) -> isize;
        fn IsZoomed(hwnd: isize) -> i32;
        fn GetDpiForWindow(hwnd: isize) -> u32;
        fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
        fn SetWindowPos(
            hwnd: isize,
            insert_after: isize,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn GetSystemMenu(hwnd: isize, revert: i32) -> isize;
        fn EnableMenuItem(menu: isize, item: u32, enable: u32) -> i32;
        fn GetCursorPos(pt: *mut Point) -> i32;
        fn TrackPopupMenu(
            menu: isize,
            flags: u32,
            x: i32,
            y: i32,
            reserved: i32,
            hwnd: isize,
            rect: *const Rect,
        ) -> i32;
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    #[link(name = "dwmapi", kind = "raw-dylib")]
    extern "system" {
        fn DwmExtendFrameIntoClientArea(hwnd: isize, margins: *const Margins) -> i32;
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        match msg {
            WM_NCCALCSIZE if wparam != 0 => {
                // Remove the native solid Win10 caption bar and side frame overhang so
                // the WebView + Acrylic backdrop fill the window edge-to-edge while
                // keeping native WS_THICKFRAME snap, shadow, and animations intact.
                if IsZoomed(hwnd) != 0 {
                    let params = lparam as *mut NcCalcSizeParams;
                    let dpi = match GetDpiForWindow(hwnd) {
                        0 => 96,
                        d => d,
                    };
                    let pad = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                    let fx = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + pad;
                    let fy = GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + pad;
                    let r = &mut (*params).rgrc[0];
                    r.left += fx;
                    r.top += fy;
                    r.right -= fx;
                    r.bottom -= fy;
                }
                return 0;
            }
            WM_NCPAINT => return 0,
            WM_NCACTIVATE => return 1,
            _ => {}
        }
        let prev_raw = PREV_WNDPROC.load(Ordering::Relaxed);
        if prev_raw != 0 {
            let prev: WndProc = Some(std::mem::transmute(prev_raw));
            CallWindowProcW(prev, hwnd, msg, wparam, lparam)
        } else {
            0
        }
    }

    pub fn install(window: &tao::window::Window) {
        let hwnd = window.hwnd();
        unsafe {
            let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, subclass_proc as *const () as isize);
            if prev != 0 {
                PREV_WNDPROC.store(prev, Ordering::Relaxed);
            }
            // Keep a 1px top DWM frame margin so Windows still draws the native drop shadow.
            let margins = Margins {
                left: 0,
                right: 0,
                top: 1,
                bottom: 0,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            let _ = SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
    }

    pub fn is_maximized(window: &tao::window::Window) -> bool {
        unsafe { IsZoomed(window.hwnd()) != 0 }
    }

    pub fn show_system_menu(window: &tao::window::Window) {
        let hwnd = window.hwnd();
        unsafe {
            let menu = GetSystemMenu(hwnd, 0);
            if menu == 0 {
                return;
            }
            let maxed = IsZoomed(hwnd) != 0;
            EnableMenuItem(
                menu,
                SC_RESTORE,
                MF_BYCOMMAND | if maxed { MF_ENABLED } else { MF_GRAYED },
            );
            EnableMenuItem(
                menu,
                SC_MAXIMIZE,
                MF_BYCOMMAND | if maxed { MF_GRAYED } else { MF_ENABLED },
            );
            let mut pt = Point { x: 0, y: 0 };
            if GetCursorPos(&mut pt) != 0 {
                let cmd = TrackPopupMenu(
                    menu,
                    TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RETURNCMD,
                    pt.x,
                    pt.y,
                    0,
                    hwnd,
                    std::ptr::null(),
                );
                if cmd > 0 {
                    let _ = PostMessageW(hwnd, WM_SYSCOMMAND, cmd as usize, 0);
                }
            }
        }
    }
}

fn emit_win_state(window: &tao::window::Window, webview: &wry::WebView) {
    #[cfg(windows)]
    let maximized = win_frame::is_maximized(window);
    #[cfg(not(windows))]
    let maximized = window.is_maximized();
    let js = format!(
        "window.dispatchEvent(new CustomEvent('sv-win-state', {{ detail: {{ maximized: {maximized} }} }}));"
    );
    let _ = webview.evaluate_script(&js);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    {
        // Work around blank/corrupt WebKitGTK surfaces on Wayland & NVIDIA setups
        // unless the user explicitly configured the renderer themselves.
        if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
            let is_wayland = std::env::var("XDG_SESSION_TYPE")
                .map(|v| v.eq_ignore_ascii_case("wayland"))
                .unwrap_or(false);
            let has_nvidia = std::path::Path::new("/dev/nvidia0").exists();
            if is_wayland || has_nvidia {
                std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
            }
        }
    }

    let data_dir = default_data_dir();
    let webview_data_dir = data_dir.join("webview2");
    std::fs::create_dir_all(&webview_data_dir)?;

    // Boot embedded Axum backend + MTProto + Catalog on a dedicated Tokio thread (ephemeral local port).
    let (addr_tx, addr_rx) = mpsc::channel::<Result<String, String>>();
    let server_data_dir = data_dir.clone();
    thread::Builder::new()
        .name("streamvault-backend".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    let _ = addr_tx.send(Err(e.to_string()));
                    return;
                }
            };
            rt.block_on(async move {
                match streamvault_server::bind_server_with_token(server_data_dir, "127.0.0.1", 0)
                    .await
                {
                    Ok((addr, token, handle)) => {
                        let _ = addr_tx.send(Ok(format!("http://{addr}/?sv_token={token}")));
                        let _ = handle.await;
                    }
                    Err(e) => {
                        let _ = addr_tx.send(Err(e.to_string()));
                    }
                }
            });
        })?;

    let url = addr_rx
        .recv()
        .map_err(|_| "StreamVault backend thread exited early")??;

    // Create native desktop window + embedded WebView (Win32 WebView2 / Linux WebKitGTK)
    let event_loop = EventLoopBuilder::<DesktopEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let is_windows = cfg!(windows);
    let mut builder = WindowBuilder::new()
        .with_title("StreamVault")
        .with_inner_size(LogicalSize::new(1340.0, 860.0))
        .with_min_inner_size(LogicalSize::new(920.0, 600.0))
        .with_transparent(is_windows);
    if let Some(icon) = build_app_icon_sized(32) {
        builder = builder.with_window_icon(Some(icon));
    }
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowBuilderExtWindows;
        if let Some(big_icon) = build_app_icon_sized(64) {
            builder = builder.with_taskbar_icon(Some(big_icon));
        }
        // Disable the legacy DWM blur-behind/redirection surface. On Windows 10 21H2
        // with MicaForEveryone, tao's DwmEnableBlurBehindWindow surface is created once
        // at the initial window size and never refreshed on maximize, leaving a stale
        // white rectangle at the pre-maximize dimensions behind the WebView DOM.
        builder = builder.with_no_redirection_bitmap(true);
    }
    let window = builder.build(&event_loop)?;
    #[cfg(windows)]
    win_frame::install(&window);

    let mut web_context = WebContext::new(Some(webview_data_dir));
    let proxy_ipc = proxy.clone();
    let init_script = if cfg!(windows) {
        "window.__STREAMVAULT_DESKTOP__ = true; window.__STREAMVAULT_PLATFORM__ = 'windows'; window.__STREAMVAULT_CUSTOM_TITLEBAR__ = true; window.__svSetMica = (enabled) => window.ipc.postMessage(JSON.stringify({ kind: 'mica', enabled })); window.__svSetNativeIcon = ({ small, big }) => window.ipc.postMessage(JSON.stringify({ kind: 'appIcon', small, big })); window.__svWinAction = (action) => window.ipc.postMessage(JSON.stringify({ kind: 'winAction', action })); window.__svWinResize = (dir) => window.ipc.postMessage(JSON.stringify({ kind: 'winResize', dir }));"
    } else if cfg!(target_os = "macos") {
        "window.__STREAMVAULT_DESKTOP__ = true; window.__STREAMVAULT_PLATFORM__ = 'macos'; window.__STREAMVAULT_CUSTOM_TITLEBAR__ = false; window.__svSetNativeIcon = ({ small, big }) => window.ipc.postMessage(JSON.stringify({ kind: 'appIcon', small, big }));"
    } else {
        "window.__STREAMVAULT_DESKTOP__ = true; window.__STREAMVAULT_PLATFORM__ = 'linux'; window.__STREAMVAULT_CUSTOM_TITLEBAR__ = false; window.__svSetNativeIcon = ({ small, big }) => window.ipc.postMessage(JSON.stringify({ kind: 'appIcon', small, big }));"
    };
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&url)
        .with_devtools(cfg!(debug_assertions))
        .with_transparent(is_windows)
        .with_initialization_script(init_script)
        .with_ipc_handler(move |msg| {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(msg.body()) {
                if v["kind"] == "mica" {
                    let _ = proxy_ipc
                        .send_event(DesktopEvent::Mica(v["enabled"].as_bool().unwrap_or(false)));
                } else if v["kind"] == "winAction" {
                    if let Some(action) = v["action"].as_str() {
                        let _ = proxy_ipc.send_event(DesktopEvent::WinAction(action.to_string()));
                    }
                } else if v["kind"] == "winResize" {
                    if let Some(dir) = v["dir"].as_str() {
                        let _ = proxy_ipc.send_event(DesktopEvent::WinResize(dir.to_string()));
                    }
                } else if v["kind"] == "appIcon" {
                    if let (Some(small), Some(big)) = (
                        v["small"].as_str().and_then(|s| {
                            base64::Engine::decode(&base64::engine::general_purpose::STANDARD, s)
                                .ok()
                        }),
                        v["big"].as_str().and_then(|s| {
                            base64::Engine::decode(&base64::engine::general_purpose::STANDARD, s)
                                .ok()
                        }),
                    ) {
                        if small.len() == 32 * 32 * 4 && big.len() == 64 * 64 * 4 {
                            let _ = proxy_ipc.send_event(DesktopEvent::AppIcon { small, big });
                        }
                    }
                }
            }
        })
        .with_drag_drop_handler(move |evt| {
            let _ = proxy.send_event(DesktopEvent::DragDrop(evt));
            true
        })
        .build(&window)?;

    let mut last_over_emit = Instant::now();
    let mut mica_enabled = false;
    let mut last_maximized: Option<bool> = None;
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
            }
            Event::UserEvent(DesktopEvent::Mica(enabled)) => {
                if mica_enabled != enabled {
                    mica_enabled = enabled;
                    apply_windows_mica(&window, enabled);
                }
            }
            Event::UserEvent(DesktopEvent::WinAction(action)) => match action.as_str() {
                "minimize" => window.set_minimized(true),
                "toggleMaximize" => {
                    #[cfg(windows)]
                    let maxed = win_frame::is_maximized(&window);
                    #[cfg(not(windows))]
                    let maxed = window.is_maximized();
                    let next = !maxed;
                    window.set_maximized(next);
                    last_maximized = Some(next);
                    emit_win_state(&window, &webview);
                }
                "close" => {
                    *control_flow = ControlFlow::Exit;
                }
                "drag" => {
                    let _ = window.drag_window();
                }
                "systemMenu" => {
                    #[cfg(windows)]
                    win_frame::show_system_menu(&window);
                }
                "sync" => {
                    #[cfg(windows)]
                    let maxed = win_frame::is_maximized(&window);
                    #[cfg(not(windows))]
                    let maxed = window.is_maximized();
                    last_maximized = Some(maxed);
                    emit_win_state(&window, &webview);
                }
                _ => {}
            },
            Event::UserEvent(DesktopEvent::WinResize(dir)) => {
                let resize_dir = match dir.as_str() {
                    "n" => Some(ResizeDirection::North),
                    "s" => Some(ResizeDirection::South),
                    "e" => Some(ResizeDirection::East),
                    "w" => Some(ResizeDirection::West),
                    "ne" => Some(ResizeDirection::NorthEast),
                    "nw" => Some(ResizeDirection::NorthWest),
                    "se" => Some(ResizeDirection::SouthEast),
                    "sw" => Some(ResizeDirection::SouthWest),
                    _ => None,
                };
                if let Some(d) = resize_dir {
                    let _ = window.drag_resize_window(d);
                }
            }
            Event::UserEvent(DesktopEvent::AppIcon { small, big }) => {
                if let Ok(icon) = Icon::from_rgba(small, 32, 32) {
                    window.set_window_icon(Some(icon));
                }
                #[cfg(windows)]
                {
                    use tao::platform::windows::WindowExtWindows;
                    if let Ok(icon) = Icon::from_rgba(big, 64, 64) {
                        window.set_taskbar_icon(Some(icon));
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(true),
                ..
            } => {
                if mica_enabled {
                    apply_windows_mica(&window, true);
                }
            }
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => {
                #[cfg(windows)]
                let maxed = win_frame::is_maximized(&window);
                #[cfg(not(windows))]
                let maxed = window.is_maximized();
                // Avoid calling SetWindowCompositionAttribute / evaluate_script on every
                // drag-resize pixel tick — only react when the maximized state flips.
                if last_maximized != Some(maxed) {
                    last_maximized = Some(maxed);
                    emit_win_state(&window, &webview);
                    if mica_enabled {
                        apply_windows_mica(&window, true);
                    }
                }
            }
            Event::UserEvent(DesktopEvent::DragDrop(drop_evt)) => match drop_evt {
                DragDropEvent::Enter { paths, .. } => {
                    let items_json = inspect_dropped_paths(&paths);
                    let js = format!(
                        "window.dispatchEvent(new CustomEvent('sv-os-drag-enter', {{ detail: {{ items: {items_json} }} }}));"
                    );
                    let _ = webview.evaluate_script(&js);
                }
                DragDropEvent::Over { .. } => {
                    if last_over_emit.elapsed().as_millis() >= 60 {
                        last_over_emit = Instant::now();
                        let _ = webview.evaluate_script(
                            "window.dispatchEvent(new CustomEvent('sv-os-drag-over'));",
                        );
                    }
                }
                DragDropEvent::Leave => {
                    let _ = webview.evaluate_script(
                        "window.dispatchEvent(new CustomEvent('sv-os-drag-leave'));",
                    );
                }
                DragDropEvent::Drop { paths, .. } => {
                    window.set_focus();
                    let items_json = inspect_dropped_paths(&paths);
                    let js = format!(
                        "window.dispatchEvent(new CustomEvent('sv-os-drop', {{ detail: {{ items: {items_json} }} }}));"
                    );
                    let _ = webview.evaluate_script(&js);
                }
                _ => {}
            },
            _ => {}
        }
    });
}
