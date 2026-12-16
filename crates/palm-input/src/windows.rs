//! Production-grade Windows input injection & clipboard backend (Win32 SendInput + Clipboard).
//!
//! Key design decisions:
//! - Bypasses Windows "Enhance pointer precision" double-acceleration by maintaining a sub-pixel
//!   virtual cursor reconciled with `GetCursorPos()` after idle gaps and injecting normalized
//!   `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK` coordinates across multi-monitor setups.
//! - Calls `SetProcessDPIAware()` so virtual desktop bounds & cursor coordinates match physical
//!   pixels on 125%/150%/200% HiDPI displays.
//! - Smooth continuous high-resolution scroll (`MOUSEEVENTF_WHEEL` / `MOUSEEVENTF_HWHEEL`) with
//!   sub-pixel remainders and proper natural/classic scroll direction mapping.
//! - Universal pinch-to-zoom (`Ctrl + Wheel`) that works across browsers, VS Code, Office, Explorer,
//!   and image/PDF viewers.
//! - Full Unicode / Chinese / emoji text injection via `KEYEVENTF_UNICODE` UTF-16 code units.
//! - Native Win32 `CF_UNICODETEXT` clipboard sync (zero subprocess spawning).
//! - Guaranteed `release_all()` cleanup on disconnect, pause, revoke, or Drop.

use std::ffi::c_void;
use std::os::windows::process::CommandExt;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use palm_protocol::{ButtonAction, MediaAction, MediaState, ModifierState, MouseBtn, ScrollPhase};
use windows_sys::core::{BOOL, GUID};
use windows_sys::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR, SetMonitorBrightness,
};
use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
use windows_sys::Win32::Media::Audio::{MMDeviceEnumerator, eConsole, eRender};
use windows_sys::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    VIRTUAL_KEY,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, HWND_BROADCAST, SC_MONITORPOWER, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOWNORMAL, SendNotifyMessageW,
    SetProcessDPIAware, WM_SYSCOMMAND,
};

use crate::{InputBackend, Key};

const CURSOR_RESYNC_IDLE: Duration = Duration::from_millis(120);
/// 1 wheel notch (WHEEL_DELTA = 120) corresponds to ~48 logical px of smooth trackpad scroll.
const SCROLL_WHEEL_PER_PX: f64 = 2.5;
const PINCH_STEP_PERMILLE: i32 = 85;
const WHEEL_DELTA: i32 = 120;
const CF_UNICODETEXT: u32 = 13;
const MAX_CLIPBOARD_BYTES: usize = 128 * 1024;

mod vk {
    use super::VIRTUAL_KEY;

    pub const BACK: VIRTUAL_KEY = 0x08;
    pub const TAB: VIRTUAL_KEY = 0x09;
    pub const RETURN: VIRTUAL_KEY = 0x0D;
    pub const SHIFT: VIRTUAL_KEY = 0x10;
    pub const CONTROL: VIRTUAL_KEY = 0x11;
    pub const MENU: VIRTUAL_KEY = 0x12; // Alt
    pub const CAPITAL: VIRTUAL_KEY = 0x14;
    pub const ESCAPE: VIRTUAL_KEY = 0x1B;
    pub const SPACE: VIRTUAL_KEY = 0x20;
    pub const PRIOR: VIRTUAL_KEY = 0x21; // PageUp
    pub const NEXT: VIRTUAL_KEY = 0x22; // PageDown
    pub const END: VIRTUAL_KEY = 0x23;
    pub const HOME: VIRTUAL_KEY = 0x24;
    pub const LEFT: VIRTUAL_KEY = 0x25;
    pub const UP: VIRTUAL_KEY = 0x26;
    pub const RIGHT: VIRTUAL_KEY = 0x27;
    pub const DOWN: VIRTUAL_KEY = 0x28;
    pub const DELETE: VIRTUAL_KEY = 0x2E;
    pub const LWIN: VIRTUAL_KEY = 0x5B;
    pub const VOLUME_MUTE: VIRTUAL_KEY = 0xAD;
    pub const VOLUME_DOWN: VIRTUAL_KEY = 0xAE;
    pub const VOLUME_UP: VIRTUAL_KEY = 0xAF;
    pub const MEDIA_NEXT: VIRTUAL_KEY = 0xB0;
    pub const MEDIA_PREV: VIRTUAL_KEY = 0xB1;
    pub const MEDIA_PLAY_PAUSE: VIRTUAL_KEY = 0xB3;

    pub fn is_extended(v: VIRTUAL_KEY) -> bool {
        matches!(v, 0x21..=0x28 | 0x2D | 0x2E | 0x5B | 0x5C)
    }
}

