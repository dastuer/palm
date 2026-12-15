//! Production-grade macOS input injection backend (CoreGraphics + AppKit NSEvent + Clipboard).
//!
//! Key improvements over v1:
//! - True NX media & brightness keys via `NSEvent` `NSSystemDefined` (subtype 8) -> `CGEventPost`
//! - Automatic multi-click tracking (`kCGMouseEventClickState` 1/2/3) so double/triple tap works natively
//! - Modifier flags attached to ALL mouse, drag, and scroll events (Cmd+Click, Shift+Click, Opt+Drag)
//! - Sub-pixel cursor tracking reconciled with physical mouse movement + dynamic multi-display clamping
//! - Native continuous pixel scroll with `CGScrollPhase` & `CGMomentumScrollPhase`
//! - Smart pinch-to-zoom (`Cmd` + `=`/`-` steps) that actually zooms macOS apps
//! - Fixed multiline Unicode text injection without trailing Enter
//! - Guaranteed `release_all()` cleanup so disconnect/pause never leaves stuck buttons or modifiers

use std::ffi::c_void;
use std::io::Write;
use std::os::raw::{c_int, c_uchar, c_uint};
use std::process::{Command, Stdio};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::{CFString, CFStringRef};
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_foundation::NSPoint;
use palm_protocol::{ButtonAction, MediaAction, MediaState, ModifierState, MouseBtn, ScrollPhase};

use crate::{InputBackend, Key};

// ---------------------------------------------------------------------------
// CoreGraphics / ApplicationServices FFI
// ---------------------------------------------------------------------------

type CGEventRef = *mut c_void;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGSize {
    w: f64,
    h: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

impl CGRect {
    fn contains(&self, p: CGPoint) -> bool {
        p.x >= self.origin.x
            && p.x <= self.origin.x + self.size.w - 1.0
            && p.y >= self.origin.y
            && p.y <= self.origin.y + self.size.h - 1.0
    }

    fn clamp(&self, p: CGPoint) -> CGPoint {
        let max_x = (self.origin.x + self.size.w - 1.0).max(self.origin.x);
        let max_y = (self.origin.y + self.size.h - 1.0).max(self.origin.y);
        CGPoint {
            x: p.x.clamp(self.origin.x, max_x),
            y: p.y.clamp(self.origin.y, max_y),
        }
    }
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceCreate(state_id: c_int) -> *mut c_void;
    fn CGEventCreate(source: *const c_void) -> CGEventRef;
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGEventCreateMouseEvent(
        source: *const c_void,
        mouse_type: c_uint,
        pos: CGPoint,
        button: c_uint,
    ) -> CGEventRef;
    fn CGEventPost(tap: c_uint, event: CGEventRef);
    fn CGEventSetIntegerValueField(event: CGEventRef, field: c_uint, value: i64);
    fn CGEventSetType(event: CGEventRef, t: c_uint);
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventCreateScrollWheelEvent(
        source: *const c_void,
        units: c_uint,
        wheel_count: c_uint,
        wheel1: i32,
        ...
    ) -> CGEventRef;
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        keycode: u16,
        keydown: bool,
    ) -> CGEventRef;
    fn CGEventKeyboardSetUnicodeString(event: CGEventRef, len: usize, string: *const u16);
    fn CGGetActiveDisplayList(max: c_uint, displays: *mut c_uint, count: *mut c_uint) -> c_int;
    fn CGDisplayBounds(display: c_uint) -> CGRect;
    fn CGDisplayRegisterReconfigurationCallback(
        callback: extern "C" fn(c_uint, c_uint, *mut c_void),
        user_info: *mut c_void,
    ) -> c_int;
    fn CGDisplayRemoveReconfigurationCallback(
        callback: extern "C" fn(c_uint, c_uint, *mut c_void),
        user_info: *mut c_void,
    ) -> c_int;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> c_uchar;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> c_uchar;
}

pub fn is_process_trusted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

mod cg {
    pub const HID_EVENT_TAP: u32 = 0;
    pub const EVENT_SOURCE_HID_SYSTEM_STATE: i32 = 1;

    pub const EVENT_LEFT_DOWN: u32 = 1;
    pub const EVENT_LEFT_UP: u32 = 2;
    pub const EVENT_RIGHT_DOWN: u32 = 3;
    pub const EVENT_RIGHT_UP: u32 = 4;
    pub const EVENT_MOUSE_MOVED: u32 = 5;
    pub const EVENT_LEFT_DRAGGED: u32 = 6;
    pub const EVENT_RIGHT_DRAGGED: u32 = 7;
    pub const EVENT_FLAGS_CHANGED: u32 = 12;
    pub const EVENT_OTHER_DOWN: u32 = 25;
    pub const EVENT_OTHER_UP: u32 = 26;
    pub const EVENT_OTHER_DRAGGED: u32 = 27;

    pub const SCROLL_UNIT_PIXEL: u32 = 0;
    pub const FIELD_CLICK_STATE: u32 = 1;
    pub const FIELD_MOUSE_DELTA_X: u32 = 4;
    pub const FIELD_MOUSE_DELTA_Y: u32 = 5;
    pub const FIELD_SCROLL_IS_CONTINUOUS: u32 = 88;
    pub const FIELD_SCROLL_PHASE: u32 = 99;
    pub const FIELD_SCROLL_MOMENTUM_PHASE: u32 = 123;

    pub const MB_LEFT: u32 = 0;
    pub const MB_RIGHT: u32 = 1;
    pub const MB_CENTER: u32 = 2;

    pub const FLAG_SHIFT: u64 = 1 << 17;
    pub const FLAG_CTRL: u64 = 1 << 18;
    pub const FLAG_ALT: u64 = 1 << 19;
    pub const FLAG_CMD: u64 = 1 << 20;
    pub const FLAG_NUMPAD: u64 = 1 << 21;
    pub const FLAG_FN: u64 = 1 << 23;

    // CGScrollPhase values
    pub const PHASE_NONE: i64 = 0;
    pub const PHASE_BEGAN: i64 = 1;
    pub const PHASE_CHANGED: i64 = 2;
    pub const PHASE_ENDED: i64 = 4;
    pub const PHASE_CANCELLED: i64 = 8;
    pub const PHASE_MAY_BEGIN: i64 = 128;

    // CGMomentumScrollPhase values
    pub const MOMENTUM_NONE: i64 = 0;
    pub const MOMENTUM_BEGIN: i64 = 1;
    pub const MOMENTUM_CONTINUE: i64 = 2;
    pub const MOMENTUM_END: i64 = 3;
}

