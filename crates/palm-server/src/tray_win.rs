//! Native Windows system tray icon, floating WebView2 tray popover window, popup menu, and
//! balloon notifications (pure Win32 + zero-dependency Edge WebView2 COM).
//!
//! Aligns Windows UX with macOS `Palm.app` `MenuBarExtra`:
//! - Left-click tray icon toggles a native Windows 11 rounded floating popover card anchored
//!   above the taskbar tray icon (auto-hides on outside click or Escape, never clutters Alt+Tab).
//! - Automatically pops up on incoming 6-digit pairing requests (AirDrop-style approval).
//! - Pre-warms WebView2 in the background for instant <16ms open; gracefully falls back to
//!   opening the default browser if Edge WebView2 Runtime is absent.

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreateBitmap, CreateDIBSection,
    CreateSolidBrush, DIB_RGB_COLORS, DeleteObject, EndPaint, FillRect, GetMonitorInfoW,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint, PAINTSTRUCT,
};
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GA_ROOTOWNER, GWLP_USERDATA,
    GetAncestor, GetClientRect, GetCursorPos, GetForegroundWindow, GetMessageW, GetWindowLongPtrW,
    HICON, HWND_TOPMOST, ICONINFO, IsChild, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING, MSG,
    PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW, SW_HIDE, SW_SHOW,
    SWP_NOACTIVATE, SetForegroundWindow, SetProcessDPIAware, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED,
    WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MOVING, WM_PAINT, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_SIZE, WM_WINDOWPOSCHANGED, WNDCLASSW, WS_CLIPCHILDREN, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

use crate::desktop;
use crate::files::resolve_download_dir;
use crate::hub::Hub;
use crate::webview2_win::{WebView2Callbacks, WebView2Instance, init_webview2_async};

const WM_TRAY_ICON: u32 = WM_APP + 1;
const WM_TRAY_REFRESH: u32 = WM_APP + 2;
const WM_TRAY_QUIT: u32 = WM_APP + 3;
const WM_TRAY_SHOW_POPOVER: u32 = WM_APP + 4;
const WM_POPOVER_CHECK_BLUR: u32 = WM_APP + 5;
const WM_POPOVER_WEB_MSG: u32 = WM_APP + 6;
const WM_POPOVER_READY: u32 = WM_APP + 7;

const WEB_MSG_CLOSE: usize = 1;
const WEB_MSG_OPEN_BROWSER: usize = 2;
const WEB_MSG_DIALOG_START: usize = 3;
const WEB_MSG_DIALOG_END: usize = 4;
const WEB_MSG_RESIZE: usize = 5;

const CMD_TOGGLE_POPOVER: usize = 1001;
const CMD_OPEN_BROWSER: usize = 1002;
const CMD_APPROVE_PAIR: usize = 1003;
const CMD_SEND_FILES: usize = 1004;
const CMD_OPEN_DOWNLOADS: usize = 1005;
const CMD_TOGGLE_PAUSE: usize = 1006;
const CMD_TOGGLE_AUTOSTART: usize = 1007;
const CMD_QUIT: usize = 1008;

const POPOVER_LOGICAL_W: f32 = 348.0;
const POPOVER_DEFAULT_H: f32 = 520.0;
const POPOVER_MIN_H: f32 = 220.0;
const POPOVER_MAX_H: f32 = 660.0;
const POPOVER_MARGIN: f32 = 12.0;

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

enum PopoverWebView {
    Loading,
    Ready(WebView2Instance),
    Failed,
}