/// US keyboard layout VK mapping with shift flag: `(vk, needs_shift)`.
fn vk_of_char(c: char) -> Option<(VIRTUAL_KEY, bool)> {
    Some(match c {
        'a'..='z' => (0x41 + (c as u16 - 'a' as u16), false),
        'A'..='Z' => (0x41 + (c as u16 - 'A' as u16), true),
        '0'..='9' => (0x30 + (c as u16 - '0' as u16), false),
        '!' => (0x31, true),
        '@' => (0x32, true),
        '#' => (0x33, true),
        '$' => (0x34, true),
        '%' => (0x35, true),
        '^' => (0x36, true),
        '&' => (0x37, true),
        '*' => (0x38, true),
        '(' => (0x39, true),
        ')' => (0x30, true),
        '-' => (0xBD, false),
        '_' => (0xBD, true),
        '=' => (0xBB, false),
        '+' => (0xBB, true),
        '[' => (0xDB, false),
        '{' => (0xDB, true),
        ']' => (0xDD, false),
        '}' => (0xDD, true),
        '\\' => (0xDC, false),
        '|' => (0xDC, true),
        ';' => (0xBA, false),
        ':' => (0xBA, true),
        '\'' => (0xDE, false),
        '"' => (0xDE, true),
        ',' => (0xBC, false),
        '<' => (0xBC, true),
        '.' => (0xBE, false),
        '>' => (0xBE, true),
        '/' => (0xBF, false),
        '?' => (0xBF, true),
        '`' => (0xC0, false),
        '~' => (0xC0, true),
        _ => return None,
    })
}

fn vk_of_key(k: Key) -> Option<(VIRTUAL_KEY, bool)> {
    Some(match k {
        Key::Cmd => (vk::LWIN, false),
        Key::Alt => (vk::MENU, false),
        Key::Ctrl => (vk::CONTROL, false),
        Key::Shift => (vk::SHIFT, false),
        Key::Caps => (vk::CAPITAL, false),
        Key::Enter => (vk::RETURN, false),
        Key::Esc => (vk::ESCAPE, false),
        Key::Tab => (vk::TAB, false),
        Key::Space => (vk::SPACE, false),
        Key::Backspace => (vk::BACK, false),
        Key::Del => (vk::DELETE, false),
        Key::Home => (vk::HOME, false),
        Key::End => (vk::END, false),
        Key::PageUp => (vk::PRIOR, false),
        Key::PageDown => (vk::NEXT, false),
        Key::Up => (vk::UP, false),
        Key::Down => (vk::DOWN, false),
        Key::Left => (vk::LEFT, false),
        Key::Right => (vk::RIGHT, false),
        Key::F(n) if (1..=12).contains(&n) => (0x70 + (n as u16 - 1), false),
        Key::Char(c) => return vk_of_char(c),
        Key::Fn | Key::F(_) => return None,
    })
}

pub struct WindowsBackend {
    /// Sub-pixel virtual cursor position reconciled with OS cursor after idle gaps.
    exact_pos: Option<(f64, f64)>,
    last_move_at: Option<Instant>,
    /// Virtual desktop bounding box (refreshed on cursor resync).
    vx: i32,
    vy: i32,
    vw: i32,
    vh: i32,
    /// Bitmask of held mouse buttons: bit 0 = Left, bit 1 = Right, bit 2 = Middle.
    held_buttons: u8,
    /// Currently held modifiers tracked for `set_modifiers()` and `release_all()`.
    held_mods: ModifierState,
    /// Sub-pixel wheel remainders for smooth scrolling.
    scroll_rem_x: f64,
    scroll_rem_y: f64,
    /// Accumulated pinch permille for discrete Ctrl+Wheel zoom steps.
    pinch_acc: i32,
    /// Non-blocking worker channel for brightness adjustment (DDC/CI + laptop WMI).
    brightness_tx: mpsc::Sender<i32>,
}

impl Drop for WindowsBackend {
    fn drop(&mut self) {
        let _ = self.release_all();
    }
}