/// kVK_* virtual keycodes (HIToolbox/Events.h, ANSI US layout).
/// Returns `(keycode, needs_shift)`.
fn keycode_of(k: Key) -> Option<(u16, bool)> {
    let plain = |code: u16| Some((code, false));
    let shifted = |code: u16| Some((code, true));
    match k {
        Key::Cmd => plain(0x37),
        Key::Shift => plain(0x38),
        Key::Caps => plain(0x39),
        Key::Alt => plain(0x3A),
        Key::Ctrl => plain(0x3B),
        Key::Fn => plain(0x3F),
        Key::Enter => plain(0x24),
        Key::Esc => plain(0x35),
        Key::Tab => plain(0x30),
        Key::Space => plain(0x31),
        Key::Backspace => plain(0x33),
        Key::Del => plain(0x75),
        Key::Home => plain(0x73),
        Key::End => plain(0x77),
        Key::PageUp => plain(0x74),
        Key::PageDown => plain(0x79),
        Key::Up => plain(0x7E),
        Key::Down => plain(0x7D),
        Key::Left => plain(0x7B),
        Key::Right => plain(0x7C),
        Key::F(n) => match n {
            1 => plain(0x7A),
            2 => plain(0x78),
            3 => plain(0x63),
            4 => plain(0x76),
            5 => plain(0x60),
            6 => plain(0x61),
            7 => plain(0x62),
            8 => plain(0x64),
            9 => plain(0x65),
            10 => plain(0x6D),
            11 => plain(0x67),
            12 => plain(0x6F),
            _ => None,
        },
        Key::Char(c) => match c {
            'a' => plain(0x00),
            'A' => shifted(0x00),
            's' => plain(0x01),
            'S' => shifted(0x01),
            'd' => plain(0x02),
            'D' => shifted(0x02),
            'f' => plain(0x03),
            'F' => shifted(0x03),
            'h' => plain(0x04),
            'H' => shifted(0x04),
            'g' => plain(0x05),
            'G' => shifted(0x05),
            'z' => plain(0x06),
            'Z' => shifted(0x06),
            'x' => plain(0x07),
            'X' => shifted(0x07),
            'c' => plain(0x08),
            'C' => shifted(0x08),
            'v' => plain(0x09),
            'V' => shifted(0x09),
            'b' => plain(0x0B),
            'B' => shifted(0x0B),
            'q' => plain(0x0C),
            'Q' => shifted(0x0C),
            'w' => plain(0x0D),
            'W' => shifted(0x0D),
            'e' => plain(0x0E),
            'E' => shifted(0x0E),
            'r' => plain(0x0F),
            'R' => shifted(0x0F),
            'y' => plain(0x10),
            'Y' => shifted(0x10),
            't' => plain(0x11),
            'T' => shifted(0x11),
            '1' => plain(0x12),
            '!' => shifted(0x12),
            '2' => plain(0x13),
            '@' => shifted(0x13),
            '3' => plain(0x14),
            '#' => shifted(0x14),
            '4' => plain(0x15),
            '$' => shifted(0x15),
            '6' => plain(0x16),
            '^' => shifted(0x16),
            '5' => plain(0x17),
            '%' => shifted(0x17),
            '=' => plain(0x18),
            '+' => shifted(0x18),
            '9' => plain(0x19),
            '(' => shifted(0x19),
            '7' => plain(0x1A),
            '&' => shifted(0x1A),
            '-' => plain(0x1B),
            '_' => shifted(0x1B),
            '8' => plain(0x1C),
            '*' => shifted(0x1C),
            '0' => plain(0x1D),
            ')' => shifted(0x1D),
            ']' => plain(0x1E),
            '}' => shifted(0x1E),
            'o' => plain(0x1F),
            'O' => shifted(0x1F),
            'u' => plain(0x20),
            'U' => shifted(0x20),
            '[' => plain(0x21),
            '{' => shifted(0x21),
            'i' => plain(0x22),
            'I' => shifted(0x22),
            'p' => plain(0x23),
            'P' => shifted(0x23),
            'l' => plain(0x25),
            'L' => shifted(0x25),
            'j' => plain(0x26),
            'J' => shifted(0x26),
            '\'' => plain(0x27),
            '"' => shifted(0x27),
            'k' => plain(0x28),
            'K' => shifted(0x28),
            ';' => plain(0x29),
            ':' => shifted(0x29),
            '\\' => plain(0x2A),
            '|' => shifted(0x2A),
            ',' => plain(0x2B),
            '<' => shifted(0x2B),
            '/' => plain(0x2C),
            '?' => shifted(0x2C),
            'n' => plain(0x2D),
            'N' => shifted(0x2D),
            'm' => plain(0x2E),
            'M' => shifted(0x2E),
            '.' => plain(0x2F),
            '>' => shifted(0x2F),
            '`' => plain(0x32),
            '~' => shifted(0x32),
            _ => None,
        },
    }
}

fn modifier_flag(k: Key) -> Option<u64> {
    Some(match k {
        Key::Cmd => cg::FLAG_CMD,
        Key::Shift => cg::FLAG_SHIFT,
        Key::Alt => cg::FLAG_ALT,
        Key::Ctrl => cg::FLAG_CTRL,
        Key::Fn => cg::FLAG_FN,
        _ => return None,
    })
}

/// Inherent hardware modifier flags required by macOS WindowServer/symbolic hotkeys
/// (e.g. Mission Control / Spaces `Ctrl+Arrow` expects `maskSecondaryFn | maskNumericPad`,
/// and `F1`–`F12` / navigation keys expect `maskSecondaryFn`).
fn inherent_key_flags(k: Key) -> u64 {
    match k {
        Key::Up | Key::Down | Key::Left | Key::Right => cg::FLAG_FN | cg::FLAG_NUMPAD,
        Key::F(_) | Key::Home | Key::End | Key::PageUp | Key::PageDown | Key::Del => cg::FLAG_FN,
        _ => 0,
    }
}

/// IOKit hidsystem/ev_keymap.h NX_KEYTYPE_* constants.
fn nx_media_keytype(action: MediaAction) -> Option<isize> {
    Some(match action {
        MediaAction::VolUp => 0,
        MediaAction::VolDown => 1,
        MediaAction::BrightUp => 2,
        MediaAction::BrightDown => 3,
        MediaAction::Mute => 7,
        MediaAction::PlayPause => 16,
        MediaAction::Next => 17,
        MediaAction::Prev => 18,
        MediaAction::DisplaySleep | MediaAction::DisplayWake => return None,
    })
}

/// Put all attached macOS displays (built-in, HDMI, DisplayPort, USB-C) to sleep
/// without putting the Mac host itself to sleep.
fn macos_display_sleep() -> anyhow::Result<()> {
    let status = Command::new("/usr/bin/pmset")
        .arg("displaysleepnow")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        anyhow::bail!("pmset displaysleepnow failed: {status}");
    }
    Ok(())
}

/// Declare brief user activity via IOKit (`caffeinate -u -t 1`) to reliably wake
/// built-in and external HDMI/DP displays on both Apple Silicon and Intel Macs.
fn macos_display_wake() -> anyhow::Result<()> {
    let mut child = Command::new("/usr/bin/caffeinate")
        .args(["-u", "-t", "1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn query_displays() -> Vec<CGRect> {
    unsafe {
        let mut ids = [0u32; 16];
        let mut count: u32 = 0;
        if CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut count) == 0 && count > 0 {
            ids[..count as usize]
                .iter()
                .map(|&id| CGDisplayBounds(id))
                .collect()
        } else {
            vec![CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: CGSize {
                    w: 1440.0,
                    h: 900.0,
                },
            }]
        }
    }
}

extern "C" fn display_reconfig_cb(_display: c_uint, _flags: c_uint, user_info: *mut c_void) {
    if user_info.is_null() {
        return;
    }
    let displays = unsafe { &*(user_info as *const RwLock<Vec<CGRect>>) };
    if let Ok(mut guard) = displays.write() {
        *guard = query_displays();
        tracing::info!(count = guard.len(), "display layout refreshed");
    }
}

