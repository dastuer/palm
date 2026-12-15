//! Native Windows system tray icon, popup menu, and balloon notifications (pure Win32 `Shell_NotifyIconW`).
//!
//! Zero external GUI crates, zero C runtime dependencies, cross-compiles cleanly with mingw-w64.

use std::collections::HashSet;
use std::ffi::c_void;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW,
    GetWindowLongPtrW, HICON, ICONINFO, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP,
    WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

use crate::desktop;
use crate::files::resolve_download_dir;
use crate::hub::Hub;

const WM_TRAY_ICON: u32 = WM_APP + 1;
const WM_TRAY_REFRESH: u32 = WM_APP + 2;
const WM_TRAY_QUIT: u32 = WM_APP + 3;

const CMD_OPEN_CONSOLE: usize = 1001;
const CMD_APPROVE_PAIR: usize = 1002;
const CMD_SEND_FILES: usize = 1003;
const CMD_OPEN_DOWNLOADS: usize = 1004;
const CMD_TOGGLE_PAUSE: usize = 1005;
const CMD_TOGGLE_AUTOSTART: usize = 1006;
const CMD_QUIT: usize = 1007;

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrayVisualState {
    Idle,
    Connected,
    Attention,
}

struct PendingBalloon {
    title: String,
    body: String,
}

struct TrayContext {
    hub: Arc<Hub>,
    rt: tokio::runtime::Handle,
    icon_idle: HICON,
    icon_connected: HICON,
    icon_attention: HICON,
    current_state: TrayVisualState,
    balloon_queue: Arc<Mutex<Vec<PendingBalloon>>>,
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn copy_wide_buf<const N: usize>(dst: &mut [u16; N], s: &str) {
    dst.fill(0);
    for (i, unit) in s.encode_utf16().take(N.saturating_sub(1)).enumerate() {
        dst[i] = unit;
    }
}

/// Programmatically render a crisp 32x32 ARGB Palm trackpad icon with state indicator dot.
fn create_palm_tray_icon(state: TrayVisualState) -> HICON {
    const SIZE: i32 = 32;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE,
            biHeight: -SIZE, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..unsafe { std::mem::zeroed() }
        },
        bmiColors: [unsafe { std::mem::zeroed() }; 1],
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let hbm_color = unsafe {
        CreateDIBSection(
            std::ptr::null_mut(),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            std::ptr::null_mut(),
            0,
        )
    };
    if hbm_color.is_null() || bits_ptr.is_null() {
        return std::ptr::null_mut();
    }

    let (dot_r, dot_g, dot_b): (f32, f32, f32) = match state {
        TrayVisualState::Idle => (96.0, 165.0, 250.0),      // Palm blue
        TrayVisualState::Connected => (34.0, 197.0, 94.0),  // Connected green
        TrayVisualState::Attention => (245.0, 158.0, 11.0), // Paused / Pending amber
    };

    let pixels = unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u8, (SIZE * SIZE * 4) as usize) };
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            // Rounded square [2..30, 3..29], corner radius 7
            let cx = fx - 16.0;
            let cy = fy - 16.0;
            let qx = cx.abs() - 7.5;
            let qy = cy.abs() - 6.5;
            let sd = (qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)) - 6.0;
            let idx = ((y * SIZE + x) * 4) as usize;
            if sd > 0.75 {
                pixels[idx..idx + 4].copy_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let alpha = ((0.75 - sd) / 1.5).clamp(0.0, 1.0);
            // Base dark metallic tile
            let mut r = 24.0 + (32.0 - fy) * 0.45;
            let mut g = 29.0 + (32.0 - fy) * 0.5;
            let mut b = 40.0 + (32.0 - fy) * 0.6;
            // Subtle inner border
            if sd > -1.3 {
                r += 26.0;
                g += 30.0;
                b += 38.0;
            }
            // Bottom click divider
            if (fy - 23.0).abs() < 0.7 && cx.abs() < 10.0 {
                r += 24.0;
                g += 28.0;
                b += 36.0;
            }
            // Glowing fingertip ripple + solid dot
            let d = (fx - 16.5).hypot(fy - 14.5);
            if d < 7.2 {
                let glow = (1.0 - d / 7.2).powi(2) * 0.55;
                r = r * (1.0 - glow) + dot_r * glow;
                g = g * (1.0 - glow) + dot_g * glow;
                b = b * (1.0 - glow) + dot_b * glow;
            }
            if d < 3.4 {
                let blend = ((3.4 - d) / 1.0).clamp(0.0, 1.0);
                r = r * (1.0 - blend) + dot_r * blend;
                g = g * (1.0 - blend) + dot_g * blend;
                b = b * (1.0 - blend) + dot_b * blend;
            }
            let a_u8 = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            // Premultiplied BGRA
            let pm = alpha;
            pixels[idx] = (b * pm).round().clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = (g * pm).round().clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = (r * pm).round().clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = a_u8;
        }
    }

    let mask_bytes = [0u8; (SIZE * SIZE / 8) as usize];
    let hbm_mask = unsafe { CreateBitmap(SIZE, SIZE, 1, 1, mask_bytes.as_ptr() as *const c_void) };
    let ii = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: hbm_mask,
        hbmColor: hbm_color,
    };
    let hicon = unsafe { CreateIconIndirect(&ii) };
    unsafe {
        let _ = DeleteObject(hbm_color as _);
        if !hbm_mask.is_null() {
            let _ = DeleteObject(hbm_mask as _);
        }
    }
    hicon
}