fn enable_per_monitor_dpi() {
    unsafe {
        // Dynamically probe SetProcessDpiAwarenessContext (Win10 1703+) so binaries still run on older Windows.
        let user32: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        let hmod = GetModuleHandleW(user32.as_ptr());
        if !hmod.is_null() {
            if let Some(proc_fn) =
                GetProcAddress(hmod, b"SetProcessDpiAwarenessContext\0".as_ptr())
            {
                let set_ctx: unsafe extern "system" fn(*mut c_void) -> BOOL =
                    std::mem::transmute(proc_fn);
                if set_ctx(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 {
                    return;
                }
            }
        }
        let _ = SetProcessDPIAware();
    }
}

fn spawn_brightness_worker() -> mpsc::Sender<i32> {
    let (tx, rx) = mpsc::channel::<i32>();
    let _ = std::thread::Builder::new()
        .name("palm-win-bright".into())
        .spawn(move || {
            while let Ok(first_delta) = rx.recv() {
                // Coalesce burst taps into a single smooth brightness step.
                let mut total = first_delta;
                while let Ok(more) = rx.try_recv() {
                    total += more;
                }
                if total == 0 {
                    continue;
                }
                let step = total.clamp(-50, 50);
                if !adjust_ddcci_brightness(step) {
                    let _ = adjust_wmi_brightness(step);
                }
            }
        });
    tx
}

unsafe extern "system" fn collect_monitors(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let list = unsafe { &mut *(data as *mut Vec<HMONITOR>) };
    list.push(hmon);
    1
}

/// Adjust external HDMI/DP monitor brightness via native Win32 DDC/CI (`dxva2.dll`).
fn adjust_ddcci_brightness(delta_pct: i32) -> bool {
    let mut monitors: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect_monitors),
            (&mut monitors as *mut Vec<HMONITOR>) as LPARAM,
        );
    }
    let mut adjusted_any = false;
    for hmon in monitors {
        let mut count: u32 = 0;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hmon, &mut count) } == 0 || count == 0 {
            continue;
        }
        let mut phys = vec![PHYSICAL_MONITOR::default(); count as usize];
        if unsafe { GetPhysicalMonitorsFromHMONITOR(hmon, count, phys.as_mut_ptr()) } == 0 {
            continue;
        }
        for pm in &phys {
            let mut min_b = 0u32;
            let mut cur_b = 0u32;
            let mut max_b = 0u32;
            if unsafe {
                GetMonitorBrightness(pm.hPhysicalMonitor as HANDLE, &mut min_b, &mut cur_b, &mut max_b)
            } != 0
                && max_b > min_b
            {
                let span = (max_b - min_b) as f64;
                let step = ((span * (delta_pct as f64) / 100.0).round() as i64)
                    .max(if delta_pct > 0 { 1 } else { i64::MIN })
                    .min(if delta_pct < 0 { -1 } else { i64::MAX });
                let target = (cur_b as i64 + step).clamp(min_b as i64, max_b as i64) as u32;
                if unsafe { SetMonitorBrightness(pm.hPhysicalMonitor as HANDLE, target) } != 0 {
                    adjusted_any = true;
                }
            }
        }
        unsafe {
            let _ = DestroyPhysicalMonitors(count, phys.as_ptr());
        }
    }
    adjusted_any
}