struct ClickMemory {
    btn: MouseBtn,
    at: Instant,
    pos: CGPoint,
    count: i64,
}

const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(450);
const DOUBLE_CLICK_RADIUS_SQ: f64 = 36.0; // 6px radius
const CURSOR_RESYNC_IDLE: Duration = Duration::from_millis(120);
const PINCH_STEP_PERMILLE: i32 = 85;
const MAX_CLIPBOARD_BYTES: usize = 128 * 1024;

pub struct MacBackend {
    displays: Arc<RwLock<Vec<CGRect>>>,
    /// Pointer passed to CGDisplayRegisterReconfigurationCallback so we can cleanly unregister on Drop.
    display_cb_ptr: *const RwLock<Vec<CGRect>>,
    /// Reusable HID event source (avoids per-event source state lookup).
    event_source: *mut c_void,

    /// Currently active modifier flags applied to keyboard, mouse, and scroll events.
    mod_flags: u64,
    /// Bitmask of held mouse buttons: bit 0 = Left, bit 1 = Right, bit 2 = Middle.
    held_buttons: u8,

    /// Sub-pixel virtual cursor position reconciled with OS cursor after idle gaps.
    exact_pos: Option<CGPoint>,
    /// Timestamp of last posted cursor movement (prevents async WindowServer snap-back during continuous motion).
    last_move_at: Option<Instant>,
    /// Sub-pixel remainders for smooth scrolling.
    scroll_rem_x: f64,
    scroll_rem_y: f64,
    /// Accumulated pinch permille for discrete Cmd +/- zoom steps.
    pinch_acc: i32,
    /// Multi-click memory for automatic clickState (1, 2, 3) calculation.
    last_click: Option<ClickMemory>,
}

// SAFETY: MacBackend is exclusively accessed behind a Mutex; raw callback ptr points to Arc-owned RwLock.
unsafe impl Send for MacBackend {}

impl Drop for MacBackend {
    fn drop(&mut self) {
        let _ = self.release_all();
        unsafe {
            if !self.event_source.is_null() {
                CFRelease(self.event_source);
            }
            CGDisplayRemoveReconfigurationCallback(
                display_reconfig_cb,
                self.display_cb_ptr as *mut c_void,
            );
            // Balance the Arc::into_raw refcount taken in new().
            let _ = Arc::from_raw(self.display_cb_ptr);
        }
    }
}

impl MacBackend {
    pub fn new() -> Self {
        let displays = Arc::new(RwLock::new(query_displays()));
        let cb_ptr = Arc::into_raw(Arc::clone(&displays));
        let event_source = unsafe {
            CGDisplayRegisterReconfigurationCallback(display_reconfig_cb, cb_ptr as *mut c_void);
            CGEventSourceCreate(cg::EVENT_SOURCE_HID_SYSTEM_STATE)
        };
        Self {
            displays,
            display_cb_ptr: cb_ptr,
            event_source,
            mod_flags: 0,
            held_buttons: 0,
            exact_pos: None,
            last_move_at: None,
            scroll_rem_x: 0.0,
            scroll_rem_y: 0.0,
            pinch_acc: 0,
            last_click: None,
        }
    }

