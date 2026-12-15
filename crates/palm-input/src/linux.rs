//! Production-grade Linux input injection & clipboard backend (Wayland /dev/uinput + X11 XTEST).
//!
//! Runtime selection:
//! 1. On Wayland sessions (`WAYLAND_DISPLAY` or `XDG_SESSION_TYPE=wayland`), prefer **uinput (`/dev/uinput`)**
//!    so native Wayland windows receive input (falling back to XWayland XTEST if `/dev/uinput` is inaccessible).
//! 2. On X11 sessions (`DISPLAY`), prefer **X11 (XTEST)** via pure-Rust `x11rb` (zero C libX11 link dependency),
//!    falling back to `/dev/uinput`.
//! 3. Fallback to an untrusted `StubBackend` with actionable diagnostics if neither is accessible.

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use palm_protocol::MediaState;

use crate::InputBackend;

static INPUT_AVAILABLE: AtomicBool = AtomicBool::new(true);

pub fn is_input_available() -> bool {
    INPUT_AVAILABLE.load(Ordering::Relaxed)
}

const SCROLL_PX_PER_STEP: f64 = 32.0;
const HI_RES_PER_PX: f64 = 2.5;
const HI_RES_PER_DETENT: i32 = 120;
const PINCH_STEP_PERMILLE: i32 = 85;
const MAX_CLIPBOARD_BYTES: usize = 128 * 1024;

// ---------------------------------------------------------------------------
// Shared Linux clipboard helpers (wl-clipboard / xclip / xsel)
// ---------------------------------------------------------------------------

fn linux_clipboard_get() -> anyhow::Result<String> {
    let mut candidates: Vec<(&str, &[&str])> = Vec::new();
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        candidates.push(("wl-paste", &["--no-newline"]));
    }
    candidates.push(("xclip", &["-o", "-selection", "clipboard"]));
    candidates.push(("xsel", &["--clipboard", "--output"]));
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        candidates.push(("wl-paste", &["--no-newline"]));
    }

    for (bin, args) in candidates {
        match Command::new(bin).args(args).output() {
            Ok(out) if out.status.success() => {
                let mut bytes = out.stdout;
                if bytes.len() > MAX_CLIPBOARD_BYTES {
                    bytes.truncate(MAX_CLIPBOARD_BYTES);
                }
                return Ok(String::from_utf8_lossy(&bytes).into_owned());
            }
            Ok(_) => continue,
            Err(_) => continue,
        }
    }
    anyhow::bail!("clipboard tool not found (install wl-clipboard, xclip, or xsel)")
}

fn linux_clipboard_set(text: &str) -> anyhow::Result<()> {
    if text.len() > MAX_CLIPBOARD_BYTES {
        anyhow::bail!("clipboard payload exceeds 128 KB limit");
    }
    let mut candidates: Vec<(&str, &[&str])> = Vec::new();
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        candidates.push(("wl-copy", &[]));
    }
    candidates.push(("xclip", &["-i", "-selection", "clipboard"]));
    candidates.push(("xsel", &["--clipboard", "--input"]));
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        candidates.push(("wl-copy", &[]));
    }

    for (bin, args) in candidates {
        let Ok(mut child) = Command::new(bin)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(text.as_bytes());
        }
        // Note: xclip forks to serve X11 clipboard selection; wait() returns once ready.
        if let Ok(status) = child.wait() {
            if status.success() {
                return Ok(());
            }
        }
    }
    anyhow::bail!("clipboard tool not found (install wl-clipboard, xclip, or xsel)")
}

fn linux_clipboard_set_image(mime: &str, bytes: &[u8]) -> anyhow::Result<()> {
    let canonical = crate::validate_image_payload(mime, bytes)?;
    let mut candidates: Vec<(&str, Vec<&str>)> = Vec::new();
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        candidates.push(("wl-copy", vec!["--type", canonical]));
    }
    candidates.push(("xclip", vec!["-selection", "clipboard", "-t", canonical, "-i"]));
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        candidates.push(("wl-copy", vec!["--type", canonical]));
    }

    for (bin, args) in candidates {
        let Ok(mut child) = Command::new(bin)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(bytes);
        }
        if let Ok(status) = child.wait() {
            if status.success() {
                return Ok(());
            }
        }
    }
    anyhow::bail!("image clipboard tool not found (install wl-clipboard or xclip)")
}

