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

pub const MAX_IMAGE_CLIPBOARD_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_URL_LEN: usize = 2048;

/// Strict HTTP/HTTPS URL validator to prevent file://, javascript:, or argument/shell injection.
pub fn validate_http_url(raw: &str) -> anyhow::Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        anyhow::bail!("URL is empty");
    }
    if trimmed.len() > MAX_URL_LEN {
        anyhow::bail!("URL exceeds {MAX_URL_LEN} bytes");
    }
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        anyhow::bail!("URL contains invalid control or whitespace characters");
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        anyhow::bail!("only http:// and https:// URLs are allowed");
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || host.starts_with('-') {
        anyhow::bail!("URL missing valid host");
    }
    Ok(trimmed.to_string())
}

/// Validates image MIME type, size limit, and magic header bytes.
pub fn validate_image_payload(mime: &str, bytes: &[u8]) -> anyhow::Result<&'static str> {
    if bytes.is_empty() {
        anyhow::bail!("image payload is empty");
    }
    if bytes.len() > MAX_IMAGE_CLIPBOARD_BYTES {
        anyhow::bail!("image payload exceeds 2 MB limit");
    }
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/png" => {
            if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                anyhow::bail!("invalid PNG header");
            }
            Ok("image/png")
        }
        "image/jpeg" | "image/jpg" => {
            if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
                anyhow::bail!("invalid JPEG header");
            }
            Ok("image/jpeg")
        }
        other => anyhow::bail!("unsupported image MIME type: {other}"),
    }
}

/// Zero-dependency bounded RFC 4648 base64 decoder (ignores ASCII whitespace).
pub fn decode_base64_bounded(input: &str, max_bytes: usize) -> anyhow::Result<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }

    let mut out = Vec::with_capacity((input.len() / 4).saturating_mul(3).min(max_bytes));
    let mut buf = [0u8; 4];
    let mut n = 0usize;
    let mut pad = 0usize;

    for &b in input.as_bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            buf[n] = 0;
            n += 1;
            pad += 1;
        } else {
            if pad > 0 {
                anyhow::bail!("invalid base64 padding");
            }
            let v = val(b).ok_or_else(|| anyhow::anyhow!("invalid base64 byte"))?;
            buf[n] = v;
            n += 1;
        }
        if n == 4 {
            if pad > 2 {
                anyhow::bail!("invalid base64 padding");
            }
            let emit = 3 - pad;
            if out.len() + emit > max_bytes {
                anyhow::bail!("decoded payload exceeds {max_bytes} bytes");
            }
            let triple = ((buf[0] as u32) << 18)
                | ((buf[1] as u32) << 12)
                | ((buf[2] as u32) << 6)
                | (buf[3] as u32);
            out.push(((triple >> 16) & 0xFF) as u8);
            if pad < 2 {
                out.push(((triple >> 8) & 0xFF) as u8);
            }
            if pad == 0 {
                out.push((triple & 0xFF) as u8);
            }
            n = 0;
            pad = 0;
        }
    }
    if n != 0 {
        anyhow::bail!("truncated base64 input");
    }
    Ok(out)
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

    /// High-level desktop gesture (`mission_control`, `app_expose`, `app_switcher`, `app_prev`, `app_next`,
    /// `space_left`, `space_right`, `page_back`, `page_forward`, `look_up`, `show_desktop`,
    /// `screenshot`, `lock_screen`, `display_sleep`, `none`).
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

    fn clipboard_set_image(&mut self, _mime: &str, _bytes: &[u8]) -> anyhow::Result<()> {
        anyhow::bail!("image clipboard unsupported on this platform")
    }

    fn open_url(&self, _url: &str) -> anyhow::Result<()> {
        anyhow::bail!("open_url unsupported on this platform")
    }

    /// Trigger the host OS native Paste shortcut (`Cmd+V` on macOS, `Ctrl+V` on Windows/Linux).
    fn paste(&mut self) -> anyhow::Result<()> {
        self.key_combo(&[Key::Ctrl, Key::Char('v')])
    }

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
    return Box::new(stub::StubBackend::default());
}

/// Lock-free permission query so periodic trust watchers never contend with 120Hz pointer injection.
pub fn is_trusted_fast() -> bool {
    #[cfg(target_os = "macos")]
    return macos::is_process_trusted();

    #[cfg(target_os = "linux")]
    return linux::is_input_available();

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    return true;
}

/// Lock-free host audio/media state query (playing/paused, volume, mute, active app).
/// Uses documented public OS audio APIs with zero extra permissions.
pub fn query_media_state() -> MediaState {
    #[cfg(target_os = "macos")]
    return macos::query_media_state();

    #[cfg(target_os = "windows")]
    return windows::query_media_state();

    #[cfg(target_os = "linux")]
    return linux::query_media_state();

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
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

    #[test]
    fn validate_http_url_accepts_web_and_rejects_dangerous_schemes() {
        assert_eq!(
            validate_http_url("  https://example.com/a?b=1&c=2  ").unwrap(),
            "https://example.com/a?b=1&c=2"
        );
        assert!(validate_http_url("http://192.168.1.1:8080/test").is_ok());
        assert!(validate_http_url("file:///etc/passwd").is_err());
        assert!(validate_http_url("javascript:alert(1)").is_err());
        assert!(validate_http_url("https://example.com/a\nb").is_err());
        assert!(validate_http_url("https://").is_err());
        assert!(validate_http_url("https://-flag").is_err());
    }

    #[test]
    fn validate_image_and_base64_work() {
        let png = b"\x89PNG\r\n\x1a\nrest";
        assert_eq!(validate_image_payload("image/png", png).unwrap(), "image/png");
        assert!(validate_image_payload("image/png", b"not-a-png").is_err());

        let jpg = [0xFFu8, 0xD8, 0xFF, 0xE0, 0x00];
        assert_eq!(validate_image_payload("image/jpg", &jpg).unwrap(), "image/jpeg");
        assert!(validate_image_payload("image/svg+xml", b"<svg/>").is_err());

        assert_eq!(decode_base64_bounded("SGVsbG8=", 16).unwrap(), b"Hello");
        assert_eq!(decode_base64_bounded("U2FsdA==", 16).unwrap(), b"Salt");
        assert!(decode_base64_bounded("SGVsbG8=", 3).is_err());
        assert!(decode_base64_bounded("!!!", 16).is_err());
    }
}