    fn sync_cursor_pos(&mut self) -> CGPoint {
        let stale = self
            .last_move_at
            .map(|t| t.elapsed() >= CURSOR_RESYNC_IDLE)
            .unwrap_or(true);
        if stale || self.exact_pos.is_none() {
            let os_pos = self.os_cursor_pos();
            let pos = match self.exact_pos {
                Some(prev)
                    if (prev.x - os_pos.x).abs() <= 1.0 && (prev.y - os_pos.y).abs() <= 1.0 =>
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

    fn os_cursor_pos(&self) -> CGPoint {
        unsafe {
            let ev = CGEventCreate(std::ptr::null());
            if ev.is_null() {
                return CGPoint::default();
            }
            let p = CGEventGetLocation(ev);
            CFRelease(ev);
            p
        }
    }

    /// Clamp a target point to the union of active displays without falling into non-rectangular dead space.
    /// Zero heap allocation per call (borrows the cached display slice directly under read lock).
    fn clamp_to_displays(&self, target: CGPoint) -> CGPoint {
        let Ok(list) = self.displays.read() else {
            return target;
        };
        if list.is_empty() {
            return target;
        }
        if list.iter().any(|r| r.contains(target)) {
            return target;
        }
        let mut best = list[0].clamp(target);
        let mut best_dist = dist_sq(target, best);
        for rect in &list[1..] {
            let cand = rect.clamp(target);
            let d = dist_sq(target, cand);
            if d < best_dist {
                best = cand;
                best_dist = d;
            }
        }
        best
    }

    fn post_mouse(&self, etype: u32, pos: CGPoint, button: u32, click_state: i64) {
        self.post_mouse_delta(etype, pos, button, click_state, 0, 0);
    }

    fn post_mouse_delta(
        &self,
        etype: u32,
        pos: CGPoint,
        button: u32,
        click_state: i64,
        delta_x: i64,
        delta_y: i64,
    ) {
        unsafe {
            let ev = CGEventCreateMouseEvent(self.event_source, etype, pos, button);
            if ev.is_null() {
                return;
            }
            CGEventSetIntegerValueField(ev, cg::FIELD_CLICK_STATE, click_state.max(1));
            if delta_x != 0 {
                CGEventSetIntegerValueField(ev, cg::FIELD_MOUSE_DELTA_X, delta_x);
            }
            if delta_y != 0 {
                CGEventSetIntegerValueField(ev, cg::FIELD_MOUSE_DELTA_Y, delta_y);
            }
            if self.mod_flags != 0 {
                CGEventSetFlags(ev, self.mod_flags);
            }
            CGEventPost(cg::HID_EVENT_TAP, ev);
            CFRelease(ev);
        }
    }

    fn btn_bit(btn: MouseBtn) -> u8 {
        match btn {
            MouseBtn::Left => 1 << 0,
            MouseBtn::Right => 1 << 1,
            MouseBtn::Middle => 1 << 2,
        }
    }

    fn btn_meta(btn: MouseBtn) -> (u32, u32, u32) {
        match btn {
            MouseBtn::Left => (cg::EVENT_LEFT_DOWN, cg::EVENT_LEFT_UP, cg::MB_LEFT),
            MouseBtn::Right => (cg::EVENT_RIGHT_DOWN, cg::EVENT_RIGHT_UP, cg::MB_RIGHT),
            MouseBtn::Middle => (cg::EVENT_OTHER_DOWN, cg::EVENT_OTHER_UP, cg::MB_CENTER),
        }
    }

    fn next_click_state(&mut self, btn: MouseBtn, pos: CGPoint) -> i64 {
        let now = Instant::now();
        let next = match &self.last_click {
            Some(prev)
                if prev.btn == btn
                    && now.duration_since(prev.at) <= DOUBLE_CLICK_WINDOW
                    && dist_sq(prev.pos, pos) <= DOUBLE_CLICK_RADIUS_SQ =>
            {
                (prev.count + 1).min(3)
            }
            _ => 1,
        };
        self.last_click = Some(ClickMemory {
            btn,
            at: now,
            pos,
            count: next,
        });
        next
    }

    /// Post a genuine macOS NX system-defined auxiliary key event (Volume, Brightness, Media).
    fn post_nx_media_key(&self, keytype: isize, down: bool) -> anyhow::Result<()> {
        let state_flag: isize = if down { 0x0a } else { 0x0b };
        let data1: isize = (keytype << 16) | (state_flag << 8);
        let flags: usize = if down { 0x0a00 } else { 0x0b00 };

        objc2::rc::autoreleasepool(|_| unsafe {
            let cls = class!(NSEvent);
            // NSEventTypeSystemDefined = 14, subtype = 8 (NX_SUBTYPE_AUX_CONTROL_BUTTONS)
            let ns_ev: *mut AnyObject = msg_send![
                cls,
                otherEventWithType: 14usize,
                location: NSPoint::new(0.0, 0.0),
                modifierFlags: flags,
                timestamp: 0.0f64,
                windowNumber: 0isize,
                context: std::ptr::null::<AnyObject>(),
                subtype: 8i16,
                data1: data1,
                data2: -1isize
            ];
            if ns_ev.is_null() {
                anyhow::bail!("NSEvent otherEventWithType returned null");
            }
            let cg_ev: CGEventRef = msg_send![ns_ev, CGEvent];
            if cg_ev.is_null() {
                anyhow::bail!("NSEvent.CGEvent returned null");
            }
            CGEventPost(cg::HID_EVENT_TAP, cg_ev);
            Ok(())
        })
    }

    fn text_chunk(&self, s: &str) -> anyhow::Result<()> {
        let units: Vec<u16> = s.encode_utf16().collect();
        for chunk in units.chunks(20) {
            unsafe {
                for down in [true, false] {
                    let ev = CGEventCreateKeyboardEvent(std::ptr::null(), 0, down);
                    if ev.is_null() {
                        anyhow::bail!("CGEventCreateKeyboardEvent failed");
                    }
                    CGEventKeyboardSetUnicodeString(ev, chunk.len(), chunk.as_ptr());
                    // Clear modifier flags during raw Unicode text injection so sticky modifiers don't scramble text.
                    CGEventSetFlags(ev, 0);
                    CGEventPost(cg::HID_EVENT_TAP, ev);
                    CFRelease(ev);
                }
            }
        }
        Ok(())
    }
}

fn dist_sq(a: CGPoint, b: CGPoint) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy
}

impl InputBackend for MacBackend {
    fn move_rel(&mut self, dx: f64, dy: f64) -> anyhow::Result<()> {
        let base = self.sync_cursor_pos();
        let next = self.clamp_to_displays(CGPoint {
            x: base.x + dx,
            y: base.y + dy,
        });
        let delta_x = (next.x.round() - base.x.round()) as i64;
        let delta_y = (next.y.round() - base.y.round()) as i64;
        self.exact_pos = Some(next);
        self.last_move_at = Some(Instant::now());

        let (etype, btn) = if (self.held_buttons & 1) != 0 {
            (cg::EVENT_LEFT_DRAGGED, cg::MB_LEFT)
        } else if (self.held_buttons & 2) != 0 {
            (cg::EVENT_RIGHT_DRAGGED, cg::MB_RIGHT)
        } else if (self.held_buttons & 4) != 0 {
            (cg::EVENT_OTHER_DRAGGED, cg::MB_CENTER)
        } else {
            (cg::EVENT_MOUSE_MOVED, cg::MB_LEFT)
        };
        self.post_mouse_delta(etype, next, btn, 1, delta_x, delta_y);
        Ok(())
    }

    fn scroll(
        &mut self,
        phase: ScrollPhase,
        dx: f64,
        dy: f64,
        natural: bool,
    ) -> anyhow::Result<()> {
        // Reset sub-pixel remainders on gesture boundaries.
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

        // CoreGraphics pixel scroll sign:
        // wheel1 > 0 => content moves DOWN (scrolls toward top)
        // wheel2 > 0 => content moves RIGHT (scrolls toward left)
        // Client sends finger displacement (+dy = finger down, +dx = finger right).
        let sign = if natural { 1.0 } else { -1.0 };
        let total_x = self.scroll_rem_x + dx * sign;
        let total_y = self.scroll_rem_y + dy * sign;
        let ix = total_x.trunc() as i32;
        let iy = total_y.trunc() as i32;
        self.scroll_rem_x = total_x - (ix as f64);
        self.scroll_rem_y = total_y - (iy as f64);

        let is_boundary = matches!(
            phase,
            ScrollPhase::MayBegin
                | ScrollPhase::Began
                | ScrollPhase::Ended
                | ScrollPhase::MomentumBegin
                | ScrollPhase::MomentumEnd
                | ScrollPhase::Cancelled
        );
        if ix == 0 && iy == 0 && !is_boundary {
            return Ok(());
        }

        let (cg_phase, cg_momentum) = match phase {
            ScrollPhase::MayBegin => (cg::PHASE_MAY_BEGIN, cg::MOMENTUM_NONE),
            ScrollPhase::Began => (cg::PHASE_BEGAN, cg::MOMENTUM_NONE),
            ScrollPhase::Changed => (cg::PHASE_CHANGED, cg::MOMENTUM_NONE),
            ScrollPhase::Ended => (cg::PHASE_ENDED, cg::MOMENTUM_NONE),
            ScrollPhase::MomentumBegin => (cg::PHASE_NONE, cg::MOMENTUM_BEGIN),
            ScrollPhase::MomentumChanged => (cg::PHASE_NONE, cg::MOMENTUM_CONTINUE),
            ScrollPhase::MomentumEnd => (cg::PHASE_NONE, cg::MOMENTUM_END),
            ScrollPhase::Cancelled => (cg::PHASE_CANCELLED, cg::MOMENTUM_END),
        };

        unsafe {
            let ev = CGEventCreateScrollWheelEvent(
                self.event_source,
                cg::SCROLL_UNIT_PIXEL,
                2,
                iy,
                ix,
            );
            if ev.is_null() {
                anyhow::bail!("CGEventCreateScrollWheelEvent failed");
            }
            CGEventSetIntegerValueField(ev, cg::FIELD_SCROLL_IS_CONTINUOUS, 1);
            CGEventSetIntegerValueField(ev, cg::FIELD_SCROLL_PHASE, cg_phase);
            CGEventSetIntegerValueField(ev, cg::FIELD_SCROLL_MOMENTUM_PHASE, cg_momentum);
            if self.mod_flags != 0 {
                CGEventSetFlags(ev, self.mod_flags);
            }
            CGEventPost(cg::HID_EVENT_TAP, ev);
            CFRelease(ev);
        }
        Ok(())
    }

    fn button(&mut self, btn: MouseBtn, action: ButtonAction, count: u8) -> anyhow::Result<()> {
        let pos = self.sync_cursor_pos();
        let (down_t, up_t, cg_btn) = Self::btn_meta(btn);
        let bit = Self::btn_bit(btn);

        match action {
            ButtonAction::Down => {
                let cs = if count > 0 {
                    count as i64
                } else {
                    self.next_click_state(btn, pos)
                };
                self.held_buttons |= bit;
                self.post_mouse(down_t, pos, cg_btn, cs);
            }
            ButtonAction::Up => {
                let cs = self
                    .last_click
                    .as_ref()
                    .filter(|c| c.btn == btn)
                    .map(|c| c.count)
                    .unwrap_or(1);
                self.held_buttons &= !bit;
                self.post_mouse(up_t, pos, cg_btn, cs);
            }
            ButtonAction::Click => {
                if count > 1 {
                    // Explicit multi-click: emit full 1..=count sequence with incrementing clickState.
                    for i in 1..=(count as i64) {
                        self.post_mouse(down_t, pos, cg_btn, i);
                        self.post_mouse(up_t, pos, cg_btn, i);
                    }
                    self.last_click = Some(ClickMemory {
                        btn,
                        at: Instant::now(),
                        pos,
                        count: count as i64,
                    });
                } else {
                    // Single or auto-tracked click: compute clickState from timing & proximity!
                    let cs = self.next_click_state(btn, pos);
                    self.post_mouse(down_t, pos, cg_btn, cs);
                    self.post_mouse(up_t, pos, cg_btn, cs);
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
        while self.pinch_acc >= PINCH_STEP_PERMILLE {
            self.pinch_acc -= PINCH_STEP_PERMILLE;
            self.key_combo(&[Key::Cmd, Key::Char('=')])?;
        }
        while self.pinch_acc <= -PINCH_STEP_PERMILLE {
            self.pinch_acc += PINCH_STEP_PERMILLE;
            self.key_combo(&[Key::Cmd, Key::Char('-')])?;
        }
        Ok(())
    }

    fn gesture(&mut self, action: &str) -> anyhow::Result<()> {
        match action {
            "mission_control" => self.key_combo(&[Key::Ctrl, Key::Up]),
            "app_expose" => self.key_combo(&[Key::Ctrl, Key::Down]),
            "app_prev" => self.key_combo(&[Key::Cmd, Key::Shift, Key::Tab]),
            "app_next" => self.key_combo(&[Key::Cmd, Key::Tab]),
            "space_left" => self.key_combo(&[Key::Ctrl, Key::Left]),
            "space_right" => self.key_combo(&[Key::Ctrl, Key::Right]),
            "page_back" => self.key_combo(&[Key::Cmd, Key::Char('[')]),
            "page_forward" => self.key_combo(&[Key::Cmd, Key::Char(']')]),
            "look_up" => self.key_combo(&[Key::Ctrl, Key::Cmd, Key::Char('d')]),
            "show_desktop" => self.key_combo(&[Key::Fn, Key::F(11)]),
            "screenshot" => self.key_combo(&[Key::Cmd, Key::Shift, Key::Char('4')]),
            "lock_screen" => self.key_combo(&[Key::Ctrl, Key::Cmd, Key::Char('q')]),
            "display_sleep" => self.media(MediaAction::DisplaySleep),
            // `app_switcher` is handled interactively on the client via held modifier + Tab.
            "app_switcher" | "none" | "" => Ok(()),
            other => {
                tracing::debug!("ignoring unknown gesture action: {other}");
                Ok(())
            }
        }
    }

    fn set_modifiers(&mut self, mods: ModifierState) -> anyhow::Result<()> {
        let pairs = [
            (Key::Cmd, cg::FLAG_CMD, mods.cmd),
            (Key::Alt, cg::FLAG_ALT, mods.alt),
            (Key::Ctrl, cg::FLAG_CTRL, mods.ctrl),
            (Key::Shift, cg::FLAG_SHIFT, mods.shift),
        ];
        for (key, flag, want) in pairs {
            let currently = (self.mod_flags & flag) != 0;
            if currently != want {
                self.key(key, want)?;
            }
        }
        Ok(())
    }

    fn key(&mut self, k: Key, down: bool) -> anyhow::Result<()> {
        let (code, needs_shift) =
            keycode_of(k).ok_or_else(|| anyhow::anyhow!("unsupported key on macOS: {k:?}"))?;
        let is_mod = modifier_flag(k);
        unsafe {
            let ev = CGEventCreateKeyboardEvent(std::ptr::null(), code, down);
            if ev.is_null() {
                anyhow::bail!("CGEventCreateKeyboardEvent failed");
            }
            if let Some(flag) = is_mod {
                CGEventSetType(ev, cg::EVENT_FLAGS_CHANGED);
                if down {
                    self.mod_flags |= flag;
                } else {
                    self.mod_flags &= !flag;
                }
            }
            let mut effective_flags = self.mod_flags | inherent_key_flags(k);
            if needs_shift {
                effective_flags |= cg::FLAG_SHIFT;
            }
            CGEventSetFlags(ev, effective_flags);
            CGEventPost(cg::HID_EVENT_TAP, ev);
            CFRelease(ev);
        }
        Ok(())
    }

    fn text(&mut self, s: &str) -> anyhow::Result<()> {
        let normalized = s.replace("\r\n", "\n");
        for (idx, part) in normalized.split('\n').enumerate() {
            if idx > 0 {
                self.key_tap(Key::Enter)?;
            }
            if !part.is_empty() {
                self.text_chunk(part)?;
            }
        }
        Ok(())
    }

    fn media(&mut self, action: MediaAction) -> anyhow::Result<()> {
        match action {
            MediaAction::DisplaySleep => {
                let _ = self.release_all();
                return macos_display_sleep();
            }
            MediaAction::DisplayWake => {
                return macos_display_wake();
            }
            _ => {}
        }
        if let Some(kt) = nx_media_keytype(action) {
            self.post_nx_media_key(kt, true)?;
            self.post_nx_media_key(kt, false)?;
        }
        Ok(())
    }

    fn release_all(&mut self) -> anyhow::Result<()> {
        let pos = self.os_cursor_pos();
        for btn in [MouseBtn::Left, MouseBtn::Right, MouseBtn::Middle] {
            let bit = Self::btn_bit(btn);
            if (self.held_buttons & bit) != 0 {
                let (_, up_t, cg_btn) = Self::btn_meta(btn);
                self.held_buttons &= !bit;
                self.post_mouse(up_t, pos, cg_btn, 1);
            }
        }
        for (k, flag) in [
            (Key::Cmd, cg::FLAG_CMD),
            (Key::Alt, cg::FLAG_ALT),
            (Key::Ctrl, cg::FLAG_CTRL),
            (Key::Shift, cg::FLAG_SHIFT),
            (Key::Fn, cg::FLAG_FN),
        ] {
            if (self.mod_flags & flag) != 0 {
                let _ = self.key(k, false);
            }
        }
        self.mod_flags = 0;
        self.exact_pos = None;
        self.last_move_at = None;
        self.scroll_rem_x = 0.0;
        self.scroll_rem_y = 0.0;
        self.pinch_acc = 0;
        Ok(())
    }

    fn clipboard_get(&self) -> anyhow::Result<String> {
        let out = Command::new("pbpaste").output()?;
        if !out.status.success() {
            anyhow::bail!("pbpaste failed: {}", out.status);
        }
        let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
        if s.len() > MAX_CLIPBOARD_BYTES {
            let mut end = MAX_CLIPBOARD_BYTES;
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            s.truncate(end);
        }
        Ok(s)
    }

    fn clipboard_set(&mut self, text: &str) -> anyhow::Result<()> {
        if text.len() > MAX_CLIPBOARD_BYTES {
            anyhow::bail!("clipboard payload exceeds 128KB");
        }
        let mut child = Command::new("pbcopy")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        let status = child.wait()?;
        if !status.success() {
            anyhow::bail!("pbcopy failed: {status}");
        }
        Ok(())
    }

    fn clipboard_set_image(&mut self, mime: &str, bytes: &[u8]) -> anyhow::Result<()> {
        let canonical = crate::validate_image_payload(mime, bytes)?;
        let uti_cstr: &[u8] = if canonical == "image/png" {
            b"public.png\0"
        } else {
            b"public.jpeg\0"
        };

        objc2::rc::autoreleasepool(|_| unsafe {
            let data: *mut AnyObject = msg_send![
                class!(NSData),
                dataWithBytes: bytes.as_ptr() as *const c_void,
                length: bytes.len()
            ];
            if data.is_null() {
                anyhow::bail!("NSData allocation failed");
            }
            let item_alloc: *mut AnyObject = msg_send![class!(NSPasteboardItem), alloc];
            let item: *mut AnyObject = msg_send![item_alloc, init];
            if item.is_null() {
                anyhow::bail!("NSPasteboardItem init failed");
            }

            let uti: *mut AnyObject = msg_send![
                class!(NSString),
                stringWithUTF8String: uti_cstr.as_ptr() as *const std::os::raw::c_char
            ];
            let mut ok: bool = msg_send![item, setData: data, forType: uti];

            // Provide TIFF representation via NSImage so every native Cocoa app (Notes, Preview,
            // Keynote, Mail) accepts the pasted image alongside PNG/JPEG-aware apps.
            let img_alloc: *mut AnyObject = msg_send![class!(NSImage), alloc];
            let img: *mut AnyObject = msg_send![img_alloc, initWithData: data];
            if !img.is_null() {
                let tiff: *mut AnyObject = msg_send![img, TIFFRepresentation];
                if !tiff.is_null() {
                    let tiff_uti: *mut AnyObject = msg_send![
                        class!(NSString),
                        stringWithUTF8String: b"public.tiff\0".as_ptr() as *const std::os::raw::c_char
                    ];
                    let tiff_ok: bool = msg_send![item, setData: tiff, forType: tiff_uti];
                    ok = ok || tiff_ok;
                }
                let _: () = msg_send![img, release];
            }

            let pb: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            if pb.is_null() {
                let _: () = msg_send![item, release];
                anyhow::bail!("NSPasteboard.generalPasteboard unavailable");
            }
            let _: isize = msg_send![pb, clearContents];
            let arr: *mut AnyObject = msg_send![class!(NSArray), arrayWithObject: item];
            let wrote: bool = msg_send![pb, writeObjects: arr];
            let _: () = msg_send![item, release];
            if !ok || !wrote {
                anyhow::bail!("failed to write image to macOS pasteboard");
            }
            Ok(())
        })
    }

    fn open_url(&self, url: &str) -> anyhow::Result<()> {
        let safe = crate::validate_http_url(url)?;
        let status = Command::new("open").arg(&safe).status()?;
        if !status.success() {
            anyhow::bail!("open url failed: {status}");
        }
        Ok(())
    }

    fn paste(&mut self) -> anyhow::Result<()> {
        self.key_combo(&[Key::Cmd, Key::Char('v')])
    }

    fn trusted(&self) -> bool {
        unsafe { AXIsProcessTrusted() != 0 }
    }

    fn request_trust(&mut self) -> bool {
        unsafe {
            let key = CFString::new("AXTrustedCheckOptionPrompt");
            let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
            let trusted =
                AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef() as *const c_void);
            if trusted != 0 {
                return true;
            }
            let deep_link =
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility";
            let _ = Command::new("open").arg(deep_link).spawn();
            false
        }
    }
}

// ---------------------------------------------------------------------------
// Public CoreAudio HAL Media / Volume / Mute Query (zero permissions needed)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(
        in_object_id: u32,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        out_data_size: *mut u32,
    ) -> i32;

    fn AudioObjectGetPropertyData(
        in_object_id: u32,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        io_data_size: *mut u32,
        out_data: *mut c_void,
    ) -> i32;
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {}

unsafe extern "C" {
    fn proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int;
    fn kill(pid: c_int, sig: c_int) -> c_int;
}

const AUDIO_SYSTEM_OBJECT: u32 = 1;
const AUDIO_SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
const AUDIO_SCOPE_OUTPUT: u32 = u32::from_be_bytes(*b"outp");
const AUDIO_ELEMENT_MAIN: u32 = 0;

const PROP_DEFAULT_OUTPUT_DEVICE: u32 = u32::from_be_bytes(*b"dOut");
const PROP_DEVICE_IS_RUNNING_SOMEWHERE: u32 = u32::from_be_bytes(*b"gone");
const PROP_VIRTUAL_MAIN_VOLUME: u32 = u32::from_be_bytes(*b"vmvc");
const PROP_VOLUME_SCALAR: u32 = u32::from_be_bytes(*b"volm");
const PROP_MUTE: u32 = u32::from_be_bytes(*b"mute");
const PROP_PROCESS_OBJECT_LIST: u32 = u32::from_be_bytes(*b"prs#");
const PROP_PROCESS_IS_RUNNING_OUTPUT: u32 = u32::from_be_bytes(*b"piro");
const PROP_PROCESS_PID: u32 = u32::from_be_bytes(*b"ppid");
const PROP_PROCESS_BUNDLE_ID: u32 = u32::from_be_bytes(*b"pbid");

fn is_ignored_system_audio_daemon(bundle_id: &str) -> bool {
    matches!(
        bundle_id,
        "systemsoundserverd"
            | "com.apple.systemsoundserverd"
            | "com.apple.controlcenter"
            | "com.apple.assistantd"
            | "com.apple.CoreSpeech"
            | "com.apple.accessibility.heard"
            | "com.apple.mediaremoted"
            | "com.apple.audiomxd"
    )
}

fn app_name_from_exec_path(path: &str) -> Option<String> {
    let idx = path.find(".app")?;
    let prefix = &path[..idx];
    let name = prefix.rsplit('/').next()?.trim();
    if name.is_empty() {
        None
    } else {
        Some(name.to_string())
    }
}

fn app_name_from_pid_or_bundle(pid: c_int, bundle_id: &str) -> Option<String> {
    if pid > 0 {
        let mut buf = [0u8; 4096];
        let n = unsafe { proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
        if n > 0 {
            let path = String::from_utf8_lossy(&buf[..n as usize]);
            if let Some(app) = app_name_from_exec_path(&path) {
                return Some(app);
            }
        }
    }
    let bid = bundle_id.trim();
    if bid.is_empty() {
        return None;
    }
    if bid.contains("WebKit") {
        return Some("Safari / Web".to_string());
    }
    let clean = bid
        .trim_end_matches(".helper")
        .trim_end_matches(".Helper")
        .rsplit('.')
        .next()
        .unwrap_or(bid)
        .trim();
    if clean.is_empty() {
        None
    } else {
        Some(clean.to_string())
    }
}

fn query_active_audio_processes() -> Option<Vec<Option<String>>> {
    let addr = AudioObjectPropertyAddress {
        selector: PROP_PROCESS_OBJECT_LIST,
        scope: AUDIO_SCOPE_GLOBAL,
        element: AUDIO_ELEMENT_MAIN,
    };
    let mut size: u32 = 0;
    let st = unsafe {
        AudioObjectGetPropertyDataSize(
            AUDIO_SYSTEM_OBJECT,
            &addr,
            0,
            std::ptr::null(),
            &mut size,
        )
    };
    if st != 0 {
        return None;
    }
    let count = (size as usize) / std::mem::size_of::<u32>();
    if count == 0 {
        return Some(Vec::new());
    }
    let mut procs = vec![0u32; count];
    let st2 = unsafe {
        AudioObjectGetPropertyData(
            AUDIO_SYSTEM_OBJECT,
            &addr,
            0,
            std::ptr::null(),
            &mut size,
            procs.as_mut_ptr() as *mut c_void,
        )
    };
    if st2 != 0 {
        return None;
    }

    let run_addr = AudioObjectPropertyAddress {
        selector: PROP_PROCESS_IS_RUNNING_OUTPUT,
        scope: AUDIO_SCOPE_GLOBAL,
        element: AUDIO_ELEMENT_MAIN,
    };
    let pid_addr = AudioObjectPropertyAddress {
        selector: PROP_PROCESS_PID,
        scope: AUDIO_SCOPE_GLOBAL,
        element: AUDIO_ELEMENT_MAIN,
    };
    let bid_addr = AudioObjectPropertyAddress {
        selector: PROP_PROCESS_BUNDLE_ID,
        scope: AUDIO_SCOPE_GLOBAL,
        element: AUDIO_ELEMENT_MAIN,
    };

    let mut active = Vec::new();
    for &proc_obj in &procs {
        let mut running: u32 = 0;
        let mut rs = std::mem::size_of::<u32>() as u32;
        let ok = unsafe {
            AudioObjectGetPropertyData(
                proc_obj,
                &run_addr,
                0,
                std::ptr::null(),
                &mut rs,
                &mut running as *mut u32 as *mut c_void,
            )
        };
        if ok != 0 || running == 0 {
            continue;
        }

        let mut pid: c_int = 0;
        let mut ps = std::mem::size_of::<c_int>() as u32;
        unsafe {
            AudioObjectGetPropertyData(
                proc_obj,
                &pid_addr,
                0,
                std::ptr::null(),
                &mut ps,
                &mut pid as *mut c_int as *mut c_void,
            );
        }

        let mut cf_bid: CFStringRef = std::ptr::null();
        let mut bs = std::mem::size_of::<CFStringRef>() as u32;
        let bundle_id = unsafe {
            if AudioObjectGetPropertyData(
                proc_obj,
                &bid_addr,
                0,
                std::ptr::null(),
                &mut bs,
                &mut cf_bid as *mut CFStringRef as *mut c_void,
            ) == 0
                && !cf_bid.is_null()
            {
                CFString::wrap_under_create_rule(cf_bid).to_string()
            } else {
                String::new()
            }
        };

        if is_ignored_system_audio_daemon(&bundle_id) {
            continue;
        }
        let app_name = app_name_from_pid_or_bundle(pid, &bundle_id);
        active.push(app_name);
    }

    Some(active)
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalNowPlaying {
    #[serde(default)]
    app_name: String,
    #[serde(default)]
    pid: i32,
    #[serde(default)]
    playing: bool,
    #[serde(default)]
    has_music: bool,
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
}

fn is_pid_alive(pid: i32) -> bool {
    if pid <= 0 {
        return false;
    }
    let rc = unsafe { kill(pid as c_int, 0) };
    if rc == 0 {
        return true;
    }
    // EPERM (1) means the process exists even though we cannot signal it.
    std::io::Error::last_os_error().raw_os_error() == Some(1)
}

fn trim_non_empty(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn is_musicfree_app(name: &str) -> bool {
    name.to_ascii_lowercase().contains("musicfree")
}

fn read_musicfree_now_playing() -> Option<LocalNowPlaying> {
    let home = std::env::var_os("HOME")?;
    let path = std::path::PathBuf::from(home)
        .join("Library/Application Support/musicfree-desktop/now-playing.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let np: LocalNowPlaying = serde_json::from_str(&raw).ok()?;
    if !is_pid_alive(np.pid) {
        return None;
    }
    Some(np)
}

fn merge_media_sources(
    mfd: Option<LocalNowPlaying>,
    ca_procs: Option<Vec<Option<String>>>,
    device_running_fallback: bool,
) -> (bool, Option<String>, Option<String>, Option<String>) {
    if let Some(np) = mfd {
        let mfd_name =
            trim_non_empty(&np.app_name).unwrap_or_else(|| "MusicFreeDesktop".to_string());
        let mfd_title = trim_non_empty(&np.title);
        let mfd_artist = trim_non_empty(&np.artist);
        if np.playing {
            return (true, Some(mfd_name), mfd_title, mfd_artist);
        }
        // MusicFreeDesktop is paused/idle: check whether another app is actively outputting audio.
        if let Some(procs) = ca_procs {
            if let Some(other) = procs
                .into_iter()
                .find(|opt| !opt.as_deref().is_some_and(is_musicfree_app))
            {
                return (true, other, None, None);
            }
        }
        if np.has_music {
            return (false, Some(mfd_name), mfd_title, mfd_artist);
        }
        return (false, None, None, None);
    }

    match ca_procs {
        Some(procs) => match procs.into_iter().next() {
            Some(app) => (true, app, None, None),
            None => (false, None, None, None),
        },
        None => (device_running_fallback, None, None, None),
    }
}

pub fn query_media_state() -> MediaState {
    // 1. Default output audio device
    let mut dev_id: u32 = 0;
    let mut dev_size = std::mem::size_of::<u32>() as u32;
    let dev_addr = AudioObjectPropertyAddress {
        selector: PROP_DEFAULT_OUTPUT_DEVICE,
        scope: AUDIO_SCOPE_GLOBAL,
        element: AUDIO_ELEMENT_MAIN,
    };
    let has_dev = unsafe {
        AudioObjectGetPropertyData(
            AUDIO_SYSTEM_OBJECT,
            &dev_addr,
            0,
            std::ptr::null(),
            &mut dev_size,
            &mut dev_id as *mut u32 as *mut c_void,
        ) == 0
            && dev_id != 0
    };

    // 2. Output volume (0..100%)
    let volume = if has_dev {
        let mut v: f32 = 0.0;
        let mut vs = std::mem::size_of::<f32>() as u32;
        let v_addr = AudioObjectPropertyAddress {
            selector: PROP_VIRTUAL_MAIN_VOLUME,
            scope: AUDIO_SCOPE_OUTPUT,
            element: AUDIO_ELEMENT_MAIN,
        };
        let got_virtual = unsafe {
            AudioObjectGetPropertyData(
                dev_id,
                &v_addr,
                0,
                std::ptr::null(),
                &mut vs,
                &mut v as *mut f32 as *mut c_void,
            ) == 0
        };
        if got_virtual {
            Some((v.clamp(0.0, 1.0) * 100.0).round() as u8)
        } else {
            // Fallback to channel 1 scalar volume for interfaces without VirtualMainVolume.
            let ch1_addr = AudioObjectPropertyAddress {
                selector: PROP_VOLUME_SCALAR,
                scope: AUDIO_SCOPE_OUTPUT,
                element: 1,
            };
            vs = std::mem::size_of::<f32>() as u32;
            let got_ch1 = unsafe {
                AudioObjectGetPropertyData(
                    dev_id,
                    &ch1_addr,
                    0,
                    std::ptr::null(),
                    &mut vs,
                    &mut v as *mut f32 as *mut c_void,
                ) == 0
            };
            if got_ch1 {
                Some((v.clamp(0.0, 1.0) * 100.0).round() as u8)
            } else {
                None
            }
        }
    } else {
        None
    };

    // 3. Output mute state (try Main element 0, fallback to channel 1)
    let muted = if has_dev {
        let mut m: u32 = 0;
        let mut ms = std::mem::size_of::<u32>() as u32;
        let m0 = AudioObjectPropertyAddress {
            selector: PROP_MUTE,
            scope: AUDIO_SCOPE_OUTPUT,
            element: AUDIO_ELEMENT_MAIN,
        };
        let got0 = unsafe {
            AudioObjectGetPropertyData(
                dev_id,
                &m0,
                0,
                std::ptr::null(),
                &mut ms,
                &mut m as *mut u32 as *mut c_void,
            ) == 0
        };
        if got0 {
            m != 0
        } else {
            ms = std::mem::size_of::<u32>() as u32;
            let m1 = AudioObjectPropertyAddress {
                selector: PROP_MUTE,
                scope: AUDIO_SCOPE_OUTPUT,
                element: 1,
            };
            unsafe {
                AudioObjectGetPropertyData(
                    dev_id,
                    &m1,
                    0,
                    std::ptr::null(),
                    &mut ms,
                    &mut m as *mut u32 as *mut c_void,
                ) == 0
                    && m != 0
            }
        }
    } else {
        false
    };

    // 4. Playing state + active audio app/track (fuse local MusicFreeDesktop bridge with CoreAudio HAL)
    let ca_procs = query_active_audio_processes();
    let device_running_fallback = if ca_procs.is_none() && has_dev {
        let mut running: u32 = 0;
        let mut rs = std::mem::size_of::<u32>() as u32;
        let run_addr = AudioObjectPropertyAddress {
            selector: PROP_DEVICE_IS_RUNNING_SOMEWHERE,
            scope: AUDIO_SCOPE_GLOBAL,
            element: AUDIO_ELEMENT_MAIN,
        };
        unsafe {
            AudioObjectGetPropertyData(
                dev_id,
                &run_addr,
                0,
                std::ptr::null(),
                &mut rs,
                &mut running as *mut u32 as *mut c_void,
            ) == 0
                && running != 0
        }
    } else {
        false
    };
    let mfd = read_musicfree_now_playing();
    let (is_playing, app_name, title, artist) =
        merge_media_sources(mfd, ca_procs, device_running_fallback);

    MediaState {
        is_playing,
        volume,
        muted,
        app_name,
        title,
        artist,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_media_sources_prefers_live_musicfree_and_falls_back_to_other_apps() {
        let playing_mfd = LocalNowPlaying {
            app_name: "MusicFreeDesktop".into(),
            pid: 1,
            playing: true,
            has_music: true,
            title: "晴天".into(),
            artist: "周杰伦".into(),
        };
        assert_eq!(
            merge_media_sources(Some(playing_mfd.clone()), Some(vec![]), false),
            (
                true,
                Some("MusicFreeDesktop".into()),
                Some("晴天".into()),
                Some("周杰伦".into()),
            )
        );

        let paused_mfd = LocalNowPlaying {
            playing: false,
            ..playing_mfd
        };
        // Even during the 300ms AudioContext suspend grace window, paused MFD reports paused immediately.
        assert_eq!(
            merge_media_sources(
                Some(paused_mfd.clone()),
                Some(vec![Some("MusicFreeDesktop".into())]),
                false
            ),
            (
                false,
                Some("MusicFreeDesktop".into()),
                Some("晴天".into()),
                Some("周杰伦".into()),
            )
        );
        // When MFD is paused and Chrome plays a video, report Chrome as playing.
        assert_eq!(
            merge_media_sources(
                Some(paused_mfd),
                Some(vec![
                    Some("MusicFreeDesktop".into()),
                    Some("Google Chrome".into()),
                ]),
                false
            ),
            (true, Some("Google Chrome".into()), None, None)
        );
        // When MFD is closed, fall back to CoreAudio HAL.
        assert_eq!(
            merge_media_sources(None, Some(vec![Some("Safari".into())]), false),
            (true, Some("Safari".into()), None, None)
        );
    }

    #[test]
    fn multi_display_clamp_stays_inside_real_displays() {
        let b = MacBackend::new();
        // L-shaped dual monitor setup: left 1440x900, right 1920x1080 at x=1440
        *b.displays.write().unwrap() = vec![
            CGRect {
                origin: CGPoint { x: 0.0, y: 0.0 },
                size: CGSize {
                    w: 1440.0,
                    h: 900.0,
                },
            },
            CGRect {
                origin: CGPoint { x: 1440.0, y: 0.0 },
                size: CGSize {
                    w: 1920.0,
                    h: 1080.0,
                },
            },
        ];
        // Point in the dead zone below the left display (x=500, y=1000) should clamp to y=899 on left display!
        let p = b.clamp_to_displays(CGPoint { x: 500.0, y: 1000.0 });
        assert_eq!(p.x, 500.0);
        assert_eq!(p.y, 899.0);
    }

    #[test]
    fn keycodes_cover_common_shortcuts() {
        assert_eq!(keycode_of(Key::Cmd), Some((0x37, false)));
        assert_eq!(keycode_of(Key::Char('=')), Some((0x18, false)));
        assert_eq!(keycode_of(Key::Char('+')), Some((0x18, true)));
        assert_eq!(keycode_of(Key::Home), Some((0x73, false)));
        assert_eq!(keycode_of(Key::PageDown), Some((0x79, false)));
        assert_eq!(inherent_key_flags(Key::Up), cg::FLAG_FN | cg::FLAG_NUMPAD);
        assert_eq!(inherent_key_flags(Key::Left), cg::FLAG_FN | cg::FLAG_NUMPAD);
        assert_eq!(inherent_key_flags(Key::F(11)), cg::FLAG_FN);
        assert_eq!(inherent_key_flags(Key::Home), cg::FLAG_FN);
        assert_eq!(inherent_key_flags(Key::Char('d')), 0);
        assert_eq!(inherent_key_flags(Key::Ctrl), 0);
    }

    #[test]
    fn coreaudio_media_state_query_succeeds() {
        let st = query_media_state();
        if let Some(v) = st.volume {
            assert!(v <= 100);
        }
        assert_eq!(
            app_name_from_exec_path(
                "/Applications/MusicFreeDesktop.app/Contents/Frameworks/MusicFreeDesktop Helper.app/Contents/MacOS/Helper"
            ),
            Some("MusicFreeDesktop".to_string())
        );
    }
}
