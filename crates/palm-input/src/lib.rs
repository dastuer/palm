//! Cross-platform input injection and clipboard abstraction for Palm v2.

use palm_protocol::{ButtonAction, MediaAction, MediaState, ModifierState, MouseBtn, ScrollPhase};

#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "linux")]
pub mod linux;
pub mod stub;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Key {
    Cmd,
    Alt,
    Ctrl,
    Shift,
    Fn,
    Caps,
    Enter,
    Esc,
    Tab,
    Space,
    Backspace,
    Del,
    Home,
    End,
    PageUp,
    PageDown,
    Up,
    Down,
    Left,
    Right,
    F(u8),
    Char(char),
}

pub fn parse_key(s: &str) -> Option<Key> {
    let lower = s.trim().to_ascii_lowercase();
    Some(match lower.as_str() {
        "cmd" | "super" | "meta" | "win" => Key::Cmd,
        "opt" | "alt" | "option" => Key::Alt,
        "ctrl" | "control" => Key::Ctrl,
        "shift" => Key::Shift,
        "fn" => Key::Fn,
        "caps" | "capslock" => Key::Caps,
        "enter" | "return" => Key::Enter,
        "esc" | "escape" => Key::Esc,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "backspace" | "bs" => Key::Backspace,
        "delete" | "del" => Key::Del,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "pgup" => Key::PageUp,
        "pagedown" | "pgdn" => Key::PageDown,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        s if s.starts_with('f') && s.len() <= 3 => {
            let n: u8 = s[1..].parse().ok()?;
            if (1..=12).contains(&n) {
                Key::F(n)
            } else {
                return None;
            }
        }
        _ => {
            let mut chars = s.chars();
            let c = chars.next()?;
            if chars.next().is_some() || !c.is_ascii_graphic() {
                return None;
            }
            Key::Char(c)
        }
    })
}

pub trait InputBackend: Send {
    /// Sub-pixel relative pointer movement in logical pixels.
    fn move_rel(&mut self, dx: f64, dy: f64) -> anyhow::Result<()>;

    /// Smooth scroll with native scroll/momentum phase; `dx`/`dy` are finger-displacement logical pixels.
    fn scroll(&mut self, phase: ScrollPhase, dx: f64, dy: f64, natural: bool)
        -> anyhow::Result<()>;

    /// Mouse button down/up/click (`count = 0` auto-tracks multi-click sequences).
    fn button(&mut self, btn: MouseBtn, action: ButtonAction, count: u8) -> anyhow::Result<()>;

    /// Two-finger pinch zoom (`delta_permille` = scale delta * 1000).
    fn pinch(&mut self, phase: ScrollPhase, delta_permille: i16) -> anyhow::Result<()>;

    /// High-level desktop gesture (`mission_control`, `app_expose`, `space_left`, `space_right`, `lock_screen`, `screenshot`, `none`).
    fn gesture(&mut self, action: &str) -> anyhow::Result<()>;

    /// Synchronize held modifier state (applies to both keyboard AND mouse/scroll events).
    fn set_modifiers(&mut self, mods: ModifierState) -> anyhow::Result<()>;

    fn key(&mut self, key: Key, down: bool) -> anyhow::Result<()>;

    fn key_tap(&mut self, key: Key) -> anyhow::Result<()> {
        self.key(key, true)?;
        self.key(key, false)
    }

    fn key_combo(&mut self, keys: &[Key]) -> anyhow::Result<()> {
        for &k in keys {
            self.key(k, true)?;
        }
        for &k in keys.iter().rev() {
            self.key(k, false)?;
        }
        Ok(())
    }

    /// Inject UTF-8 text (Chinese/Unicode/emoji + proper newline handling).
    fn text(&mut self, s: &str) -> anyhow::Result<()>;

    /// Inject system media or brightness key.
    fn media(&mut self, action: MediaAction) -> anyhow::Result<()>;

    /// Safety cleanup: release all held mouse buttons and modifier keys on disconnect/pause/revoke.
    fn release_all(&mut self) -> anyhow::Result<()>;

    fn clipboard_get(&self) -> anyhow::Result<String>;
    fn clipboard_set(&mut self, text: &str) -> anyhow::Result<()>;

    fn trusted(&self) -> bool;
    fn request_trust(&mut self) -> bool {
        false
    }
}

pub fn create_backend() -> Box<dyn InputBackend> {
    #[cfg(target_os = "macos")]
    return Box::new(macos::MacBackend::new());

    #[cfg(target_os = "windows")]
    return Box::new(windows::WindowsBackend::new());

    #[cfg(target_os = "linux")]
    return linux::create_backend();

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    return Box::new(stub::StubBackend);
}

/// Lock-free permission query so periodic trust watchers never contend with 120Hz pointer injection.
pub fn is_trusted_fast() -> bool {
    #[cfg(target_os = "macos")]
    return macos::is_process_trusted();

    #[cfg(not(target_os = "macos"))]
    return true;
}

/// Lock-free host audio/media state query (playing/paused, volume, mute, active app).
/// Uses documented public OS audio APIs with zero extra permissions.
pub fn query_media_state() -> MediaState {
    #[cfg(target_os = "macos")]
    return macos::query_media_state();

    #[cfg(not(target_os = "macos"))]
    return MediaState::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keys_works() {
        assert_eq!(parse_key("cmd"), Some(Key::Cmd));
        assert_eq!(parse_key("OPT"), Some(Key::Alt));
        assert_eq!(parse_key("pgup"), Some(Key::PageUp));
        assert_eq!(parse_key("f12"), Some(Key::F(12)));
        assert_eq!(parse_key("f13"), None);
        assert_eq!(parse_key("a"), Some(Key::Char('a')));
        assert_eq!(parse_key("-"), Some(Key::Char('-')));
        assert_eq!(parse_key("abc"), None);
    }
}
