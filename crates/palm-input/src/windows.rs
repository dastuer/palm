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
use std::time::{Duration, Instant};

use palm_protocol::{ButtonAction, MediaAction, ModifierState, MouseBtn, ScrollPhase};
use windows_sys::Win32::Foundation::{GlobalFree, POINT};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Shutdown::LockWorkStation;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    VIRTUAL_KEY,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, HWND_BROADCAST, SC_MONITORPOWER, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SendNotifyMessageW,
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
}

impl Drop for WindowsBackend {
    fn drop(&mut self) {
        let _ = self.release_all();
    }
}

impl WindowsBackend {
    pub fn new() -> Self {
        unsafe {
            let _ = SetProcessDPIAware();
        }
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
        };
        backend.refresh_virtual_screen();
        tracing::info!(
            vx = backend.vx,
            vy = backend.vy,
            vw = backend.vw,
            vh = backend.vh,
            "input backend: Windows SendInput (DPI-aware)"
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
        let nx = if self.vw > 1 {
            (((x - self.vx as f64).clamp(0.0, (self.vw - 1) as f64) * 65535.0)
                / (self.vw - 1) as f64)
                .round() as i32
        } else {
            0
        };
        let ny = if self.vh > 1 {
            (((y - self.vy as f64).clamp(0.0, (self.vh - 1) as f64) * 65535.0)
                / (self.vh - 1) as f64)
                .round() as i32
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
            MediaAction::BrightUp | MediaAction::BrightDown => {
                tracing::debug!("brightness keys are not supported via Win32 SendInput");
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
            if OpenClipboard(std::ptr::null_mut()) == 0 {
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

            if OpenClipboard(std::ptr::null_mut()) == 0 {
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
            .args([
                "-NoProfile",
                "-NonInteractive",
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
        // Pass URL directly to url.dll without cmd.exe shell interpretation.
        let status = std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", &safe])
            .status()?;
        if !status.success() {
            anyhow::bail!("open url failed: {status}");
        }
        Ok(())
    }

    fn trusted(&self) -> bool {
        // Windows UIPI cannot be reliably queried ahead of time; elevated windows require Run as Administrator.
        true
    }
}