fn compute_visual_and_tip(hub: &Hub) -> (TrayVisualState, String) {
    let pending = hub.security.list_pending();
    if let Some(p) = pending.first() {
        return (
            TrayVisualState::Attention,
            format!("Palm · 待审批配对「{}」({})", p.device_name, p.code),
        );
    }
    if hub.paused.load(Ordering::Relaxed) {
        return (TrayVisualState::Attention, "Palm · 已暂停接收输入".into());
    }
    if hub.has_active.load(Ordering::Relaxed) {
        let dev = hub
            .file_auth
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(|s| s.device_name.clone()))
            .unwrap_or_else(|| "手机".into());
        return (TrayVisualState::Connected, format!("Palm · 已连接 {dev}"));
    }
    let name = hub.cfg.read().map(|c| c.server.name.clone()).unwrap_or_else(|_| "Palm".into());
    (
        TrayVisualState::Idle,
        format!("Palm v{} ({name}) · 等待连接", hub.version),
    )
}

unsafe fn update_tray_icon(hwnd: HWND, ctx: &mut TrayContext, add: bool) {
    let (state, tip) = compute_visual_and_tip(&ctx.hub);
    ctx.current_state = state;
    let hicon = match state {
        TrayVisualState::Idle => ctx.icon_idle,
        TrayVisualState::Connected => ctx.icon_connected,
        TrayVisualState::Attention => ctx.icon_attention,
    };

    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY_ICON;
    nid.hIcon = hicon;
    copy_wide_buf(&mut nid.szTip, &tip);

    if let Ok(mut q) = ctx.balloon_queue.lock() {
        if let Some(b) = q.pop() {
            nid.uFlags |= NIF_INFO;
            copy_wide_buf(&mut nid.szInfoTitle, &b.title);
            copy_wide_buf(&mut nid.szInfo, &b.body);
            nid.dwInfoFlags = NIIF_INFO;
        }
    }

    unsafe {
        Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &nid);
    }
}