/// Adjust internal laptop display brightness via hidden PowerShell WMI (zero console flash).
fn adjust_wmi_brightness(delta_pct: i32) -> bool {
    let script = "\
        $cur = (Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness -ErrorAction Stop | Select-Object -First 1).CurrentBrightness; \
        $next = [Math]::Max(0, [Math]::Min(100, [int]$cur + [int]$env:PALM_BRIGHT_DELTA)); \
        (Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods -ErrorAction Stop | Select-Object -First 1) | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{ Brightness = [byte]$next; Timeout = [uint32]1 } | Out-Null";
    std::process::Command::new("powershell.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .env("PALM_BRIGHT_DELTA", delta_pct.to_string())
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

impl WindowsBackend {
    pub fn new() -> Self {
        enable_per_monitor_dpi();
        let brightness_tx = spawn_brightness_worker();
        let mut backend = Self {
            exact_pos: None,
            last_move_at: None,
            vx: 0,
            vy: 0,
            vw: 1920,
            vh: 1080,
            held_buttons: 0,
            held_mods: ModifierState::default(),
            scroll_rem_x: 0.0,
            scroll_rem_y: 0.0,
            pinch_acc: 0,
            brightness_tx,
        };
        backend.refresh_virtual_screen();
        tracing::info!(
            vx = backend.vx,
            vy = backend.vy,
            vw = backend.vw,
            vh = backend.vh,
            "input backend: Windows SendInput (Per-Monitor DPI-aware)"
        );
        backend
    }

    fn refresh_virtual_screen(&mut self) {
        unsafe {
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if vw > 0 && vh > 0 {
                self.vx = vx;
                self.vy = vy;
                self.vw = vw;
                self.vh = vh;
            }
        }
    }

    fn os_cursor_pos(&self) -> (f64, f64) {
        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            if GetCursorPos(&mut pt) != 0 {
                return (pt.x as f64, pt.y as f64);
            }
        }
        (self.vx as f64, self.vy as f64)
    }

    fn sync_cursor_pos(&mut self) -> (f64, f64) {
        let stale = self
            .last_move_at
            .map(|t| t.elapsed() >= CURSOR_RESYNC_IDLE)
            .unwrap_or(true);
        if stale || self.exact_pos.is_none() {
            self.refresh_virtual_screen();
            let os_pos = self.os_cursor_pos();
            let pos = match self.exact_pos {
                Some(prev)
                    if (prev.0 - os_pos.0).abs() <= 1.0 && (prev.1 - os_pos.1).abs() <= 1.0 =>
                {
                    prev
                }
                _ => os_pos,
            };
            self.exact_pos = Some(pos);
            pos
        } else {
            self.exact_pos.unwrap()
        }
    }

    fn send_mouse(&self, flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: u32) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn send_abs_move(&self, x: f64, y: f64) {
        // Windows maps [0, 65535] across [0, vw) via floor(nx * vw / 65536); using pixel-center
        // (+0.5) * 65536 / vw prevents 1px edge and HiDPI multi-monitor rounding drift.
        let nx = if self.vw > 0 {
            let rel = (x - self.vx as f64).clamp(0.0, (self.vw - 1).max(0) as f64);
            (((rel + 0.5) * 65536.0) / self.vw as f64)
                .floor()
                .clamp(0.0, 65535.0) as i32
        } else {
            0
        };
        let ny = if self.vh > 0 {
            let rel = (y - self.vy as f64).clamp(0.0, (self.vh - 1).max(0) as f64);
            (((rel + 0.5) * 65536.0) / self.vh as f64)
                .floor()
                .clamp(0.0, 65535.0) as i32
        } else {
            0
        };
        self.send_mouse(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            nx,
            ny,
            0,
        );
    }

    fn send_keybd(&self, vk_code: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: if (flags & KEYEVENTF_UNICODE) != 0 {
                        0
                    } else {
                        vk_code
                    },
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe {
            SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
        }
    }

    fn send_vk(&self, vk_code: VIRTUAL_KEY, down: bool) {
        let mut flags: KEYBD_EVENT_FLAGS = 0;
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        if vk::is_extended(vk_code) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        self.send_keybd(vk_code, 0, flags);
    }

    fn btn_meta(btn: MouseBtn) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS, u8) {
        match btn {
            MouseBtn::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 1),
            MouseBtn::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 2),
            MouseBtn::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 4),
        }
    }

    fn update_mod_track(&mut self, k: Key, down: bool) {
        match k {
            Key::Cmd => self.held_mods.cmd = down,
            Key::Alt => self.held_mods.alt = down,
            Key::Ctrl => self.held_mods.ctrl = down,
            Key::Shift => self.held_mods.shift = down,
            _ => {}
        }
    }

    fn open_clipboard_with_retry() -> bool {
        // Other apps (Clipboard History, RDP, Chrome) frequently lock the clipboard for a few ms.
        for attempt in 0..5 {
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                return true;
            }
            if attempt < 4 {
                std::thread::sleep(Duration::from_millis(15));
            }
        }
        false
    }
}

impl InputBackend for WindowsBackend {
    fn move_rel(&mut self, dx: f64, dy: f64) -> anyhow::Result<()> {
        let (bx, by) = self.sync_cursor_pos();
        let max_x = (self.vx + self.vw - 1).max(self.vx) as f64;
        let max_y = (self.vy + self.vh - 1).max(self.vy) as f64;
        let nx = (bx + dx).clamp(self.vx as f64, max_x);
        let ny = (by + dy).clamp(self.vy as f64, max_y);
        self.exact_pos = Some((nx, ny));
        self.last_move_at = Some(Instant::now());
        self.send_abs_move(nx, ny);
        Ok(())
    }