struct TrayContext {
    hub: Arc<Hub>,
    rt: tokio::runtime::Handle,
    hwnd_tray: HWND,
    hwnd_popover: HWND,
    wm_taskbar_created: u32,
    icon_idle: HICON,
    icon_connected: HICON,
    icon_attention: HICON,
    current_state: TrayVisualState,
    balloon_queue: Arc<Mutex<Vec<PendingBalloon>>>,
    webview: PopoverWebView,
    pending_webview: Option<Result<WebView2Instance, String>>,
    popover_visible: bool,
    pending_show: bool,
    last_blur_hide: Option<Instant>,
    js_dialog_depth: usize,
    dark_mode: bool,
    popover_logical_h: f32,
    last_anchor: Option<POINT>,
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

fn is_windows_dark_theme() -> bool {
    let subkey = wide_nul("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let val = wide_nul("AppsUseLightTheme");
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut hkey)
            != ERROR_SUCCESS
        {
            return true;
        }
        let mut data: u32 = 0;
        let mut ty: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let rc = RegQueryValueExW(
            hkey,
            val.as_ptr(),
            std::ptr::null(),
            &mut ty,
            &mut data as *mut u32 as *mut u8,
            &mut len,
        );
        RegCloseKey(hkey);
        if rc == ERROR_SUCCESS {
            data == 0
        } else {
            true
        }
    }
}

fn webview2_user_data_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(local).join("Palm").join("WebView2")
    } else {
        std::env::temp_dir().join("Palm-WebView2")
    }
}

/// Apply Windows 11 rounded corners, native drop shadow, dark/light titlebar hint, and macOS-like hairline border.
unsafe fn apply_popover_dwm(hwnd: HWND, dark: bool) {
    let dark_val: u32 = if dark { 1 } else { 0 };
    let corner_pref: u32 = DWMWCP_ROUND as u32;
    // COLORREF is 0x00BBGGRR (matches macOS popover hairline border)
    let border_color: u32 = if dark { 0x004A4342 } else { 0x00DAD5D5 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &dark_val as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &corner_pref as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR as u32,
            &border_color as *const u32 as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
        // Extend a 1px DWM frame into the borderless WS_POPUP client area so Windows 11
        // renders its modern soft drop shadow and crisp rounded border around the popover.
        let margins = MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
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

    let pixels =
        unsafe { std::slice::from_raw_parts_mut(bits_ptr as *mut u8, (SIZE * SIZE * 4) as usize) };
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
    let name = hub
        .cfg
        .read()
        .map(|c| c.server.name.clone())
        .unwrap_or_else(|_| "Palm".into());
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

    if let Ok(mut q) = ctx.balloon_queue.lock()
        && let Some(b) = q.pop()
    {
        nid.uFlags |= NIF_INFO;
        copy_wide_buf(&mut nid.szInfoTitle, &b.title);
        copy_wide_buf(&mut nid.szInfo, &b.body);
        nid.dwInfoFlags = NIIF_INFO;
    }

    unsafe {
        Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &nid);
    }
}

fn open_console_in_browser(hub: &Hub) {
    if let Some(url) = hub.admin_url.read().ok().and_then(|g| g.clone()) {
        let _ = desktop::open_url_in_browser(&url);
    }
}