fn linux_open_url(url: &str) -> anyhow::Result<()> {
    let safe = crate::validate_http_url(url)?;
    let mut child = Command::new("xdg-open")
        .arg(&safe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Reap child asynchronously so long-lived daemons never accumulate zombie processes.
    let _ = std::thread::Builder::new()
        .name("palm-xdg-reaper".into())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

fn linux_adjust_brightness(up: bool) -> bool {
    let bc_arg = if up { "5%+" } else { "5%-" };
    if Command::new("brightnessctl")
        .args(["set", bc_arg])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
    {
        return true;
    }
    let light_flag = if up { "-A" } else { "-U" };
    Command::new("light")
        .args([light_flag, "5"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn linux_media_cli_fallback(action: palm_protocol::MediaAction) -> bool {
    use palm_protocol::MediaAction;
    let try_cmd = |bin: &str, args: &[&str]| -> bool {
        Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    match action {
        MediaAction::PlayPause => try_cmd("playerctl", &["play-pause"]),
        MediaAction::Next => try_cmd("playerctl", &["next"]),
        MediaAction::Prev => try_cmd("playerctl", &["previous"]),
        MediaAction::VolUp => {
            try_cmd("wpctl", &["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", "5%+"])
                || try_cmd("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "+5%"])
        }
        MediaAction::VolDown => {
            try_cmd("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", "5%-"])
                || try_cmd("pactl", &["set-sink-volume", "@DEFAULT_SINK@", "-5%"])
        }
        MediaAction::Mute => {
            try_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                || try_cmd("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "toggle"])
        }
        MediaAction::BrightUp => linux_adjust_brightness(true),
        MediaAction::BrightDown => linux_adjust_brightness(false),
        MediaAction::DisplaySleep | MediaAction::DisplayWake => false,
    }
}

#[derive(Clone, Copy)]
enum LinuxAudioTool {
    Wpctl,
    Pactl,
    None,
}

fn detect_audio_tool() -> LinuxAudioTool {
    static TOOL: OnceLock<LinuxAudioTool> = OnceLock::new();
    *TOOL.get_or_init(|| {
        if Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return LinuxAudioTool::Wpctl;
        }
        if Command::new("pactl")
            .args(["get-sink-volume", "@DEFAULT_SINK@"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return LinuxAudioTool::Pactl;
        }
        LinuxAudioTool::None
    })
}

fn has_playerctl() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| {
        Command::new("playerctl")
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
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

fn read_musicfree_now_playing() -> Option<LocalNowPlaying> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")))?;
    let path = base.join("musicfree-desktop").join("now-playing.json");
    let raw = std::fs::read_to_string(path).ok()?;
    let np = serde_json::from_str::<LocalNowPlaying>(&raw).ok()?;
    if np.pid > 0 {
        let rc = unsafe { libc::kill(np.pid, 0) };
        if rc != 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EPERM) {
            return None;
        }
    }
    Some(np)
}

pub fn query_media_state() -> MediaState {
    let mut state = MediaState::default();

    // 1) Volume & mute (PipeWire wpctl -> PulseAudio pactl)
    match detect_audio_tool() {
        LinuxAudioTool::Wpctl => {
            if let Ok(out) = Command::new("wpctl")
                .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
            {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    state.muted = s.contains("[MUTED]");
                    if let Some(num) = s
                        .split_whitespace()
                        .find_map(|tok| tok.parse::<f32>().ok())
                    {
                        state.volume = Some((num.clamp(0.0, 1.5) * 100.0).round().min(100.0) as u8);
                    }
                }
            }
        }
        LinuxAudioTool::Pactl => {
            if let Ok(out) = Command::new("pactl")
                .args(["get-sink-volume", "@DEFAULT_SINK@"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
            {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    if let Some(pct) = s.split_whitespace().find_map(|tok| {
                        tok.strip_suffix('%')
                            .and_then(|n| n.parse::<u32>().ok())
                    }) {
                        state.volume = Some(pct.min(100) as u8);
                    }
                }
            }
            if let Ok(out) = Command::new("pactl")
                .args(["get-sink-mute", "@DEFAULT_SINK@"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
            {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                    state.muted = s.contains("yes");
                }
            }
        }
        LinuxAudioTool::None => {}
    }

    // 2) Active MPRIS player metadata via playerctl
    if has_playerctl() {
        if let Ok(out) = Command::new("playerctl")
            .args([
                "metadata",
                "--format",
                "{{status}}\t{{playerName}}\t{{title}}\t{{artist}}",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        {
            if out.status.success() {
                let line = String::from_utf8_lossy(&out.stdout);
                let mut parts = line.trim_end_matches(['\r', '\n']).splitn(4, '\t');
                let status = parts.next().unwrap_or("").trim();
                let player = parts.next().unwrap_or("").trim();
                let title = parts.next().unwrap_or("").trim();
                let artist = parts.next().unwrap_or("").trim();
                state.is_playing = status.eq_ignore_ascii_case("playing");
                if !player.is_empty() {
                    state.app_name = Some(player.to_string());
                }
                if !title.is_empty() {
                    state.title = Some(title.to_string());
                }
                if !artist.is_empty() {
                    state.artist = Some(artist.to_string());
                }
            }
        }
    }

    // 3) MusicFreeDesktop local bridge fallback
    if state.title.is_none() {
        if let Some(mf) = read_musicfree_now_playing() {
            if mf.playing || mf.has_music {
                if mf.playing {
                    state.is_playing = true;
                }
                let app = mf.app_name.trim();
                state.app_name = Some(if app.is_empty() {
                    "MusicFreeDesktop".to_string()
                } else {
                    app.to_string()
                });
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
    }

    state
}

/// Put all attached Linux monitors (built-in, HDMI, DisplayPort) into DPMS sleep or wake them.
/// Probes Wayland compositor tools and X11 `xset` in priority order.
fn linux_display_power(sleep: bool) -> anyhow::Result<()> {
    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let mut candidates: Vec<(&str, &[&str])> = Vec::new();
    let wayland_cmds: &[(&str, &[&str])] = if sleep {
        &[
            ("kscreen-doctor", &["--dpms", "off"]),
            ("hyprctl", &["dispatch", "dpms", "off"]),
            ("swaymsg", &["output", "*", "power", "off"]),
            (
                "gdbus",
                &[
                    "call",
                    "--session",
                    "--dest",
                    "org.gnome.Mutter.DisplayConfig",
                    "--object-path",
                    "/org/gnome/Mutter/DisplayConfig",
                    "--method",
                    "org.freedesktop.DBus.Properties.Set",
                    "org.gnome.Mutter.DisplayConfig",
                    "PowerSaveMode",
                    "<int32 1>",
                ],
            ),
        ]
    } else {
        &[
            ("kscreen-doctor", &["--dpms", "on"]),
            ("hyprctl", &["dispatch", "dpms", "on"]),
            ("swaymsg", &["output", "*", "power", "on"]),
            (
                "gdbus",
                &[
                    "call",
                    "--session",
                    "--dest",
                    "org.gnome.Mutter.DisplayConfig",
                    "--object-path",
                    "/org/gnome/Mutter/DisplayConfig",
                    "--method",
                    "org.freedesktop.DBus.Properties.Set",
                    "org.gnome.Mutter.DisplayConfig",
                    "PowerSaveMode",
                    "<int32 0>",
                ],
            ),
        ]
    };
    let xset_cmd: (&str, &[&str]) = if sleep {
        ("xset", &["dpms", "force", "off"])
    } else {
        ("xset", &["dpms", "force", "on"])
    };

    if is_wayland {
        candidates.extend_from_slice(wayland_cmds);
        if std::env::var_os("DISPLAY").is_some() {
            candidates.push(xset_cmd);
        }
    } else {
        if std::env::var_os("DISPLAY").is_some() {
            candidates.push(xset_cmd);
        }
        candidates.extend_from_slice(wayland_cmds);
    }

    for (bin, args) in candidates {
        if let Ok(status) = Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            if status.success() {
                return Ok(());
            }
        }
    }

    anyhow::bail!(
        "display power control unavailable (requires xset / X11 DPMS, kscreen-doctor, hyprctl, swaymsg, or GNOME gdbus)"
    )
}

// ---------------------------------------------------------------------------
// X11 (XTEST via pure-Rust x11rb)
// ---------------------------------------------------------------------------

mod x11 {
    use std::collections::HashMap;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use palm_protocol::{ButtonAction, MediaAction, ModifierState, MouseBtn, ScrollPhase};
    use x11rb::connection::Connection;
    use x11rb::protocol::dpms::{ConnectionExt as _, DPMSMode};
    use x11rb::protocol::xproto::ConnectionExt;
    use x11rb::protocol::xtest::ConnectionExt as _;
    use x11rb::rust_connection::RustConnection;

    use super::{
        PINCH_STEP_PERMILLE, SCROLL_PX_PER_STEP, linux_clipboard_get, linux_clipboard_set,
        linux_clipboard_set_image, linux_display_power, linux_media_cli_fallback, linux_open_url,
    };
    use crate::{InputBackend, Key};

    const X_KEY_PRESS: u8 = 2;
    const X_KEY_RELEASE: u8 = 3;
    const X_BUTTON_PRESS: u8 = 4;
    const X_BUTTON_RELEASE: u8 = 5;
    const X_MOTION_NOTIFY: u8 = 6;

    mod ks {
        pub const SPACE: u32 = 0x20;
        pub const TAB: u32 = 0xff09;
        pub const RETURN: u32 = 0xff0d;
        pub const ESCAPE: u32 = 0xff1b;
        pub const BACKSPACE: u32 = 0xff08;
        pub const DELETE: u32 = 0xffff;
        pub const HOME: u32 = 0xff50;
        pub const LEFT: u32 = 0xff51;
        pub const UP: u32 = 0xff52;
        pub const RIGHT: u32 = 0xff53;
        pub const DOWN: u32 = 0xff54;
        pub const PAGE_UP: u32 = 0xff55;
        pub const PAGE_DOWN: u32 = 0xff56;
        pub const END: u32 = 0xff57;
        pub const PRINT: u32 = 0xff61;
        pub const SHIFT_L: u32 = 0xffe1;
        pub const CONTROL_L: u32 = 0xffe3;
        pub const CAPS_LOCK: u32 = 0xffe5;
        pub const ALT_L: u32 = 0xffe9;
        pub const SUPER_L: u32 = 0xffeb;
        pub const F1: u32 = 0xffbe;
    }

    fn keysym_of_key(k: Key) -> Option<u32> {
        Some(match k {
            Key::Cmd => ks::SUPER_L,
            Key::Alt => ks::ALT_L,
            Key::Ctrl => ks::CONTROL_L,
            Key::Shift => ks::SHIFT_L,
            Key::Caps => ks::CAPS_LOCK,
            Key::Enter => ks::RETURN,
            Key::Esc => ks::ESCAPE,
            Key::Tab => ks::TAB,
            Key::Space => ks::SPACE,
            Key::Backspace => ks::BACKSPACE,
            Key::Del => ks::DELETE,
            Key::Home => ks::HOME,
            Key::End => ks::END,
            Key::PageUp => ks::PAGE_UP,
            Key::PageDown => ks::PAGE_DOWN,
            Key::Up => ks::UP,
            Key::Down => ks::DOWN,
            Key::Left => ks::LEFT,
            Key::Right => ks::RIGHT,
            Key::F(n) if (1..=12).contains(&n) => ks::F1 + (n as u32 - 1),
            Key::Char(c) if c.is_ascii() => c as u32,
            Key::Fn | Key::F(_) | Key::Char(_) => return None,
        })
    }

    pub struct X11Backend {
        conn: RustConnection,
        /// keysym -> (keycode, needs_shift)
        keymap: HashMap<u32, (u8, bool)>,
        held_buttons: u8,
        held_mods: ModifierState,
        move_rem_x: f64,
        move_rem_y: f64,
        scroll_rem_x: f64,
        scroll_rem_y: f64,
        pinch_acc: i32,
        root: u32,
    }

    impl Drop for X11Backend {
        fn drop(&mut self) {
            let _ = self.release_all();
        }
    }

    impl X11Backend {
        pub fn connect() -> anyhow::Result<Self> {
            let (conn, screen) = x11rb::connect(None)?;
            let xtest = conn.xtest_get_version(2, 2)?.reply()?;
            if xtest.major_version < 2 {
                anyhow::bail!("XTEST extension not available");
            }
            let setup = conn.setup();
            let root = setup.roots[screen].root;
            let (min, max) = (setup.min_keycode, setup.max_keycode);
            let map = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
            let per = map.keysyms_per_keycode as usize;
            let mut keymap = HashMap::new();
            for (i, chunk) in map.keysyms.chunks(per).enumerate() {
                let keycode = min + i as u8;
                for (col, &sym) in chunk.iter().enumerate() {
                    if sym != 0 {
                        keymap.entry(sym).or_insert((keycode, col >= 1));
                    }
                }
            }
            Ok(Self {
                conn,
                keymap,
                held_buttons: 0,
                held_mods: ModifierState::default(),
                move_rem_x: 0.0,
                move_rem_y: 0.0,
                scroll_rem_x: 0.0,
                scroll_rem_y: 0.0,
                pinch_acc: 0,
                root,
            })
        }

        fn fake_key(&self, keycode: u8, press: bool) -> anyhow::Result<()> {
            self.conn.xtest_fake_input(
                if press { X_KEY_PRESS } else { X_KEY_RELEASE },
                keycode,
                0,
                self.root,
                0,
                0,
                0,
            )?;
            self.conn.flush()?;
            Ok(())
        }

        fn fake_button(&self, btn: u8, press: bool) -> anyhow::Result<()> {
            self.conn.xtest_fake_input(
                if press {
                    X_BUTTON_PRESS
                } else {
                    X_BUTTON_RELEASE
                },
                btn,
                0,
                self.root,
                0,
                0,
                0,
            )?;
            self.conn.flush()?;
            Ok(())
        }

        fn press_keysym(&self, keysym: u32, press: bool) -> anyhow::Result<()> {
            let Some(&(code, shifted)) = self.keymap.get(&keysym) else {
                anyhow::bail!("keysym 0x{keysym:x} not in X11 keyboard mapping");
            };
            let auto_shift = shifted && !self.held_mods.shift;
            if press {
                if auto_shift {
                    if let Some(&(sc, _)) = self.keymap.get(&ks::SHIFT_L) {
                        self.fake_key(sc, true)?;
                    }
                }
                self.fake_key(code, true)?;
            } else {
                self.fake_key(code, false)?;
                if auto_shift {
                    if let Some(&(sc, _)) = self.keymap.get(&ks::SHIFT_L) {
                        self.fake_key(sc, false)?;
                    }
                }
            }
            Ok(())
        }

        fn btn_meta(btn: MouseBtn) -> (u8, u8) {
            match btn {
                MouseBtn::Left => (1, 1),
                MouseBtn::Middle => (2, 4),
                MouseBtn::Right => (3, 2),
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

    impl InputBackend for X11Backend {
        fn move_rel(&mut self, dx: f64, dy: f64) -> anyhow::Result<()> {
            let tx = self.move_rem_x + dx;
            let ty = self.move_rem_y + dy;
            let ix = tx.trunc() as i16;
            let iy = ty.trunc() as i16;
            self.move_rem_x = tx - (ix as f64);
            self.move_rem_y = ty - (iy as f64);
            if ix != 0 || iy != 0 {
                self.conn
                    .xtest_fake_input(X_MOTION_NOTIFY, 1, 0, self.root, ix, iy, 0)?;
                self.conn.flush()?;
            }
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
            // X11: btn 4 = scroll UP (content moves DOWN), btn 5 = scroll DOWN (content moves UP);
            //      btn 6 = scroll LEFT (content moves RIGHT), btn 7 = scroll RIGHT (content moves LEFT).
            let sign = if natural { 1.0 } else { -1.0 };
            self.scroll_rem_y += dy * sign;
            self.scroll_rem_x += dx * sign;
            let steps_y = (self.scroll_rem_y / SCROLL_PX_PER_STEP).trunc() as i32;
            let steps_x = (self.scroll_rem_x / SCROLL_PX_PER_STEP).trunc() as i32;
            self.scroll_rem_y -= (steps_y as f64) * SCROLL_PX_PER_STEP;
            self.scroll_rem_x -= (steps_x as f64) * SCROLL_PX_PER_STEP;

            for _ in 0..steps_y.abs() {
                let b = if steps_y > 0 { 4 } else { 5 };
                self.fake_button(b, true)?;
                self.fake_button(b, false)?;
            }
            for _ in 0..steps_x.abs() {
                let b = if steps_x > 0 { 6 } else { 7 };
                self.fake_button(b, true)?;
                self.fake_button(b, false)?;
            }
            Ok(())
        }

        fn button(&mut self, btn: MouseBtn, action: ButtonAction, count: u8) -> anyhow::Result<()> {
            let (xbtn, bit) = Self::btn_meta(btn);
            match action {
                ButtonAction::Down => {
                    self.held_buttons |= bit;
                    self.fake_button(xbtn, true)?;
                }
                ButtonAction::Up => {
                    self.held_buttons &= !bit;
                    self.fake_button(xbtn, false)?;
                }
                ButtonAction::Click => {
                    let clicks = count.max(1);
                    for i in 0..clicks {
                        if i > 0 {
                            std::thread::sleep(Duration::from_millis(12));
                        }
                        self.fake_button(xbtn, true)?;
                        self.fake_button(xbtn, false)?;
                    }
                }
            }
            Ok(())
        }

        fn pinch(&mut self, phase: ScrollPhase, delta_permille: i16) -> anyhow::Result<()> {
            if matches!(
                phase,
                ScrollPhase::MayBegin
                    | ScrollPhase::Began
                    | ScrollPhase::Ended
                    | ScrollPhase::Cancelled
            ) {
                self.pinch_acc = 0;
            }
            self.pinch_acc += delta_permille as i32;
            let ctrl_was_held = self.held_mods.ctrl;
            while self.pinch_acc.abs() >= PINCH_STEP_PERMILLE {
                let key_char = if self.pinch_acc > 0 {
                    self.pinch_acc -= PINCH_STEP_PERMILLE;
                    '='
                } else {
                    self.pinch_acc += PINCH_STEP_PERMILLE;
                    '-'
                };
                if !ctrl_was_held {
                    self.key(Key::Ctrl, true)?;
                }
                self.key_tap(Key::Char(key_char))?;
                if !ctrl_was_held {
                    self.key(Key::Ctrl, false)?;
                }
            }
            Ok(())
        }

        fn gesture(&mut self, action: &str) -> anyhow::Result<()> {
            match action {
                "mission_control" | "app_expose" => self.key_tap(Key::Cmd),
                "app_prev" => self.key_combo(&[Key::Alt, Key::Shift, Key::Tab]),
                "app_next" => self.key_combo(&[Key::Alt, Key::Tab]),
                "space_left" => self.key_combo(&[Key::Ctrl, Key::Alt, Key::Left]),
                "space_right" => self.key_combo(&[Key::Ctrl, Key::Alt, Key::Right]),
                "page_back" => self.key_combo(&[Key::Alt, Key::Left]),
                "page_forward" => self.key_combo(&[Key::Alt, Key::Right]),
                "show_desktop" => self.key_combo(&[Key::Ctrl, Key::Alt, Key::Char('d')]),
                "screenshot" => {
                    self.press_keysym(ks::PRINT, true)?;
                    self.press_keysym(ks::PRINT, false)
                }
                "lock_screen" => self.key_combo(&[Key::Cmd, Key::Char('l')]),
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
            let Some(keysym) = keysym_of_key(k) else {
                anyhow::bail!("unsupported key on X11: {k:?}");
            };
            if matches!(k, Key::Cmd | Key::Alt | Key::Ctrl | Key::Shift) {
                let Some(&(code, _)) = self.keymap.get(&keysym) else {
                    anyhow::bail!("modifier keysym 0x{keysym:x} missing from keymap");
                };
                self.fake_key(code, down)?;
                self.update_mod_track(k, down);
                return Ok(());
            }
            self.press_keysym(keysym, down)
        }

        fn text(&mut self, s: &str) -> anyhow::Result<()> {
            if s.is_empty() {
                return Ok(());
            }
            let normalized = s.replace("\r\n", "\n");
            let all_mappable_ascii = normalized
                .chars()
                .all(|c| c == '\n' || (c.is_ascii() && self.keymap.contains_key(&(c as u32))));
            if all_mappable_ascii {
                for ch in normalized.chars() {
                    if ch == '\n' {
                        self.key_tap(Key::Enter)?;
                    } else {
                        self.press_keysym(ch as u32, true)?;
                        self.press_keysym(ch as u32, false)?;
                    }
                }
                return Ok(());
            }

            // Non-ASCII (e.g. Chinese/Unicode): prefer xdotool if installed, else clipboard paste.
            if let Ok(status) = Command::new("xdotool")
                .args(["type", "--clearmodifiers", "--delay", "0", "--", &normalized])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                if status.success() {
                    return Ok(());
                }
            }
            linux_clipboard_set(&normalized)?;
            self.key_combo(&[Key::Ctrl, Key::Char('v')])
        }

        fn media(&mut self, action: MediaAction) -> anyhow::Result<()> {
            match action {
                MediaAction::DisplaySleep => {
                    let _ = self.release_all();
                    if self.conn.dpms_enable().is_ok()
                        && self
                            .conn
                            .dpms_force_level(DPMSMode::OFF)
                            .ok()
                            .and_then(|c| c.check().ok())
                            .is_some()
                    {
                        return Ok(());
                    }
                    return linux_display_power(true);
                }
                MediaAction::DisplayWake => {
                    if self
                        .conn
                        .dpms_force_level(DPMSMode::ON)
                        .ok()
                        .and_then(|c| c.check().ok())
                        .is_some()
                    {
                        return Ok(());
                    }
                    return linux_display_power(false);
                }
                _ => {}
            }
            let keysym = match action {
                MediaAction::PlayPause => 0x1008_ff14,  // XF86AudioPlay
                MediaAction::Next => 0x1008_ff17,       // XF86AudioNext
                MediaAction::Prev => 0x1008_ff16,       // XF86AudioPrev
                MediaAction::VolUp => 0x1008_ff13,      // XF86AudioRaiseVolume
                MediaAction::VolDown => 0x1008_ff11,    // XF86AudioLowerVolume
                MediaAction::Mute => 0x1008_ff12,       // XF86AudioMute
                MediaAction::BrightUp => 0x1008_ff02,   // XF86MonBrightnessUp
                MediaAction::BrightDown => 0x1008_ff03, // XF86MonBrightnessDown
                MediaAction::DisplaySleep | MediaAction::DisplayWake => unreachable!(),
            };
            let Some(&(code, _)) = self.keymap.get(&keysym) else {
                if !linux_media_cli_fallback(action) {
                    tracing::debug!("X11 media keysym 0x{keysym:x} not mapped in current keymap");
                }
                return Ok(());
            };
            self.fake_key(code, true)?;
            self.fake_key(code, false)
        }

        fn release_all(&mut self) -> anyhow::Result<()> {
            let held = self.held_buttons;
            self.held_buttons = 0;
            if (held & 1) != 0 {
                let _ = self.fake_button(1, false);
            }
            if (held & 2) != 0 {
                let _ = self.fake_button(3, false);
            }
            if (held & 4) != 0 {
                let _ = self.fake_button(2, false);
            }
            let _ = self.set_modifiers(ModifierState::default());
            self.move_rem_x = 0.0;
            self.move_rem_y = 0.0;
            self.scroll_rem_x = 0.0;
            self.scroll_rem_y = 0.0;
            self.pinch_acc = 0;
            Ok(())
        }

        fn clipboard_get(&self) -> anyhow::Result<String> {
            linux_clipboard_get()
        }

        fn clipboard_set(&mut self, text: &str) -> anyhow::Result<()> {
            linux_clipboard_set(text)
        }

        fn clipboard_set_image(&mut self, mime: &str, bytes: &[u8]) -> anyhow::Result<()> {
            linux_clipboard_set_image(mime, bytes)
        }

        fn open_url(&self, url: &str) -> anyhow::Result<()> {
            linux_open_url(url)
        }

        fn trusted(&self) -> bool {
            true
        }
    }
}

// ---------------------------------------------------------------------------
// /dev/uinput (Wayland / X-less Linux)
// ---------------------------------------------------------------------------

mod uinput {
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use palm_protocol::{ButtonAction, MediaAction, ModifierState, MouseBtn, ScrollPhase};

    use super::{
        HI_RES_PER_DETENT, HI_RES_PER_PX, PINCH_STEP_PERMILLE, linux_clipboard_get,
        linux_clipboard_set, linux_clipboard_set_image, linux_display_power, linux_open_url,
    };
    use crate::{InputBackend, Key};

    // linux/uinput.h ioctl request codes
    const UI_SET_EVBIT: u32 = 0x4004_5564;
    const UI_SET_KEYBIT: u32 = 0x4004_5565;
    const UI_SET_RELBIT: u32 = 0x4004_5566;
    const UI_DEV_CREATE: u32 = 0x5501;
    const UI_DEV_DESTROY: u32 = 0x5502;

    // linux/input-event-codes.h
    const EV_SYN: u16 = 0x00;
    const EV_KEY: u16 = 0x01;
    const EV_REL: u16 = 0x02;
    const REL_X: u16 = 0x00;
    const REL_Y: u16 = 0x01;
    const REL_HWHEEL: u16 = 0x06;
    const REL_WHEEL: u16 = 0x08;
    const REL_WHEEL_HI_RES: u16 = 0x0b;
    const REL_HWHEEL_HI_RES: u16 = 0x0c;
    const SYN_REPORT: u16 = 0;
    const BTN_LEFT: u16 = 0x110;
    const BTN_RIGHT: u16 = 0x111;
    const BTN_MIDDLE: u16 = 0x112;

    mod kc {
        pub const ESC: u16 = 1;
        pub const MINUS: u16 = 12;
        pub const EQUAL: u16 = 13;
        pub const BACKSPACE: u16 = 14;
        pub const TAB: u16 = 15;
        pub const LEFTBRACE: u16 = 26;
        pub const RIGHTBRACE: u16 = 27;
        pub const ENTER: u16 = 28;
        pub const LEFTCTRL: u16 = 29;
        pub const SEMICOLON: u16 = 39;
        pub const APOSTROPHE: u16 = 40;
        pub const GRAVE: u16 = 41;
        pub const LEFTSHIFT: u16 = 42;
        pub const BACKSLASH: u16 = 43;
        pub const COMMA: u16 = 51;
        pub const DOT: u16 = 52;
        pub const SLASH: u16 = 53;
        pub const LEFTALT: u16 = 56;
        pub const SPACE: u16 = 57;
        pub const CAPSLOCK: u16 = 58;
        pub const F1: u16 = 59;
        pub const F11: u16 = 87;
        pub const F12: u16 = 88;
        pub const SYSRQ: u16 = 99; // PrintScreen
        pub const HOME: u16 = 102;
        pub const UP: u16 = 103;
        pub const PAGEUP: u16 = 104;
        pub const LEFT: u16 = 105;
        pub const RIGHT: u16 = 106;
        pub const END: u16 = 107;
        pub const DOWN: u16 = 108;
        pub const PAGEDOWN: u16 = 109;
        pub const DELETE: u16 = 111;
        pub const MUTE: u16 = 113;
        pub const VOLUMEDOWN: u16 = 114;
        pub const VOLUMEUP: u16 = 115;
        pub const LEFTMETA: u16 = 125;
        pub const NEXTSONG: u16 = 163;
        pub const PLAYPAUSE: u16 = 164;
        pub const PREVIOUSSONG: u16 = 165;
        pub const BRIGHTNESSDOWN: u16 = 224;
        pub const BRIGHTNESSUP: u16 = 225;
    }

    fn keycode_of_char(c: char) -> Option<(u16, bool)> {
        let lower = c.to_ascii_lowercase();
        let is_upper = c.is_ascii_uppercase();
        if let Some(code) = match lower {
            'q' => Some(16),
            'w' => Some(17),
            'e' => Some(18),
            'r' => Some(19),
            't' => Some(20),
            'y' => Some(21),
            'u' => Some(22),
            'i' => Some(23),
            'o' => Some(24),
            'p' => Some(25),
            'a' => Some(30),
            's' => Some(31),
            'd' => Some(32),
            'f' => Some(33),
            'g' => Some(34),
            'h' => Some(35),
            'j' => Some(36),
            'k' => Some(37),
            'l' => Some(38),
            'z' => Some(44),
            'x' => Some(45),
            'c' => Some(46),
            'v' => Some(47),
            'b' => Some(48),
            'n' => Some(49),
            'm' => Some(50),
            _ => None,
        } {
            return Some((code, is_upper));
        }

        Some(match c {
            '1' => (2, false),
            '!' => (2, true),
            '2' => (3, false),
            '@' => (3, true),
            '3' => (4, false),
            '#' => (4, true),
            '4' => (5, false),
            '$' => (5, true),
            '5' => (6, false),
            '%' => (6, true),
            '6' => (7, false),
            '^' => (7, true),
            '7' => (8, false),
            '&' => (8, true),
            '8' => (9, false),
            '*' => (9, true),
            '9' => (10, false),
            '(' => (10, true),
            '0' => (11, false),
            ')' => (11, true),
            '-' => (kc::MINUS, false),
            '_' => (kc::MINUS, true),
            '=' => (kc::EQUAL, false),
            '+' => (kc::EQUAL, true),
            '[' => (kc::LEFTBRACE, false),
            '{' => (kc::LEFTBRACE, true),
            ']' => (kc::RIGHTBRACE, false),
            '}' => (kc::RIGHTBRACE, true),
            ';' => (kc::SEMICOLON, false),
            ':' => (kc::SEMICOLON, true),
            '\'' => (kc::APOSTROPHE, false),
            '"' => (kc::APOSTROPHE, true),
            '`' => (kc::GRAVE, false),
            '~' => (kc::GRAVE, true),
            '\\' => (kc::BACKSLASH, false),
            '|' => (kc::BACKSLASH, true),
            ',' => (kc::COMMA, false),
            '<' => (kc::COMMA, true),
            '.' => (kc::DOT, false),
            '>' => (kc::DOT, true),
            '/' => (kc::SLASH, false),
            '?' => (kc::SLASH, true),
            ' ' => (kc::SPACE, false),
            '\t' => (kc::TAB, false),
            _ => return None,
        })
    }

    fn keycode_of_key(k: Key) -> Option<(u16, bool)> {
        Some(match k {
            Key::Cmd => (kc::LEFTMETA, false),
            Key::Alt => (kc::LEFTALT, false),
            Key::Ctrl => (kc::LEFTCTRL, false),
            Key::Shift => (kc::LEFTSHIFT, false),
            Key::Caps => (kc::CAPSLOCK, false),
            Key::Enter => (kc::ENTER, false),
            Key::Esc => (kc::ESC, false),
            Key::Tab => (kc::TAB, false),
            Key::Space => (kc::SPACE, false),
            Key::Backspace => (kc::BACKSPACE, false),
            Key::Del => (kc::DELETE, false),
            Key::Home => (kc::HOME, false),
            Key::End => (kc::END, false),
            Key::PageUp => (kc::PAGEUP, false),
            Key::PageDown => (kc::PAGEDOWN, false),
            Key::Up => (kc::UP, false),
            Key::Down => (kc::DOWN, false),
            Key::Left => (kc::LEFT, false),
            Key::Right => (kc::RIGHT, false),
            Key::F(n) if (1..=10).contains(&n) => (kc::F1 + (n as u16 - 1), false),
            Key::F(11) => (kc::F11, false),
            Key::F(12) => (kc::F12, false),
            Key::Char(c) => return keycode_of_char(c),
            Key::Fn | Key::F(_) => return None,
        })
    }

    #[repr(C)]
    struct InputEvent {
        tv_sec: i64,
        tv_usec: i64,
        type_: u16,
        code: u16,
        value: i32,
    }

    pub struct UinputBackend {
        dev: File,
        held_buttons: u8,
        held_mods: ModifierState,
        move_rem_x: f64,
        move_rem_y: f64,
        scroll_hi_rem_x: f64,
        scroll_hi_rem_y: f64,
        scroll_detent_rem_x: i32,
        scroll_detent_rem_y: i32,
        pinch_acc: i32,
    }

    impl Drop for UinputBackend {
        fn drop(&mut self) {
            let _ = self.release_all();
            unsafe {
                let _ = libc::ioctl(self.dev.as_raw_fd(), UI_DEV_DESTROY as libc::Ioctl);
            }
        }
    }

    impl UinputBackend {
        pub fn open() -> anyhow::Result<Self> {
            let mut dev = OpenOptions::new().write(true).open("/dev/uinput")?;
            setup_uinput_device(&mut dev)?;
            Ok(Self {
                dev,
                held_buttons: 0,
                held_mods: ModifierState::default(),
                move_rem_x: 0.0,
                move_rem_y: 0.0,
                scroll_hi_rem_x: 0.0,
                scroll_hi_rem_y: 0.0,
                scroll_detent_rem_x: 0,
                scroll_detent_rem_y: 0,
                pinch_acc: 0,
            })
        }

        fn emit(&mut self, type_: u16, code: u16, value: i32) -> anyhow::Result<()> {
            let ev = InputEvent {
                tv_sec: 0,
                tv_usec: 0,
                type_,
                code,
                value,
            };
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    (&ev as *const InputEvent) as *const u8,
                    std::mem::size_of::<InputEvent>(),
                )
            };
            self.dev.write_all(bytes)?;
            Ok(())
        }

        fn syn(&mut self) -> anyhow::Result<()> {
            self.emit(EV_SYN, SYN_REPORT, 0)
        }

        fn btn_meta(btn: MouseBtn) -> (u16, u8) {
            match btn {
                MouseBtn::Left => (BTN_LEFT, 1),
                MouseBtn::Right => (BTN_RIGHT, 2),
                MouseBtn::Middle => (BTN_MIDDLE, 4),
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

    fn setup_uinput_device(dev: &mut File) -> anyhow::Result<()> {
        let fd = dev.as_raw_fd();
        let ioctl = |req: u32, val: u32| -> anyhow::Result<()> {
            let rc = unsafe { libc::ioctl(fd, req as libc::Ioctl, val as libc::c_int) };
            if rc < 0 {
                anyhow::bail!("uinput ioctl 0x{req:x} failed: {}", std::io::Error::last_os_error());
            }
            Ok(())
        };

        ioctl(UI_SET_EVBIT, EV_KEY as u32)?;
        ioctl(UI_SET_EVBIT, EV_REL as u32)?;
        for rel in [
            REL_X,
            REL_Y,
            REL_WHEEL,
            REL_HWHEEL,
            REL_WHEEL_HI_RES,
            REL_HWHEEL_HI_RES,
        ] {
            ioctl(UI_SET_RELBIT, rel as u32)?;
        }
        for btn in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
            ioctl(UI_SET_KEYBIT, btn as u32)?;
        }
        // Enable standard keyboard keys (1..=125) plus media & brightness keys.
        for code in 1u16..=125 {
            ioctl(UI_SET_KEYBIT, code as u32)?;
        }
        for code in [
            kc::PLAYPAUSE,
            kc::NEXTSONG,
            kc::PREVIOUSSONG,
            kc::BRIGHTNESSDOWN,
            kc::BRIGHTNESSUP,
        ] {
            ioctl(UI_SET_KEYBIT, code as u32)?;
        }

        // Legacy struct uinput_user_dev: name[80] + input_id(8B) + ff_effects_max(4B) + 4*64*4B abs arrays
        let mut setup = vec![0u8; 80 + 8 + 4 + 4 * 64 * 4];
        let name = b"Palm Virtual Touchpad";
        setup[..name.len()].copy_from_slice(name);
        // input_id.bustype = BUS_VIRTUAL (0x06)
        setup[80..82].copy_from_slice(&0x06u16.to_le_bytes());
        dev.write_all(&setup)?;
        let rc = unsafe { libc::ioctl(fd, UI_DEV_CREATE as libc::Ioctl) };
        if rc < 0 {
            anyhow::bail!("UI_DEV_CREATE failed: {}", std::io::Error::last_os_error());
        }
        Ok(())
    }

    impl InputBackend for UinputBackend {
        fn move_rel(&mut self, dx: f64, dy: f64) -> anyhow::Result<()> {
            let tx = self.move_rem_x + dx;
            let ty = self.move_rem_y + dy;
            let ix = tx.trunc() as i32;
            let iy = ty.trunc() as i32;
            self.move_rem_x = tx - (ix as f64);
            self.move_rem_y = ty - (iy as f64);
            if ix != 0 || iy != 0 {
                if ix != 0 {
                    self.emit(EV_REL, REL_X, ix)?;
                }
                if iy != 0 {
                    self.emit(EV_REL, REL_Y, iy)?;
                }
                self.syn()?;
            }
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
                self.scroll_hi_rem_x = 0.0;
                self.scroll_hi_rem_y = 0.0;
                self.scroll_detent_rem_x = 0;
                self.scroll_detent_rem_y = 0;
            }

            // Client sends finger displacement (+dy = finger down, +dx = finger right).
            // Linux REL_WHEEL > 0 scrolls UP (content moves DOWN).
            // Linux REL_HWHEEL > 0 scrolls RIGHT (content moves LEFT).
            // Kernel contract: 120 REL_WHEEL_HI_RES units == 1 REL_WHEEL detent.
            let sign_y = if natural { 1.0 } else { -1.0 };
            let sign_x = if natural { -1.0 } else { 1.0 };
            self.scroll_hi_rem_y += dy * HI_RES_PER_PX * sign_y;
            self.scroll_hi_rem_x += dx * HI_RES_PER_PX * sign_x;
            let hi_y = self.scroll_hi_rem_y.trunc() as i32;
            let hi_x = self.scroll_hi_rem_x.trunc() as i32;
            self.scroll_hi_rem_y -= hi_y as f64;
            self.scroll_hi_rem_x -= hi_x as f64;

            let mut emitted = false;
            if hi_y != 0 {
                self.emit(EV_REL, REL_WHEEL_HI_RES, hi_y)?;
                self.scroll_detent_rem_y += hi_y;
                emitted = true;
            }
            if hi_x != 0 {
                self.emit(EV_REL, REL_HWHEEL_HI_RES, hi_x)?;
                self.scroll_detent_rem_x += hi_x;
                emitted = true;
            }

            let steps_y = self.scroll_detent_rem_y / HI_RES_PER_DETENT;
            let steps_x = self.scroll_detent_rem_x / HI_RES_PER_DETENT;
            self.scroll_detent_rem_y -= steps_y * HI_RES_PER_DETENT;
            self.scroll_detent_rem_x -= steps_x * HI_RES_PER_DETENT;
            if steps_y != 0 {
                self.emit(EV_REL, REL_WHEEL, steps_y)?;
                emitted = true;
            }
            if steps_x != 0 {
                self.emit(EV_REL, REL_HWHEEL, steps_x)?;
                emitted = true;
            }
            if emitted {
                self.syn()?;
            }
            Ok(())
        }

        fn button(&mut self, btn: MouseBtn, action: ButtonAction, count: u8) -> anyhow::Result<()> {
            let (code, bit) = Self::btn_meta(btn);
            match action {
                ButtonAction::Down => {
                    self.held_buttons |= bit;
                    self.emit(EV_KEY, code, 1)?;
                    self.syn()?;
                }
                ButtonAction::Up => {
                    self.held_buttons &= !bit;
                    self.emit(EV_KEY, code, 0)?;
                    self.syn()?;
                }
                ButtonAction::Click => {
                    let clicks = count.max(1);
                    for i in 0..clicks {
                        if i > 0 {
                            std::thread::sleep(Duration::from_millis(12));
                        }
                        self.emit(EV_KEY, code, 1)?;
                        self.syn()?;
                        self.emit(EV_KEY, code, 0)?;
                        self.syn()?;
                    }
                }
            }
            Ok(())
        }

        fn pinch(&mut self, phase: ScrollPhase, delta_permille: i16) -> anyhow::Result<()> {
            if matches!(
                phase,
                ScrollPhase::MayBegin
                    | ScrollPhase::Began
                    | ScrollPhase::Ended
                    | ScrollPhase::Cancelled
            ) {
                self.pinch_acc = 0;
            }
            self.pinch_acc += delta_permille as i32;
            let ctrl_was_held = self.held_mods.ctrl;
            while self.pinch_acc.abs() >= PINCH_STEP_PERMILLE {
                let key_char = if self.pinch_acc > 0 {
                    self.pinch_acc -= PINCH_STEP_PERMILLE;
                    '='
                } else {
                    self.pinch_acc += PINCH_STEP_PERMILLE;
                    '-'
                };
                if !ctrl_was_held {
                    self.key(Key::Ctrl, true)?;
                }
                self.key_tap(Key::Char(key_char))?;
                if !ctrl_was_held {
                    self.key(Key::Ctrl, false)?;
                }
            }
            Ok(())
        }

        fn gesture(&mut self, action: &str) -> anyhow::Result<()> {
            match action {
                "mission_control" | "app_expose" => self.key_tap(Key::Cmd),
                "app_prev" => self.key_combo(&[Key::Alt, Key::Shift, Key::Tab]),
                "app_next" => self.key_combo(&[Key::Alt, Key::Tab]),
                "space_left" => self.key_combo(&[Key::Ctrl, Key::Alt, Key::Left]),
                "space_right" => self.key_combo(&[Key::Ctrl, Key::Alt, Key::Right]),
                "page_back" => self.key_combo(&[Key::Alt, Key::Left]),
                "page_forward" => self.key_combo(&[Key::Alt, Key::Right]),
                "show_desktop" => self.key_combo(&[Key::Ctrl, Key::Alt, Key::Char('d')]),
                "screenshot" => {
                    self.emit(EV_KEY, kc::SYSRQ, 1)?;
                    self.syn()?;
                    self.emit(EV_KEY, kc::SYSRQ, 0)?;
                    self.syn()
                }
                "lock_screen" => self.key_combo(&[Key::Cmd, Key::Char('l')]),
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
                keycode_of_key(k).ok_or_else(|| anyhow::anyhow!("unsupported key on uinput: {k:?}"))?;
            let auto_shift = needs_shift && !self.held_mods.shift;
            if down && auto_shift {
                self.emit(EV_KEY, kc::LEFTSHIFT, 1)?;
            }
            self.emit(EV_KEY, code, if down { 1 } else { 0 })?;
            if !down && auto_shift {
                self.emit(EV_KEY, kc::LEFTSHIFT, 0)?;
            }
            self.syn()?;
            self.update_mod_track(k, down);
            Ok(())
        }

        fn text(&mut self, s: &str) -> anyhow::Result<()> {
            if s.is_empty() {
                return Ok(());
            }
            let normalized = s.replace("\r\n", "\n");
            let all_ascii = normalized
                .chars()
                .all(|c| c == '\n' || keycode_of_char(c).is_some());
            if all_ascii {
                for ch in normalized.chars() {
                    if ch == '\n' {
                        self.key_tap(Key::Enter)?;
                    } else if let Some((code, shifted)) = keycode_of_char(ch) {
                        let auto_shift = shifted && !self.held_mods.shift;
                        if auto_shift {
                            self.emit(EV_KEY, kc::LEFTSHIFT, 1)?;
                        }
                        self.emit(EV_KEY, code, 1)?;
                        self.syn()?;
                        self.emit(EV_KEY, code, 0)?;
                        if auto_shift {
                            self.emit(EV_KEY, kc::LEFTSHIFT, 0)?;
                        }
                        self.syn()?;
                    }
                }
                return Ok(());
            }

            // Non-ASCII Unicode on Wayland/uinput: prefer native wtype (avoids clobbering clipboard),
            // otherwise fall back to clipboard + Ctrl+V.
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                if let Ok(status) = Command::new("wtype")
                    .args(["--", &normalized])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                {
                    if status.success() {
                        return Ok(());
                    }
                }
            }
            linux_clipboard_set(&normalized)?;
            self.key_combo(&[Key::Ctrl, Key::Char('v')])
        }

        fn media(&mut self, action: MediaAction) -> anyhow::Result<()> {
            match action {
                MediaAction::DisplaySleep => {
                    let _ = self.release_all();
                    return linux_display_power(true);
                }
                MediaAction::DisplayWake => {
                    return linux_display_power(false);
                }
                _ => {}
            }
            let code = match action {
                MediaAction::PlayPause => kc::PLAYPAUSE,
                MediaAction::Next => kc::NEXTSONG,
                MediaAction::Prev => kc::PREVIOUSSONG,
                MediaAction::VolUp => kc::VOLUMEUP,
                MediaAction::VolDown => kc::VOLUMEDOWN,
                MediaAction::Mute => kc::MUTE,
                MediaAction::BrightUp => kc::BRIGHTNESSUP,
                MediaAction::BrightDown => kc::BRIGHTNESSDOWN,
                MediaAction::DisplaySleep | MediaAction::DisplayWake => unreachable!(),
            };
            self.emit(EV_KEY, code, 1)?;
            self.syn()?;
            self.emit(EV_KEY, code, 0)?;
            self.syn()
        }

        fn release_all(&mut self) -> anyhow::Result<()> {
            let held = self.held_buttons;
            self.held_buttons = 0;
            let mut changed = false;
            if (held & 1) != 0 {
                let _ = self.emit(EV_KEY, BTN_LEFT, 0);
                changed = true;
            }
            if (held & 2) != 0 {
                let _ = self.emit(EV_KEY, BTN_RIGHT, 0);
                changed = true;
            }
            if (held & 4) != 0 {
                let _ = self.emit(EV_KEY, BTN_MIDDLE, 0);
                changed = true;
            }
            if changed {
                let _ = self.syn();
            }
            let _ = self.set_modifiers(ModifierState::default());
            self.move_rem_x = 0.0;
            self.move_rem_y = 0.0;
            self.scroll_hi_rem_x = 0.0;
            self.scroll_hi_rem_y = 0.0;
            self.scroll_detent_rem_x = 0;
            self.scroll_detent_rem_y = 0;
            self.pinch_acc = 0;
            Ok(())
        }

        fn clipboard_get(&self) -> anyhow::Result<String> {
            linux_clipboard_get()
        }

        fn clipboard_set(&mut self, text: &str) -> anyhow::Result<()> {
            linux_clipboard_set(text)
        }

        fn clipboard_set_image(&mut self, mime: &str, bytes: &[u8]) -> anyhow::Result<()> {
            linux_clipboard_set_image(mime, bytes)
        }

        fn open_url(&self, url: &str) -> anyhow::Result<()> {
            linux_open_url(url)
        }

        fn trusted(&self) -> bool {
            true
        }
    }
}

pub fn create_backend() -> Box<dyn InputBackend> {
    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE")
            .map(|v| v.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false);
    let has_display = std::env::var_os("DISPLAY").is_some();

    if is_wayland {
        match uinput::UinputBackend::open() {
            Ok(b) => {
                INPUT_AVAILABLE.store(true, Ordering::Relaxed);
                tracing::info!("input backend: Linux /dev/uinput (Wayland session)");
                return Box::new(b);
            }
            Err(e) => tracing::warn!(
                "/dev/uinput unavailable on Wayland ({e}); grant access via `sudo usermod -aG input $USER` or udev rule — falling back to XWayland XTEST if available"
            ),
        }
        if has_display {
            match x11::X11Backend::connect() {
                Ok(b) => {
                    INPUT_AVAILABLE.store(true, Ordering::Relaxed);
                    tracing::info!("input backend: Linux X11 XTEST (XWayland fallback)");
                    return Box::new(b);
                }
                Err(e) => tracing::warn!("XWayland XTEST fallback unavailable ({e})"),
            }
        }
    } else {
        if has_display {
            match x11::X11Backend::connect() {
                Ok(b) => {
                    INPUT_AVAILABLE.store(true, Ordering::Relaxed);
                    tracing::info!("input backend: Linux X11 (XTEST)");
                    return Box::new(b);
                }
                Err(e) => tracing::warn!("X11 XTEST unavailable ({e}), falling back to /dev/uinput"),
            }
        } else {
            tracing::info!("DISPLAY not set, trying /dev/uinput");
        }

        match uinput::UinputBackend::open() {
            Ok(b) => {
                INPUT_AVAILABLE.store(true, Ordering::Relaxed);
                tracing::info!("input backend: Linux /dev/uinput");
                return Box::new(b);
            }
            Err(e) => tracing::warn!(
                "/dev/uinput unavailable ({e}); for Wayland grant access via `sudo usermod -aG input $USER` or udev rule"
            ),
        }
    }

    INPUT_AVAILABLE.store(false, Ordering::Relaxed);
    tracing::warn!("no Linux input backend available; running with untrusted stub backend");
    Box::new(crate::stub::StubBackend::new(false))
}