    fn scroll(
        &mut self,
        phase: ScrollPhase,
        dx: f64,
        dy: f64,
        natural: bool,
    ) -> anyhow::Result<()> {
        if matches!(
            phase,
            ScrollPhase::MayBegin
                | ScrollPhase::Began
                | ScrollPhase::Ended
                | ScrollPhase::MomentumEnd
                | ScrollPhase::Cancelled
        ) {
            self.scroll_rem_x = 0.0;
            self.scroll_rem_y = 0.0;
        }

        // Client sends finger displacement (+dy = finger down, +dx = finger right).
        // Windows MOUSEEVENTF_WHEEL > 0 scrolls UP (content moves DOWN).
        // Windows MOUSEEVENTF_HWHEEL > 0 scrolls RIGHT (content moves LEFT).
        let sign_y = if natural { 1.0 } else { -1.0 };
        let sign_x = if natural { -1.0 } else { 1.0 };
        let total_y = self.scroll_rem_y + dy * SCROLL_WHEEL_PER_PX * sign_y;
        let total_x = self.scroll_rem_x + dx * SCROLL_WHEEL_PER_PX * sign_x;
        let iy = total_y.trunc() as i32;
        let ix = total_x.trunc() as i32;
        self.scroll_rem_y = total_y - (iy as f64);
        self.scroll_rem_x = total_x - (ix as f64);

        if ix != 0 {
            let clamped = ix.clamp(i16::MIN as i32, i16::MAX as i32);
            self.send_mouse(MOUSEEVENTF_HWHEEL, 0, 0, clamped as u32);
        }
        if iy != 0 {
            let clamped = iy.clamp(i16::MIN as i32, i16::MAX as i32);
            self.send_mouse(MOUSEEVENTF_WHEEL, 0, 0, clamped as u32);
        }
        Ok(())
    }

    fn button(&mut self, btn: MouseBtn, action: ButtonAction, count: u8) -> anyhow::Result<()> {
        let (down_flag, up_flag, bit) = Self::btn_meta(btn);
        match action {
            ButtonAction::Down => {
                self.held_buttons |= bit;
                self.send_mouse(down_flag, 0, 0, 0);
            }
            ButtonAction::Up => {
                self.held_buttons &= !bit;
                self.send_mouse(up_flag, 0, 0, 0);
            }
            ButtonAction::Click => {
                let clicks = count.max(1);
                for i in 0..clicks {
                    if i > 0 {
                        std::thread::sleep(Duration::from_millis(12));
                    }
                    self.send_mouse(down_flag, 0, 0, 0);
                    self.send_mouse(up_flag, 0, 0, 0);
                }
            }
        }
        Ok(())
    }

    fn pinch(&mut self, phase: ScrollPhase, delta_permille: i16) -> anyhow::Result<()> {
        if matches!(
            phase,
            ScrollPhase::MayBegin | ScrollPhase::Began | ScrollPhase::Ended | ScrollPhase::Cancelled
        ) {
            self.pinch_acc = 0;
        }
        self.pinch_acc += delta_permille as i32;
        let ctrl_was_held = self.held_mods.ctrl;
        while self.pinch_acc.abs() >= PINCH_STEP_PERMILLE {
            let step = if self.pinch_acc > 0 {
                self.pinch_acc -= PINCH_STEP_PERMILLE;
                WHEEL_DELTA
            } else {
                self.pinch_acc += PINCH_STEP_PERMILLE;
                -WHEEL_DELTA
            };
            if !ctrl_was_held {
                self.send_vk(vk::CONTROL, true);
            }
            self.send_mouse(MOUSEEVENTF_WHEEL, 0, 0, step as u32);
            if !ctrl_was_held {
                self.send_vk(vk::CONTROL, false);
            }
        }
        Ok(())
    }

    fn gesture(&mut self, action: &str) -> anyhow::Result<()> {
        match action {
            "mission_control" | "app_expose" => self.key_combo(&[Key::Cmd, Key::Tab]),
            "app_prev" => self.key_combo(&[Key::Alt, Key::Shift, Key::Tab]),
            "app_next" => self.key_combo(&[Key::Alt, Key::Tab]),
            "space_left" => self.key_combo(&[Key::Ctrl, Key::Cmd, Key::Left]),
            "space_right" => self.key_combo(&[Key::Ctrl, Key::Cmd, Key::Right]),
            "page_back" => self.key_combo(&[Key::Alt, Key::Left]),
            "page_forward" => self.key_combo(&[Key::Alt, Key::Right]),
            "show_desktop" => self.key_combo(&[Key::Cmd, Key::Char('d')]),
            "screenshot" => self.key_combo(&[Key::Cmd, Key::Shift, Key::Char('s')]),
            "lock_screen" => {
                unsafe {
                    let _ = LockWorkStation();
                }
                Ok(())
            }
            "display_sleep" => self.media(MediaAction::DisplaySleep),
            "app_switcher" | "look_up" | "none" | "" => Ok(()),
            other => {
                tracing::debug!("ignoring unknown gesture action: {other}");
                Ok(())
            }
        }
    }

    fn set_modifiers(&mut self, mods: ModifierState) -> anyhow::Result<()> {
        let pairs = [
            (Key::Cmd, self.held_mods.cmd, mods.cmd),
            (Key::Alt, self.held_mods.alt, mods.alt),
            (Key::Ctrl, self.held_mods.ctrl, mods.ctrl),
            (Key::Shift, self.held_mods.shift, mods.shift),
        ];
        for (k, cur, want) in pairs {
            if cur != want {
                self.key(k, want)?;
            }
        }
        Ok(())
    }