unsafe fn position_popover_near_tray(ctx: &mut TrayContext, prefer_cursor: bool) {
    let id = NOTIFYICONIDENTIFIER {
        cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: ctx.hwnd_tray,
        uID: 1,
        guidItem: unsafe { std::mem::zeroed() },
    };
    let mut icon_rc: RECT = unsafe { std::mem::zeroed() };
    let has_icon_rect = unsafe { Shell_NotifyIconGetRect(&id, &mut icon_rc) } == 0
        && icon_rc.right > icon_rc.left
        && icon_rc.bottom > icon_rc.top;

    let (anchor, has_explicit_x) = if has_icon_rect {
        let pt = POINT {
            x: (icon_rc.left + icon_rc.right) / 2,
            y: (icon_rc.top + icon_rc.bottom) / 2,
        };
        ctx.last_anchor = Some(pt);
        (pt, true)
    } else if prefer_cursor {
        let mut pt = POINT { x: 0, y: 0 };
        if unsafe { GetCursorPos(&mut pt) } != 0 {
            ctx.last_anchor = Some(pt);
            (pt, true)
        } else if let Some(prev) = ctx.last_anchor {
            (prev, true)
        } else {
            (POINT { x: 0, y: 0 }, false)
        }
    } else if let Some(prev) = ctx.last_anchor {
        (prev, true)
    } else {
        (POINT { x: 0, y: 0 }, false)
    };

    let hmon = unsafe { MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST) };
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    let has_mi = !hmon.is_null() && unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0;
    let (work, mon) = if has_mi {
        (mi.rcWork, mi.rcMonitor)
    } else {
        let fallback = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        (fallback, fallback)
    };

    let dpi = unsafe { GetDpiForWindow(ctx.hwnd_popover) }.max(96) as f32;
    let scale = dpi / 96.0;
    let margin = (POPOVER_MARGIN * scale).round() as i32;
    let max_w = (work.right - work.left - margin * 2).max(320);
    let max_h = (work.bottom - work.top - margin * 2).max(260);
    let width = ((POPOVER_LOGICAL_W * scale).round() as i32).min(max_w);
    let target_h = ctx.popover_logical_h.clamp(POPOVER_MIN_H, POPOVER_MAX_H);
    let height = ((target_h * scale).round() as i32).min(max_h);

    let mut x = if has_explicit_x {
        anchor.x - width / 2
    } else {
        work.right - width - margin
    };
    x = x.clamp(work.left + margin, (work.right - width - margin).max(work.left + margin));

    // Place below top-docked taskbar, or cleanly above bottom/side taskbar.
    let top_taskbar = work.top > mon.top;
    let mut y = if top_taskbar {
        work.top + margin
    } else {
        work.bottom - height - margin
    };
    y = y.clamp(work.top + margin, (work.bottom - height - margin).max(work.top + margin));

    unsafe {
        let _ = SetWindowPos(
            ctx.hwnd_popover,
            HWND_TOPMOST,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE,
        );
    }
    if let PopoverWebView::Ready(ref wv) = ctx.webview {
        wv.set_bounds(RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        });
        wv.notify_position_changed();
    }
}

unsafe fn show_popover(ctx: &mut TrayContext, prefer_cursor: bool) {
    match ctx.webview {
        PopoverWebView::Failed => {
            open_console_in_browser(&ctx.hub);
            return;
        }
        PopoverWebView::Loading => {
            ctx.pending_show = true;
            return;
        }
        PopoverWebView::Ready(_) => {}
    }

    let dark = is_windows_dark_theme();
    if dark != ctx.dark_mode {
        ctx.dark_mode = dark;
        unsafe { apply_popover_dwm(ctx.hwnd_popover, dark) };
        if let PopoverWebView::Ready(ref wv) = ctx.webview {
            wv.set_background_color(dark);
        }
    }

    unsafe { position_popover_near_tray(ctx, prefer_cursor) };
    if let PopoverWebView::Ready(ref wv) = ctx.webview {
        wv.set_visible(true);
    }
    unsafe {
        let _ = ShowWindow(ctx.hwnd_popover, SW_SHOW);
        let _ = SetForegroundWindow(ctx.hwnd_popover);
    }
    if let PopoverWebView::Ready(ref wv) = ctx.webview {
        wv.focus();
    }
    ctx.popover_visible = true;
    ctx.last_blur_hide = None;
}

unsafe fn hide_popover(ctx: &mut TrayContext, from_blur: bool) {
    if !ctx.popover_visible {
        return;
    }
    unsafe {
        let _ = ShowWindow(ctx.hwnd_popover, SW_HIDE);
    }
    if let PopoverWebView::Ready(ref wv) = ctx.webview {
        wv.set_visible(false);
    }
    ctx.popover_visible = false;
    if from_blur {
        ctx.last_blur_hide = Some(Instant::now());
    }
}

unsafe fn toggle_popover(ctx: &mut TrayContext) {
    if ctx.popover_visible {
        unsafe { hide_popover(ctx, false) };
        return;
    }
    // Debounce tray icon click immediately following a blur-triggered dismiss.
    if ctx
        .last_blur_hide
        .is_some_and(|t| t.elapsed() < Duration::from_millis(350))
    {
        ctx.last_blur_hide = None;
        return;
    }
    unsafe { show_popover(ctx, true) };
}

