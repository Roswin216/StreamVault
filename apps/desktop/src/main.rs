#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::{DragDropEvent, WebContext, WebViewBuilder};

#[derive(Debug)]
enum DesktopEvent {
    DragDrop(DragDropEvent),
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
            let outside = (cx.max(0.0).powi(2) + cy.max(0.0).powi(2)).sqrt()
                + cx.max(cy).min(0.0)
                - radius;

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

/// Enable Windows 11 / Windows 10 dark titlebar via DwmSetWindowAttribute.
#[cfg(windows)]
fn apply_windows_dark_titlebar(window: &tao::window::Window) {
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

    let hwnd = window.hwnd();
    let dark: i32 = 1;
    // DWMWA_USE_IMMERSIVE_DARK_MODE = 20 (Win11 & Win10 20H1+), fallback 19 (older Win10)
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            20,
            (&dark as *const i32).cast::<c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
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
                match streamvault_server::bind_server(server_data_dir, "127.0.0.1", 0).await {
                    Ok((addr, handle)) => {
                        let _ = addr_tx.send(Ok(format!("http://{addr}")));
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

    // Create native Win32 window + embedded WebView2
    let event_loop = EventLoopBuilder::<DesktopEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let mut builder = WindowBuilder::new()
        .with_title("StreamVault")
        .with_inner_size(LogicalSize::new(1340.0, 860.0))
        .with_min_inner_size(LogicalSize::new(920.0, 600.0));
    if let Some(icon) = build_app_icon_sized(32) {
        builder = builder.with_window_icon(Some(icon));
    }
    #[cfg(windows)]
    {
        use tao::platform::windows::WindowBuilderExtWindows;
        if let Some(big_icon) = build_app_icon_sized(64) {
            builder = builder.with_taskbar_icon(Some(big_icon));
        }
    }
    let window = builder.build(&event_loop)?;

    #[cfg(windows)]
    apply_windows_dark_titlebar(&window);

    let mut web_context = WebContext::new(Some(webview_data_dir));
    let webview = WebViewBuilder::new_with_web_context(&mut web_context)
        .with_url(&url)
        .with_devtools(cfg!(debug_assertions))
        .with_background_color((0x13, 0x13, 0x14, 0xFF))
        .with_initialization_script("window.__STREAMVAULT_DESKTOP__ = true;")
        .with_drag_drop_handler(move |evt| {
            let _ = proxy.send_event(DesktopEvent::DragDrop(evt));
            true
        })
        .build(&window)?;

    let mut last_over_emit = Instant::now();
    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control_flow = ControlFlow::Exit;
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