    fn key(&mut self, k: Key, down: bool) -> anyhow::Result<()> {
        let (code, needs_shift) =
            vk_of_key(k).ok_or_else(|| anyhow::anyhow!("unsupported key on Windows: {k:?}"))?;
        let auto_shift = needs_shift && !self.held_mods.shift;
        if down && auto_shift {
            self.send_vk(vk::SHIFT, true);
        }
        self.send_vk(code, down);
        if !down && auto_shift {
            self.send_vk(vk::SHIFT, false);
        }
        self.update_mod_track(k, down);
        Ok(())
    }

    fn text(&mut self, s: &str) -> anyhow::Result<()> {
        if s.is_empty() {
            return Ok(());
        }
        let normalized = s.replace("\r\n", "\n");
        for unit in normalized.encode_utf16() {
            if unit == 0x0A {
                self.send_vk(vk::RETURN, true);
                self.send_vk(vk::RETURN, false);
                continue;
            }
            self.send_keybd(0, unit, KEYEVENTF_UNICODE);
            self.send_keybd(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
        }
        Ok(())
    }

    fn media(&mut self, action: MediaAction) -> anyhow::Result<()> {
        match action {
            MediaAction::DisplaySleep => {
                let _ = self.release_all();
                unsafe {
                    // Non-blocking broadcast puts all attached HDMI/DP/built-in monitors into DPMS sleep.
                    if SendNotifyMessageW(
                        HWND_BROADCAST,
                        WM_SYSCOMMAND,
                        SC_MONITORPOWER as usize,
                        2,
                    ) == 0
                    {
                        anyhow::bail!("SendNotifyMessageW(SC_MONITORPOWER, OFF) failed");
                    }
                }
                return Ok(());
            }
            MediaAction::DisplayWake => {
                unsafe {
                    let _ = SendNotifyMessageW(
                        HWND_BROADCAST,
                        WM_SYSCOMMAND,
                        SC_MONITORPOWER as usize,
                        -1,
                    );
                }
                // Zero-delta relative move reliably wakes Windows display power state without shifting cursor.
                self.send_mouse(MOUSEEVENTF_MOVE, 0, 0, 0);
                return Ok(());
            }
            _ => {}
        }
        let code = match action {
            MediaAction::PlayPause => vk::MEDIA_PLAY_PAUSE,
            MediaAction::Next => vk::MEDIA_NEXT,
            MediaAction::Prev => vk::MEDIA_PREV,
            MediaAction::VolUp => vk::VOLUME_UP,
            MediaAction::VolDown => vk::VOLUME_DOWN,
            MediaAction::Mute => vk::VOLUME_MUTE,
            MediaAction::BrightUp => {
                let _ = self.brightness_tx.send(10);
                return Ok(());
            }
            MediaAction::BrightDown => {
                let _ = self.brightness_tx.send(-10);
                return Ok(());
            }
            MediaAction::DisplaySleep | MediaAction::DisplayWake => unreachable!(),
        };
        self.send_keybd(code, 0, KEYEVENTF_EXTENDEDKEY);
        self.send_keybd(code, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
        Ok(())
    }

    fn release_all(&mut self) -> anyhow::Result<()> {
        let held = self.held_buttons;
        self.held_buttons = 0;
        if (held & 1) != 0 {
            self.send_mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
        }
        if (held & 2) != 0 {
            self.send_mouse(MOUSEEVENTF_RIGHTUP, 0, 0, 0);
        }
        if (held & 4) != 0 {
            self.send_mouse(MOUSEEVENTF_MIDDLEUP, 0, 0, 0);
        }
        self.set_modifiers(ModifierState::default())?;
        self.scroll_rem_x = 0.0;
        self.scroll_rem_y = 0.0;
        self.pinch_acc = 0;
        Ok(())
    }

    fn clipboard_get(&self) -> anyhow::Result<String> {
        unsafe {
            if !Self::open_clipboard_with_retry() {
                anyhow::bail!("OpenClipboard failed");
            }
            let result = (|| -> anyhow::Result<String> {
                let handle = GetClipboardData(CF_UNICODETEXT);
                if handle.is_null() {
                    return Ok(String::new());
                }
                let ptr = GlobalLock(handle) as *const u16;
                if ptr.is_null() {
                    return Ok(String::new());
                }
                let mut len = 0usize;
                let max_units = MAX_CLIPBOARD_BYTES / 2;
                while len < max_units && *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let text = String::from_utf16_lossy(slice);
                let _ = GlobalUnlock(handle);
                Ok(text)
            })();
            let _ = CloseClipboard();
            result
        }
    }

    fn clipboard_set(&mut self, text: &str) -> anyhow::Result<()> {
        if text.len() > MAX_CLIPBOARD_BYTES {
            anyhow::bail!("clipboard payload exceeds 128 KB limit");
        }
        let mut units: Vec<u16> = text.encode_utf16().collect();
        units.push(0);
        let byte_len = units.len() * std::mem::size_of::<u16>();
        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
            if hmem.is_null() {
                anyhow::bail!("GlobalAlloc failed");
            }
            let dst = GlobalLock(hmem) as *mut u16;
            if dst.is_null() {
                let _ = GlobalFree(hmem);
                anyhow::bail!("GlobalLock failed");
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), dst, units.len());
            let _ = GlobalUnlock(hmem);

            if !Self::open_clipboard_with_retry() {
                let _ = GlobalFree(hmem);
                anyhow::bail!("OpenClipboard failed");
            }
            let _ = EmptyClipboard();
            let set = SetClipboardData(CF_UNICODETEXT, hmem as *mut c_void);
            let _ = CloseClipboard();
            if set.is_null() {
                let _ = GlobalFree(hmem);
                anyhow::bail!("SetClipboardData failed");
            }
        }
        Ok(())
    }