unsafe fn show_context_menu(hwnd: HWND, ctx: &TrayContext) {
    let hmenu = unsafe { CreatePopupMenu() };
    if hmenu.is_null() {
        return;
    }

    let (_, status_tip) = compute_visual_and_tip(&ctx.hub);
    let status_w = wide_nul(&status_tip);
    unsafe {
        AppendMenuW(hmenu, MF_STRING | MF_GRAYED, 0, status_w.as_ptr());
        AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
    }

    let pending = ctx.hub.security.list_pending();
    if let Some(req) = pending.into_iter().max_by_key(|p| p.expires_in_secs) {
        let code = if req.code.len() == 6 {
            format!("{} {}", &req.code[..3], &req.code[3..])
        } else {
            req.code.clone()
        };
        let label = wide_nul(&format!("同意配对「{}」[{code}]", req.device_name));
        unsafe {
            AppendMenuW(hmenu, MF_STRING, CMD_APPROVE_PAIR, label.as_ptr());
            AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
        }
    }

    let open_w = wide_nul("打开控制面板");
    let send_w = wide_nul("发送文件到手机…");
    let dl_w = wide_nul("打开下载目录");
    let paused = ctx.hub.paused.load(Ordering::Relaxed);
    let pause_w = wide_nul(if paused { "恢复接收输入" } else { "暂停接收输入" });
    let auto_on = desktop::is_autostart_enabled();
    let auto_w = wide_nul("开机自动启动");
    let quit_w = wide_nul("退出 Palm");

    unsafe {
        AppendMenuW(hmenu, MF_STRING, CMD_OPEN_CONSOLE, open_w.as_ptr());
        AppendMenuW(hmenu, MF_STRING, CMD_SEND_FILES, send_w.as_ptr());
        AppendMenuW(hmenu, MF_STRING, CMD_OPEN_DOWNLOADS, dl_w.as_ptr());
        AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(
            hmenu,
            MF_STRING | if paused { MF_CHECKED } else { 0 },
            CMD_TOGGLE_PAUSE,
            pause_w.as_ptr(),
        );
        AppendMenuW(
            hmenu,
            MF_STRING | if auto_on { MF_CHECKED } else { 0 },
            CMD_TOGGLE_AUTOSTART,
            auto_w.as_ptr(),
        );
        AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(hmenu, MF_STRING, CMD_QUIT, quit_w.as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        TrackPopupMenu(
            hmenu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        let _ = DestroyMenu(hmenu);
    }
}

fn open_console(hub: &Hub) {
    if let Some(url) = hub.admin_url.read().ok().and_then(|g| g.clone()) {
        let _ = desktop::open_url_in_browser(&url);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayContext;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let ctx = unsafe { &mut *ptr };

    match msg {
        WM_TRAY_ICON => {
            let ev = (lparam & 0xFFFF) as u32;
            match ev {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => open_console(&ctx.hub),
                WM_RBUTTONUP => unsafe { show_context_menu(hwnd, ctx) },
                _ => {}
            }
            0
        }
        WM_TRAY_REFRESH => {
            unsafe { update_tray_icon(hwnd, ctx, false) };
            0
        }
        WM_TRAY_QUIT => {
            let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &nid);
                let _ = DestroyWindow(hwnd);
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            match cmd {
                CMD_OPEN_CONSOLE => open_console(&ctx.hub),
                CMD_APPROVE_PAIR => {
                    let pending = ctx.hub.security.list_pending();
                    if let Some(req) = pending.into_iter().max_by_key(|p| p.expires_in_secs) {
                        let approved = {
                            let mut cfg = ctx.hub.cfg.write().unwrap();
                            ctx.hub.security.approve_request(&mut cfg, &req.request_id)
                        };
                        if approved.is_some() {
                            ctx.hub.notify_admin();
                        }
                    }
                }
                CMD_SEND_FILES => {
                    let hub = ctx.hub.clone();
                    let _ = std::thread::Builder::new()
                        .name("palm-tray-pick".into())
                        .spawn(move || {
                            if let Ok(paths) = desktop::pick_files_native() {
                                for p in paths.iter().take(50) {
                                    let _ = hub.offer_file_to_client(p);
                                }
                            }
                        });
                }
                CMD_OPEN_DOWNLOADS => {
                    let dir = {
                        let cfg = ctx.hub.cfg.read().unwrap();
                        resolve_download_dir(&cfg.server.download_dir)
                    };
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = desktop::open_path(&dir);
                }
                CMD_TOGGLE_PAUSE => {
                    let next = !ctx.hub.paused.load(Ordering::Relaxed);
                    ctx.hub.paused.store(next, Ordering::Relaxed);
                    if next {
                        let hub = ctx.hub.clone();
                        ctx.rt.spawn(async move {
                            let _ = hub.backend.lock().await.release_all();
                        });
                    }
                    ctx.hub.broadcast_host_status();
                }
                CMD_TOGGLE_AUTOSTART => {
                    let next = !desktop::is_autostart_enabled();
                    let _ = desktop::set_autostart(next);
                    ctx.hub.notify_admin();
                }
                CMD_QUIT => {
                    let _ = ctx.hub.shutdown_tx.send(());
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn spawn_windows_tray(hub: Arc<Hub>) {
    let rt = tokio::runtime::Handle::current();
    let balloon_queue: Arc<Mutex<Vec<PendingBalloon>>> = Arc::new(Mutex::new(Vec::new()));
    let (hwnd_tx, hwnd_rx) = std::sync::mpsc::channel::<usize>();

    let hub_thread = hub.clone();
    let rt_thread = rt.clone();
    let bq_thread = balloon_queue.clone();

    let _ = std::thread::Builder::new()
        .name("palm-win-tray".into())
        .spawn(move || {
            let class_name = wide_nul("PalmTrayWindowClass");
            let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinst,
                lpszClassName: class_name.as_ptr(),
                ..unsafe { std::mem::zeroed() }
            };
            unsafe {
                RegisterClassW(&wc);
            }
            let hwnd = unsafe {
                CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    wide_nul("Palm").as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    hinst,
                    std::ptr::null(),
                )
            };
            if hwnd.is_null() {
                tracing::warn!("failed to create Windows tray hidden window");
                return;
            }

            let icon_idle = create_palm_tray_icon(TrayVisualState::Idle);
            let icon_connected = create_palm_tray_icon(TrayVisualState::Connected);
            let icon_attention = create_palm_tray_icon(TrayVisualState::Attention);

            let ctx = Box::new(TrayContext {
                hub: hub_thread,
                rt: rt_thread,
                icon_idle,
                icon_connected,
                icon_attention,
                current_state: TrayVisualState::Idle,
                balloon_queue: bq_thread,
            });
            let ctx_ptr = Box::into_raw(ctx);
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize);
                update_tray_icon(hwnd, &mut *ctx_ptr, true);
            }
            let _ = hwnd_tx.send(hwnd as usize);

            let mut msg: MSG = unsafe { std::mem::zeroed() };
            unsafe {
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let boxed = Box::from_raw(ctx_ptr);
                if !boxed.icon_idle.is_null() {
                    let _ = DestroyIcon(boxed.icon_idle);
                }
                if !boxed.icon_connected.is_null() {
                    let _ = DestroyIcon(boxed.icon_connected);
                }
                if !boxed.icon_attention.is_null() {
                    let _ = DestroyIcon(boxed.icon_attention);
                }
            }
        });

    // Bridge Tokio hub state events -> Win32 tray updates + balloon notifications
    tokio::spawn(async move {
        let Ok(hwnd_raw) = tokio::task::spawn_blocking(move || hwnd_rx.recv().ok())
            .await
            .unwrap_or(None)
            .ok_or(())
        else {
            return;
        };
        let mut admin_rx = hub.admin_tx.subscribe();
        let mut shutdown_rx = hub.shutdown_tx.subscribe();
        let mut seen_pairs: HashSet<String> = HashSet::new();
        let mut seen_incoming: HashSet<String> = hub
            .files
            .snapshot_admin()
            .into_iter()
            .filter(|t| t.direction == "incoming")
            .map(|t| t.id)
            .collect();

        loop {
            tokio::select! {
                _ = shutdown_rx.recv() => {
                    unsafe { let _ = PostMessageW(hwnd_raw as HWND, WM_TRAY_QUIT, 0, 0); }
                    break;
                }
                res = admin_rx.recv() => {
                    if matches!(res, Err(tokio::sync::broadcast::error::RecvError::Closed)) {
                        unsafe { let _ = PostMessageW(hwnd_raw as HWND, WM_TRAY_QUIT, 0, 0); }
                        break;
                    }
                    // Check new pairing requests -> balloon notification
                    let pending = hub.security.list_pending();
                    let active_ids: HashSet<String> = pending.iter().map(|p| p.request_id.clone()).collect();
                    seen_pairs.retain(|id| active_ids.contains(id));
                    for p in pending {
                        if seen_pairs.insert(p.request_id.clone()) {
                            let code = if p.code.len() == 6 {
                                format!("{} {}", &p.code[..3], &p.code[3..])
                            } else {
                                p.code.clone()
                            };
                            if let Ok(mut q) = balloon_queue.lock() {
                                q.push(PendingBalloon {
                                    title: format!("新设备请求配对：{}", p.device_name),
                                    body: format!("验证码：{code}。右键托盘或打开控制面板允许连接。"),
                                });
                            }
                        }
                    }

                    // Check newly received files -> balloon notification
                    for tf in hub.files.snapshot_admin() {
                        if tf.direction == "incoming" && seen_incoming.insert(tf.id.clone()) {
                            if let Ok(mut q) = balloon_queue.lock() {
                                q.push(PendingBalloon {
                                    title: "收到手机发来的文件".into(),
                                    body: format!("{}（来自 {}）已保存到下载目录", tf.name, tf.device_name),
                                });
                            }
                        }
                    }

                    unsafe { let _ = PostMessageW(hwnd_raw as HWND, WM_TRAY_REFRESH, 0, 0); }
                }
            }
        }
    });
}