unsafe fn maybe_hide_on_blur(ctx: &mut TrayContext) {
    if !ctx.popover_visible {
        return;
    }
    if ctx.hub.dialog_active.load(Ordering::Relaxed) > 0 || ctx.js_dialog_depth > 0 {
        return;
    }
    let fg = unsafe { GetForegroundWindow() };
    if !fg.is_null() {
        let is_self = fg == ctx.hwnd_popover
            || unsafe { IsChild(ctx.hwnd_popover, fg) } != 0
            || unsafe { GetAncestor(fg, GA_ROOTOWNER) } == ctx.hwnd_popover;
        if is_self {
            return;
        }
    }
    unsafe { hide_popover(ctx, true) };
}

unsafe fn show_context_menu(hwnd: HWND, ctx: &mut TrayContext) {
    unsafe { hide_popover(ctx, false) };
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

    let toggle_w = wide_nul("打开托盘面板");
    let browser_w = wide_nul("在浏览器中打开完整面板");
    let send_w = wide_nul("发送文件到手机…");
    let dl_w = wide_nul("打开下载目录");
    let paused = ctx.hub.paused.load(Ordering::Relaxed);
    let pause_w = wide_nul(if paused { "恢复接收输入" } else { "暂停接收输入" });
    let auto_on = desktop::is_autostart_enabled();
    let auto_w = wide_nul("开机自动启动");
    let quit_w = wide_nul("退出 Palm");

    unsafe {
        AppendMenuW(hmenu, MF_STRING, CMD_TOGGLE_POPOVER, toggle_w.as_ptr());
        AppendMenuW(hmenu, MF_STRING, CMD_OPEN_BROWSER, browser_w.as_ptr());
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

unsafe extern "system" fn popover_wnd_proc(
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
        WM_SIZE => {
            let mut rc: RECT = unsafe { std::mem::zeroed() };
            if unsafe { GetClientRect(hwnd, &mut rc) } != 0
                && let PopoverWebView::Ready(ref wv) = ctx.webview
            {
                wv.set_bounds(rc);
            }
            0
        }
        WM_MOVING | WM_WINDOWPOSCHANGED => {
            if let PopoverWebView::Ready(ref wv) = ctx.webview {
                wv.notify_position_changed();
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DPICHANGED => {
            if ctx.popover_visible {
                unsafe { position_popover_near_tray(ctx, false) };
            }
            0
        }
        WM_SETTINGCHANGE => {
            let dark = is_windows_dark_theme();
            if dark != ctx.dark_mode {
                ctx.dark_mode = dark;
                unsafe { apply_popover_dwm(hwnd, dark) };
                if let PopoverWebView::Ready(ref wv) = ctx.webview {
                    wv.set_background_color(dark);
                }
            }
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !hdc.is_null() {
                // COLORREF 0x00BBGGRR matching #232428 (dark) / #F5F5F7 (light)
                let color = if ctx.dark_mode { 0x00282423u32 } else { 0x00F7F5F5u32 };
                let brush = unsafe { CreateSolidBrush(color) };
                if !brush.is_null() {
                    unsafe {
                        FillRect(hdc, &ps.rcPaint, brush);
                        let _ = DeleteObject(brush as _);
                    }
                }
                unsafe { EndPaint(hwnd, &ps) };
            }
            0
        }
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                unsafe { let _ = PostMessageW(hwnd, WM_POPOVER_CHECK_BLUR, 0, 0); }
            }
            0
        }
        WM_POPOVER_CHECK_BLUR => {
            unsafe { maybe_hide_on_blur(ctx) };
            0
        }
        WM_POPOVER_READY => {
            if let Some(res) = ctx.pending_webview.take() {
                match res {
                    Ok(wv) => {
                        ctx.webview = PopoverWebView::Ready(wv);
                        unsafe { position_popover_near_tray(ctx, false) };
                        tracing::info!("Windows native tray popover WebView2 ready");
                        if ctx.pending_show {
                            ctx.pending_show = false;
                            unsafe { show_popover(ctx, false) };
                        }
                    }
                    Err(e) => {
                        tracing::warn!("WebView2 tray popover unavailable ({e}); using browser fallback");
                        ctx.webview = PopoverWebView::Failed;
                        if ctx.pending_show {
                            ctx.pending_show = false;
                            open_console_in_browser(&ctx.hub);
                        }
                    }
                }
            }
            0
        }
        WM_POPOVER_WEB_MSG => {
            match wparam {
                WEB_MSG_CLOSE => unsafe { hide_popover(ctx, false) },
                WEB_MSG_OPEN_BROWSER => {
                    unsafe { hide_popover(ctx, false) };
                    open_console_in_browser(&ctx.hub);
                }
                WEB_MSG_DIALOG_START => {
                    ctx.js_dialog_depth = ctx.js_dialog_depth.saturating_add(1);
                }
                WEB_MSG_DIALOG_END => {
                    ctx.js_dialog_depth = ctx.js_dialog_depth.saturating_sub(1);
                }
                WEB_MSG_RESIZE => {
                    let h = (lparam as f32).clamp(POPOVER_MIN_H, POPOVER_MAX_H);
                    if (h - ctx.popover_logical_h).abs() >= 1.0 {
                        ctx.popover_logical_h = h;
                        if ctx.popover_visible {
                            unsafe { position_popover_near_tray(ctx, false) };
                        }
                    }
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            unsafe { hide_popover(ctx, false) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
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

    if ctx.wm_taskbar_created != 0 && msg == ctx.wm_taskbar_created {
        unsafe { update_tray_icon(hwnd, ctx, true) };
        return 0;
    }

    match msg {
        WM_TRAY_ICON => {
            let ev = (lparam & 0xFFFF) as u32;
            match ev {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => unsafe { toggle_popover(ctx) },
                WM_RBUTTONUP => unsafe { show_context_menu(hwnd, ctx) },
                _ => {}
            }
            0
        }
        WM_TRAY_REFRESH => {
            unsafe { update_tray_icon(hwnd, ctx, false) };
            0
        }
        WM_TRAY_SHOW_POPOVER => {
            unsafe { show_popover(ctx, false) };
            0
        }
        WM_TRAY_QUIT => {
            let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd;
            nid.uID = 1;
            // Drop WebView2 cleanly before destroying its parent HWND.
            ctx.webview = PopoverWebView::Failed;
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &nid);
                if !ctx.hwnd_popover.is_null() {
                    let _ = DestroyWindow(ctx.hwnd_popover);
                    ctx.hwnd_popover = std::ptr::null_mut();
                }
                let _ = DestroyWindow(hwnd);
            }
            0
        }
        WM_COMMAND => {
            let cmd = wparam & 0xFFFF;
            match cmd {
                CMD_TOGGLE_POPOVER => unsafe { show_popover(ctx, true) },
                CMD_OPEN_BROWSER => open_console_in_browser(&ctx.hub),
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
                            hub.dialog_active.fetch_add(1, Ordering::Relaxed);
                            let picked = desktop::pick_files_native();
                            hub.dialog_active.fetch_sub(1, Ordering::Relaxed);
                            if let Ok(paths) = picked {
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

/// If another Palm Windows tray instance is already running, ask it to pop open its tray window.
pub fn focus_existing_popover() -> bool {
    let cls = wide_nul("PalmTrayWindowClass");
    let title = wide_nul("Palm");
    let existing = unsafe { FindWindowW(cls.as_ptr(), title.as_ptr()) };
    if existing.is_null() {
        return false;
    }
    unsafe {
        let _ = PostMessageW(existing, WM_TRAY_SHOW_POPOVER, 0, 0);
    }
    true
}

pub fn spawn_windows_tray(hub: Arc<Hub>, open_on_startup: bool) {
    let rt = tokio::runtime::Handle::current();
    let balloon_queue: Arc<Mutex<Vec<PendingBalloon>>> = Arc::new(Mutex::new(Vec::new()));
    let (hwnd_tx, hwnd_rx) = std::sync::mpsc::channel::<usize>();

    let hub_thread = hub.clone();
    let rt_thread = rt.clone();
    let bq_thread = balloon_queue.clone();

    let _ = std::thread::Builder::new()
        .name("palm-win-tray".into())
        .spawn(move || {
            unsafe {
                let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let _ = SetProcessDPIAware();
                let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            }

            let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
            let tray_class = wide_nul("PalmTrayWindowClass");
            let pop_class = wide_nul("PalmPopoverWindowClass");
            let wm_taskbar_created =
                unsafe { RegisterWindowMessageW(wide_nul("TaskbarCreated").as_ptr()) };

            let wc_tray = WNDCLASSW {
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinst,
                lpszClassName: tray_class.as_ptr(),
                ..unsafe { std::mem::zeroed() }
            };
            let wc_pop = WNDCLASSW {
                lpfnWndProc: Some(popover_wnd_proc),
                hInstance: hinst,
                lpszClassName: pop_class.as_ptr(),
                ..unsafe { std::mem::zeroed() }
            };
            unsafe {
                RegisterClassW(&wc_tray);
                RegisterClassW(&wc_pop);
            }

            let hwnd_tray = unsafe {
                CreateWindowExW(
                    0,
                    tray_class.as_ptr(),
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
            if hwnd_tray.is_null() {
                tracing::warn!("failed to create Windows tray hidden window");
                unsafe { CoUninitialize() };
                return;
            }

            let dark_mode = is_windows_dark_theme();
            let hwnd_popover = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                    pop_class.as_ptr(),
                    wide_nul("Palm").as_ptr(),
                    WS_POPUP | WS_CLIPCHILDREN,
                    0,
                    0,
                    POPOVER_LOGICAL_W as i32,
                    POPOVER_DEFAULT_H as i32,
                    hwnd_tray,
                    std::ptr::null_mut(),
                    hinst,
                    std::ptr::null(),
                )
            };
            if !hwnd_popover.is_null() {
                unsafe { apply_popover_dwm(hwnd_popover, dark_mode) };
            }

            let icon_idle = create_palm_tray_icon(TrayVisualState::Idle);
            let icon_connected = create_palm_tray_icon(TrayVisualState::Connected);
            let icon_attention = create_palm_tray_icon(TrayVisualState::Attention);

            let initial_url = hub_thread
                .admin_url
                .read()
                .ok()
                .and_then(|g| g.clone())
                .map(|u| format!("{u}&popover=1"));

            let ctx = Box::new(TrayContext {
                hub: hub_thread,
                rt: rt_thread,
                hwnd_tray,
                hwnd_popover,
                wm_taskbar_created,
                icon_idle,
                icon_connected,
                icon_attention,
                current_state: TrayVisualState::Idle,
                balloon_queue: bq_thread,
                webview: if !hwnd_popover.is_null() && initial_url.is_some() {
                    PopoverWebView::Loading
                } else {
                    PopoverWebView::Failed
                },
                pending_webview: None,
                popover_visible: false,
                pending_show: open_on_startup,
                last_blur_hide: None,
                js_dialog_depth: 0,
                dark_mode,
                popover_logical_h: POPOVER_DEFAULT_H,
                last_anchor: None,
            });
            let ctx_ptr = Box::into_raw(ctx);
            unsafe {
                SetWindowLongPtrW(hwnd_tray, GWLP_USERDATA, ctx_ptr as isize);
                if !hwnd_popover.is_null() {
                    SetWindowLongPtrW(hwnd_popover, GWLP_USERDATA, ctx_ptr as isize);
                }
                update_tray_icon(hwnd_tray, &mut *ctx_ptr, true);
            }

            // Pre-warm embedded WebView2 asynchronously so first tray click opens instantaneously.
            if let Some(url) = initial_url
                && !hwnd_popover.is_null()
            {
                let pop_hwnd_addr = hwnd_popover as usize;
                let ctx_addr = ctx_ptr as usize;
                let udf = webview2_user_data_dir();
                init_webview2_async(
                    hwnd_popover,
                    &udf,
                    url,
                    dark_mode,
                    WebView2Callbacks {
                        on_ready: Box::new(move |res| unsafe {
                            let ctx_ref = &mut *(ctx_addr as *mut TrayContext);
                            ctx_ref.pending_webview = Some(res);
                            let _ = PostMessageW(pop_hwnd_addr as HWND, WM_POPOVER_READY, 0, 0);
                        }),
                        on_web_message: Box::new(move |msg| {
                            if let Some(raw_h) = msg.strip_prefix("resize:")
                                && let Ok(h) = raw_h.trim().parse::<isize>()
                            {
                                unsafe {
                                    let _ = PostMessageW(
                                        pop_hwnd_addr as HWND,
                                        WM_POPOVER_WEB_MSG,
                                        WEB_MSG_RESIZE,
                                        h,
                                    );
                                }
                                return;
                            }
                            let code = match msg.as_str() {
                                "close" => WEB_MSG_CLOSE,
                                "open_browser" => WEB_MSG_OPEN_BROWSER,
                                "dialog_start" => WEB_MSG_DIALOG_START,
                                "dialog_end" => WEB_MSG_DIALOG_END,
                                _ => return,
                            };
                            unsafe {
                                let _ = PostMessageW(
                                    pop_hwnd_addr as HWND,
                                    WM_POPOVER_WEB_MSG,
                                    code,
                                    0,
                                );
                            }
                        }),
                        on_lost_focus: Box::new(move || unsafe {
                            let _ =
                                PostMessageW(pop_hwnd_addr as HWND, WM_POPOVER_CHECK_BLUR, 0, 0);
                        }),
                    },
                );
            } else if open_on_startup {
                unsafe {
                    open_console_in_browser(&(*ctx_ptr).hub);
                }
            }

            let _ = hwnd_tx.send(hwnd_tray as usize);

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
                CoUninitialize();
            }
        });

    // Bridge Tokio hub state events -> Win32 tray updates + balloon notifications + auto-popup on pair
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
                    // Check new pairing requests -> balloon notification + pop up tray card
                    let pending = hub.security.list_pending();
                    let active_ids: HashSet<String> =
                        pending.iter().map(|p| p.request_id.clone()).collect();
                    seen_pairs.retain(|id| active_ids.contains(id));
                    let mut should_popup = false;
                    for p in pending {
                        if seen_pairs.insert(p.request_id.clone()) {
                            should_popup = true;
                            let code = if p.code.len() == 6 {
                                format!("{} {}", &p.code[..3], &p.code[3..])
                            } else {
                                p.code.clone()
                            };
                            if let Ok(mut q) = balloon_queue.lock() {
                                q.push(PendingBalloon {
                                    title: format!("新设备请求配对：{}", p.device_name),
                                    body: format!("验证码：{code}。点击托盘或面板允许连接。"),
                                });
                            }
                        }
                    }

                    // Check newly received files -> balloon notification
                    for tf in hub.files.snapshot_admin() {
                        if tf.direction == "incoming"
                            && seen_incoming.insert(tf.id.clone())
                            && let Ok(mut q) = balloon_queue.lock()
                        {
                            q.push(PendingBalloon {
                                title: "收到手机发来的文件".into(),
                                body: format!("{}（来自 {}）已保存到下载目录", tf.name, tf.device_name),
                            });
                        }
                    }

                    unsafe {
                        let _ = PostMessageW(hwnd_raw as HWND, WM_TRAY_REFRESH, 0, 0);
                        if should_popup {
                            let _ = PostMessageW(hwnd_raw as HWND, WM_TRAY_SHOW_POPOVER, 0, 0);
                        }
                    }
                }
            }
        }
    });
}