    fn clipboard_set_image(&mut self, mime: &str, bytes: &[u8]) -> anyhow::Result<()> {
        let canonical = crate::validate_image_payload(mime, bytes)?;
        let ext = if canonical == "image/png" { "png" } else { "jpg" };
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp_path = std::env::temp_dir().join(format!(
            "palm-clip-{}-{stamp}.{ext}",
            std::process::id()
        ));
        std::fs::write(&tmp_path, bytes)?;
        let status = std::process::Command::new("powershell.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-STA",
                "-Command",
                "Add-Type -AssemblyName System.Windows.Forms; Add-Type -AssemblyName System.Drawing; $img = [System.Drawing.Image]::FromFile($env:PALM_CLIP_IMG); try { [System.Windows.Forms.Clipboard]::SetImage($img) } finally { $img.Dispose() }",
            ])
            .env("PALM_CLIP_IMG", &tmp_path)
            .status();
        let _ = std::fs::remove_file(&tmp_path);
        match status {
            Ok(s) if s.success() => Ok(()),
            Ok(s) => anyhow::bail!("powershell clipboard image failed: {s}"),
            Err(e) => anyhow::bail!("failed to launch powershell for image clipboard: {e}"),
        }
    }

    fn open_url(&self, url: &str) -> anyhow::Result<()> {
        let safe = crate::validate_http_url(url)?;
        // Native ShellExecuteW opens default browser directly with zero helper process and handles
        // query strings containing `&` / `%` reliably.
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = safe.encode_utf16().chain(std::iter::once(0)).collect();
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            ) as isize
        };
        if rc <= 32 {
            anyhow::bail!("open url failed (ShellExecuteW code {rc})");
        }
        Ok(())
    }

    fn trusted(&self) -> bool {
        // Windows UIPI cannot be reliably queried ahead of time; elevated windows require Run as Administrator.
        true
    }
}

// ---------------------------------------------------------------------------
// Live Windows Core Audio Media / Volume / Mute Query (COM, zero subprocesses)
// ---------------------------------------------------------------------------

const IID_IMM_DEVICE_ENUMERATOR: GUID =
    GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
const IID_IAUDIO_ENDPOINT_VOLUME: GUID =
    GUID::from_u128(0x5cdf2c82_841e_4546_9722_0cf74078229a);
const IID_IAUDIO_METER_INFORMATION: GUID =
    GUID::from_u128(0xc02216f6_8c67_4b5b_9d00_d008e73e0064);

unsafe fn com_release(ptr: *mut c_void) {
    if !ptr.is_null() {
        let vtbl = unsafe { *(ptr as *const *const *const c_void) };
        let release: unsafe extern "system" fn(*mut c_void) -> u32 =
            unsafe { std::mem::transmute(*vtbl.add(2)) };
        unsafe {
            release(ptr);
        }
    }
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalNowPlaying {
    #[serde(default)]
    app_name: String,
    #[serde(default)]
    playing: bool,
    #[serde(default)]
    has_music: bool,
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
}

fn read_musicfree_now_playing() -> Option<LocalNowPlaying> {
    let appdata = std::env::var_os("APPDATA")?;
    let path = std::path::PathBuf::from(appdata)
        .join("musicfree-desktop")
        .join("now-playing.json");
    // Ignore stale files (> 12 hours old) if app exited uncleanly.
    let meta = std::fs::metadata(&path).ok()?;
    if let Ok(modified) = meta.modified() {
        if let Ok(age) = modified.elapsed() {
            if age > Duration::from_secs(12 * 3600) {
                return None;
            }
        }
    }
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<LocalNowPlaying>(&raw).ok()
}

pub fn query_media_state() -> MediaState {
    let mut state = MediaState::default();

    unsafe {
        let hr_init = CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
        let should_uninit = hr_init >= 0; // S_OK (0) or S_FALSE (1); RPC_E_CHANGED_MODE (<0) means already STA.

        let mut enumerator: *mut c_void = std::ptr::null_mut();
        let hr = CoCreateInstance(
            &MMDeviceEnumerator,
            std::ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IMM_DEVICE_ENUMERATOR,
            &mut enumerator,
        );
        if hr >= 0 && !enumerator.is_null() {
            let enum_vtbl = *(enumerator as *const *const *const c_void);
            let get_default: unsafe extern "system" fn(
                *mut c_void,
                i32,
                i32,
                *mut *mut c_void,
            ) -> i32 = std::mem::transmute(*enum_vtbl.add(4));
            let mut device: *mut c_void = std::ptr::null_mut();
            if get_default(enumerator, eRender, eConsole, &mut device) >= 0 && !device.is_null() {
                let dev_vtbl = *(device as *const *const *const c_void);
                let activate: unsafe extern "system" fn(
                    *mut c_void,
                    *const GUID,
                    u32,
                    *mut c_void,
                    *mut *mut c_void,
                ) -> i32 = std::mem::transmute(*dev_vtbl.add(3));

                // 1) Volume & Mute via IAudioEndpointVolume
                let mut ep_vol: *mut c_void = std::ptr::null_mut();
                if activate(
                    device,
                    &IID_IAUDIO_ENDPOINT_VOLUME,
                    CLSCTX_ALL,
                    std::ptr::null_mut(),
                    &mut ep_vol,
                ) >= 0
                    && !ep_vol.is_null()
                {
                    let vol_vtbl = *(ep_vol as *const *const *const c_void);
                    let get_vol: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32 =
                        std::mem::transmute(*vol_vtbl.add(9));
                    let get_mute: unsafe extern "system" fn(*mut c_void, *mut i32) -> i32 =
                        std::mem::transmute(*vol_vtbl.add(15));
                    let mut level: f32 = 0.0;
                    if get_vol(ep_vol, &mut level) >= 0 {
                        state.volume = Some((level.clamp(0.0, 1.0) * 100.0).round() as u8);
                    }
                    let mut muted: i32 = 0;
                    if get_mute(ep_vol, &mut muted) >= 0 {
                        state.muted = muted != 0;
                    }
                    com_release(ep_vol);
                }

                // 2) Active audio playback detection via IAudioMeterInformation::GetPeakValue
                let mut meter: *mut c_void = std::ptr::null_mut();
                if activate(
                    device,
                    &IID_IAUDIO_METER_INFORMATION,
                    CLSCTX_ALL,
                    std::ptr::null_mut(),
                    &mut meter,
                ) >= 0
                    && !meter.is_null()
                {
                    let meter_vtbl = *(meter as *const *const *const c_void);
                    let get_peak: unsafe extern "system" fn(*mut c_void, *mut f32) -> i32 =
                        std::mem::transmute(*meter_vtbl.add(3));
                    let mut peak: f32 = 0.0;
                    if get_peak(meter, &mut peak) >= 0 && peak > 0.001 {
                        state.is_playing = true;
                    }
                    com_release(meter);
                }

                com_release(device);
            }
            com_release(enumerator);
        }

        if should_uninit {
            CoUninitialize();
        }
    }

    if let Some(mf) = read_musicfree_now_playing() {
        let app = mf.app_name.trim();
        let app_name = if app.is_empty() {
            "MusicFreeDesktop".to_string()
        } else {
            app.to_string()
        };
        if mf.playing {
            state.is_playing = true;
            state.app_name = Some(app_name);
            let t = mf.title.trim();
            if !t.is_empty() {
                state.title = Some(t.to_string());
            }
            let a = mf.artist.trim();
            if !a.is_empty() {
                state.artist = Some(a.to_string());
            }
        } else if mf.has_music && !state.is_playing {
            state.app_name = Some(app_name);
            let t = mf.title.trim();
            if !t.is_empty() {
                state.title = Some(t.to_string());
            }
            let a = mf.artist.trim();
            if !a.is_empty() {
                state.artist = Some(a.to_string());
            }
        }
    }

    state
}
