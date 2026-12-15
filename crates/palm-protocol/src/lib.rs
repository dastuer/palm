//! Palm Protocol v2: binary Q4 fixed-point pointer frames + strongly-typed JSON control frames.
//!
//! Specification: `spec/protocol-v2.md`.

use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u8 = 2;
pub const Q4_SCALE: f32 = 16.0;

pub mod frame {
    pub const POINTER_MOVE: u8 = 0x01;
    pub const SCROLL: u8 = 0x02;
    pub const MOUSE_BUTTON: u8 = 0x03;
    pub const PINCH: u8 = 0x04;
    pub const GESTURE: u8 = 0x05;
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("binary frame too short: {0} bytes")]
    TooShort(usize),
    #[error("unknown binary frame type: 0x{0:02x}")]
    UnknownFrameType(u8),
    #[error("invalid enum value {field}={value}")]
    InvalidEnum { field: &'static str, value: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ScrollPhase {
    MayBegin = 0,
    Began = 1,
    Changed = 2,
    Ended = 3,
    MomentumBegin = 4,
    MomentumChanged = 5,
    MomentumEnd = 6,
    Cancelled = 7,
}

impl ScrollPhase {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        Ok(match v {
            0 => Self::MayBegin,
            1 => Self::Began,
            2 => Self::Changed,
            3 => Self::Ended,
            4 => Self::MomentumBegin,
            5 => Self::MomentumChanged,
            6 => Self::MomentumEnd,
            7 => Self::Cancelled,
            _ => return Err(ProtocolError::InvalidEnum { field: "phase", value: v }),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum MouseBtn {
    Left = 0,
    Right = 1,
    Middle = 2,
}

impl MouseBtn {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        Ok(match v {
            0 => Self::Left,
            1 => Self::Right,
            2 => Self::Middle,
            _ => return Err(ProtocolError::InvalidEnum { field: "btn", value: v }),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ButtonAction {
    Up = 0,
    Down = 1,
    Click = 2,
}

impl ButtonAction {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        Ok(match v {
            0 => Self::Up,
            1 => Self::Down,
            2 => Self::Click,
            _ => return Err(ProtocolError::InvalidEnum { field: "action", value: v }),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum GestureDir {
    Up = 0,
    Down = 1,
    Left = 2,
    Right = 3,
}

impl GestureDir {
    pub fn from_u8(v: u8) -> Result<Self, ProtocolError> {
        Ok(match v {
            0 => Self::Up,
            1 => Self::Down,
            2 => Self::Left,
            3 => Self::Right,
            _ => return Err(ProtocolError::InvalidEnum { field: "direction", value: v }),
        })
    }
}

/// Decoded high-frequency binary pointer / gesture frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerEvent {
    /// Relative movement in Q4 fixed-point (1/16 logical px).
    Move { dx_q4: i16, dy_q4: i16 },
    /// Two-finger scroll in Q4 fixed-point finger-displacement coordinates.
    Scroll {
        phase: ScrollPhase,
        dx_q4: i16,
        dy_q4: i16,
    },
    /// Mouse button press/release/click (`count = 0` means server auto-tracks multi-click).
    Button {
        btn: MouseBtn,
        action: ButtonAction,
        count: u8,
    },
    /// Two-finger pinch zoom delta in permille (scale delta * 1000).
    Pinch {
        phase: ScrollPhase,
        delta_permille: i16,
    },
    /// Three-finger directional swipe gesture.
    Gesture { fingers: u8, dir: GestureDir },
}

pub fn to_q4(px: f32) -> i16 {
    (px * Q4_SCALE)
        .round()
        .clamp(i16::MIN as f32, i16::MAX as f32) as i16
}

pub fn from_q4(q4: i16) -> f64 {
    (q4 as f64) / (Q4_SCALE as f64)
}

impl PointerEvent {
    pub fn decode(data: &[u8]) -> Result<Self, ProtocolError> {
        if data.is_empty() {
            return Err(ProtocolError::TooShort(0));
        }
        let le_i16 = |off: usize| i16::from_le_bytes([data[off], data[off + 1]]);
        match data[0] {
            frame::POINTER_MOVE => {
                if data.len() < 5 {
                    return Err(ProtocolError::TooShort(data.len()));
                }
                Ok(Self::Move {
                    dx_q4: le_i16(1),
                    dy_q4: le_i16(3),
                })
            }
            frame::SCROLL => {
                if data.len() < 6 {
                    return Err(ProtocolError::TooShort(data.len()));
                }
                Ok(Self::Scroll {
                    phase: ScrollPhase::from_u8(data[1])?,
                    dx_q4: le_i16(2),
                    dy_q4: le_i16(4),
                })
            }
            frame::MOUSE_BUTTON => {
                if data.len() < 4 {
                    return Err(ProtocolError::TooShort(data.len()));
                }
                Ok(Self::Button {
                    btn: MouseBtn::from_u8(data[1])?,
                    action: ButtonAction::from_u8(data[2])?,
                    count: data[3].min(3),
                })
            }
            frame::PINCH => {
                if data.len() < 4 {
                    return Err(ProtocolError::TooShort(data.len()));
                }
                Ok(Self::Pinch {
                    phase: ScrollPhase::from_u8(data[1])?,
                    delta_permille: le_i16(2),
                })
            }
            frame::GESTURE => {
                if data.len() < 3 {
                    return Err(ProtocolError::TooShort(data.len()));
                }
                Ok(Self::Gesture {
                    fingers: data[1],
                    dir: GestureDir::from_u8(data[2])?,
                })
            }
            other => Err(ProtocolError::UnknownFrameType(other)),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        match *self {
            Self::Move { dx_q4, dy_q4 } => {
                let mut out = Vec::with_capacity(5);
                out.push(frame::POINTER_MOVE);
                out.extend_from_slice(&dx_q4.to_le_bytes());
                out.extend_from_slice(&dy_q4.to_le_bytes());
                out
            }
            Self::Scroll { phase, dx_q4, dy_q4 } => {
                let mut out = Vec::with_capacity(6);
                out.push(frame::SCROLL);
                out.push(phase as u8);
                out.extend_from_slice(&dx_q4.to_le_bytes());
                out.extend_from_slice(&dy_q4.to_le_bytes());
                out
            }
            Self::Button { btn, action, count } => {
                vec![frame::MOUSE_BUTTON, btn as u8, action as u8, count]
            }
            Self::Pinch {
                phase,
                delta_permille,
            } => {
                let mut out = Vec::with_capacity(4);
                out.push(frame::PINCH);
                out.push(phase as u8);
                out.extend_from_slice(&delta_permille.to_le_bytes());
                out
            }
            Self::Gesture { fingers, dir } => {
                vec![frame::GESTURE, fingers, dir as u8]
            }
        }
    }
}

// ---------------------------------------------------------------------------
// JSON control messages
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HostPrefs {
    pub natural_scroll: bool,
    pub g3_up: String,
    pub g3_down: String,
    pub g3_left: String,
    pub g3_right: String,
}

impl Default for HostPrefs {
    fn default() -> Self {
        Self {
            natural_scroll: true,
            g3_up: "mission_control".into(),
            g3_down: "app_expose".into(),
            g3_left: "app_prev".into(),
            g3_right: "app_next".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MediaAction {
    PlayPause,
    Next,
    Prev,
    VolUp,
    VolDown,
    Mute,
    BrightUp,
    BrightDown,
    DisplaySleep,
    DisplayWake,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct ModifierState {
    #[serde(default)]
    pub cmd: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    Hello {
        protocol: u8,
        device_id: String,
        device_name: String,
        #[serde(default)]
        platform: String,
        #[serde(default)]
        app_version: String,
    },
    PairCred {
        cred: String,
    },
    PairToken {
        token: String,
    },
    PairRequest {},
    PairCode {
        code: String,
    },
    Key {
        key: String,
        down: bool,
    },
    KeyTap {
        key: String,
    },
    KeyCombo {
        keys: Vec<String>,
    },
    Modifiers {
        #[serde(default)]
        cmd: bool,
        #[serde(default)]
        alt: bool,
        #[serde(default)]
        ctrl: bool,
        #[serde(default)]
        shift: bool,
    },
    Text {
        text: String,
    },
    Backspace {
        #[serde(default = "default_one")]
        count: u32,
    },
    Media {
        action: MediaAction,
    },
    ClipboardSet {
        text: String,
        #[serde(default)]
        paste: bool,
    },
    ClipboardSetImage {
        mime: String,
        data_b64: String,
        #[serde(default)]
        paste: bool,
    },
    ClipboardGet {},
    OpenUrl {
        url: String,
    },
    FileAck {
        id: String,
        status: String,
    },
    UpdatePrefs {
        #[serde(default)]
        natural_scroll: Option<bool>,
        #[serde(default)]
        g3_up: Option<String>,
        #[serde(default)]
        g3_down: Option<String>,
        #[serde(default)]
        g3_left: Option<String>,
        #[serde(default)]
        g3_right: Option<String>,
    },
    Ping {
        ts: u64,
        #[serde(default)]
        rtt_ms: Option<u32>,
    },
}

fn default_one() -> u32 {
    1
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MediaState {
    pub is_playing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    #[serde(default)]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    Welcome {
        protocol: u8,
        server_id: String,
        server_name: String,
        os: String,
        version: String,
        trusted: bool,
        paused: bool,
        clipboard_enabled: bool,
        prefs: HostPrefs,
    },
    PairPending {
        request_id: String,
        code: String,
        expires_in: u64,
    },
    PairOk {
        cred: String,
        server_id: String,
        server_name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        udp_port: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        udp_token: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file_token: Option<String>,
    },
    PairErr {
        code: String,
        message: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        retry_after_secs: Option<u64>,
    },
    ClipboardData {
        text: String,
    },
    HostStatus {
        trusted: bool,
        paused: bool,
        server_name: String,
        clipboard_enabled: bool,
        prefs: HostPrefs,
    },
    MediaStatus {
        is_playing: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        volume: Option<u8>,
        #[serde(default)]
        muted: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        artist: Option<String>,
    },
    FileOffer {
        id: String,
        name: String,
        size: u64,
        mime: String,
        created_at: u64,
    },
    FileRemoved {
        id: String,
    },
    Pong {
        ts: u64,
    },
    ActionAck {
        action: String,
        message: String,
    },
    Error {
        code: String,
        message: String,
    },
}

impl From<MediaState> for ServerMessage {
    fn from(m: MediaState) -> Self {
        Self::MediaStatus {
            is_playing: m.is_playing,
            volume: m.volume,
            muted: m.muted,
            app_name: m.app_name,
            title: m.title,
            artist: m.artist,
        }
    }
}

// ---------------------------------------------------------------------------
// Authenticated UDP Fast-Path Datagrams (eliminates Wi-Fi TCP HoL blocking)
// ---------------------------------------------------------------------------

pub const UDP_OP_MOVE: u8 = 0x01;
pub const UDP_OP_PING: u8 = 0x02;
pub const UDP_OP_STOP: u8 = 0x03;
pub const UDP_OP_PONG: u8 = 0x82;

pub const UDP_PING_LEN: usize = 9;
pub const UDP_STOP_LEN: usize = 9;
pub const UDP_MOVE_LEN: usize = 21;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UdpPacket {
    /// 9-byte handshake probe: `[0x02][token: u64 LE]`
    Ping { token: u64 },
    /// 9-byte handshake ack: `[0x82][token: u64 LE]`
    Pong { token: u64 },
    /// 9-byte finger-lift / stroke-end marker: `[0x03][token: u64 LE]`
    Stop { token: u64 },
    /// 21-byte cumulative Q4 pointer state:
    /// `[0x01][token: u64 LE][seq: u32 LE][cum_x_q4: i32 LE][cum_y_q4: i32 LE]`
    Move {
        token: u64,
        seq: u32,
        cum_x_q4: i32,
        cum_y_q4: i32,
    },
}

impl UdpPacket {
    pub fn encode(&self) -> Vec<u8> {
        match *self {
            Self::Ping { token } => {
                let mut b = Vec::with_capacity(UDP_PING_LEN);
                b.push(UDP_OP_PING);
                b.extend_from_slice(&token.to_le_bytes());
                b
            }
            Self::Pong { token } => {
                let mut b = Vec::with_capacity(UDP_PING_LEN);
                b.push(UDP_OP_PONG);
                b.extend_from_slice(&token.to_le_bytes());
                b
            }
            Self::Stop { token } => {
                let mut b = Vec::with_capacity(UDP_STOP_LEN);
                b.push(UDP_OP_STOP);
                b.extend_from_slice(&token.to_le_bytes());
                b
            }
            Self::Move {
                token,
                seq,
                cum_x_q4,
                cum_y_q4,
            } => {
                let mut b = Vec::with_capacity(UDP_MOVE_LEN);
                b.push(UDP_OP_MOVE);
                b.extend_from_slice(&token.to_le_bytes());
                b.extend_from_slice(&seq.to_le_bytes());
                b.extend_from_slice(&cum_x_q4.to_le_bytes());
                b.extend_from_slice(&cum_y_q4.to_le_bytes());
                b
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        if bytes.is_empty() {
            return Err(ProtocolError::TooShort(0));
        }
        match bytes[0] {
            UDP_OP_PING => {
                if bytes.len() != UDP_PING_LEN {
                    return Err(ProtocolError::TooShort(bytes.len()));
                }
                let token = u64::from_le_bytes(bytes[1..9].try_into().unwrap());
                Ok(Self::Ping { token })
            }
            UDP_OP_PONG => {
                if bytes.len() != UDP_PING_LEN {
                    return Err(ProtocolError::TooShort(bytes.len()));
                }
                let token = u64::from_le_bytes(bytes[1..9].try_into().unwrap());
                Ok(Self::Pong { token })
            }
            UDP_OP_STOP => {
                if bytes.len() != UDP_STOP_LEN {
                    return Err(ProtocolError::TooShort(bytes.len()));
                }
                let token = u64::from_le_bytes(bytes[1..9].try_into().unwrap());
                Ok(Self::Stop { token })
            }
            UDP_OP_MOVE => {
                if bytes.len() != UDP_MOVE_LEN {
                    return Err(ProtocolError::TooShort(bytes.len()));
                }
                let token = u64::from_le_bytes(bytes[1..9].try_into().unwrap());
                let seq = u32::from_le_bytes(bytes[9..13].try_into().unwrap());
                let cum_x_q4 = i32::from_le_bytes(bytes[13..17].try_into().unwrap());
                let cum_y_q4 = i32::from_le_bytes(bytes[17..21].try_into().unwrap());
                Ok(Self::Move {
                    token,
                    seq,
                    cum_x_q4,
                    cum_y_q4,
                })
            }
            op => Err(ProtocolError::UnknownFrameType(op)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn golden_vectors_match() {
        let raw = include_str!("../../../spec/gesture-vectors.json");
        let doc: serde_json::Value = serde_json::from_str(raw).unwrap();

        for item in doc["move_frames"].as_array().unwrap() {
            let dx = item["dx"].as_f64().unwrap() as f32;
            let dy = item["dy"].as_f64().unwrap() as f32;
            let ev = PointerEvent::Move {
                dx_q4: to_q4(dx),
                dy_q4: to_q4(dy),
            };
            let encoded = ev.encode();
            assert_eq!(hex(&encoded), item["bytes_hex"].as_str().unwrap());
            assert_eq!(PointerEvent::decode(&encoded).unwrap(), ev);
        }

        for item in doc["scroll_frames"].as_array().unwrap() {
            let phase = ScrollPhase::from_u8(item["phase"].as_u64().unwrap() as u8).unwrap();
            let dx = item["dx"].as_f64().unwrap() as f32;
            let dy = item["dy"].as_f64().unwrap() as f32;
            let ev = PointerEvent::Scroll {
                phase,
                dx_q4: to_q4(dx),
                dy_q4: to_q4(dy),
            };
            let encoded = ev.encode();
            assert_eq!(hex(&encoded), item["bytes_hex"].as_str().unwrap());
            assert_eq!(PointerEvent::decode(&encoded).unwrap(), ev);
        }

        for item in doc["button_frames"].as_array().unwrap() {
            let ev = PointerEvent::Button {
                btn: MouseBtn::from_u8(item["btn"].as_u64().unwrap() as u8).unwrap(),
                action: ButtonAction::from_u8(item["action"].as_u64().unwrap() as u8).unwrap(),
                count: item["count"].as_u64().unwrap() as u8,
            };
            let encoded = ev.encode();
            assert_eq!(hex(&encoded), item["bytes_hex"].as_str().unwrap());
            assert_eq!(PointerEvent::decode(&encoded).unwrap(), ev);
        }

        for item in doc["pinch_frames"].as_array().unwrap() {
            let ev = PointerEvent::Pinch {
                phase: ScrollPhase::from_u8(item["phase"].as_u64().unwrap() as u8).unwrap(),
                delta_permille: item["delta_permille"].as_i64().unwrap() as i16,
            };
            let encoded = ev.encode();
            assert_eq!(hex(&encoded), item["bytes_hex"].as_str().unwrap());
            assert_eq!(PointerEvent::decode(&encoded).unwrap(), ev);
        }

        for item in doc["gesture_frames"].as_array().unwrap() {
            let ev = PointerEvent::Gesture {
                fingers: item["fingers"].as_u64().unwrap() as u8,
                dir: GestureDir::from_u8(item["direction"].as_u64().unwrap() as u8).unwrap(),
            };
            let encoded = ev.encode();
            assert_eq!(hex(&encoded), item["bytes_hex"].as_str().unwrap());
            assert_eq!(PointerEvent::decode(&encoded).unwrap(), ev);
        }

        for item in doc["udp_move_packets"].as_array().unwrap() {
            let token = u64::from_str_radix(item["token_hex"].as_str().unwrap(), 16).unwrap();
            let pkt = UdpPacket::Move {
                token,
                seq: item["seq"].as_u64().unwrap() as u32,
                cum_x_q4: item["cum_x_q4"].as_i64().unwrap() as i32,
                cum_y_q4: item["cum_y_q4"].as_i64().unwrap() as i32,
            };
            let encoded = pkt.encode();
            assert_eq!(hex(&encoded), item["bytes_hex"].as_str().unwrap());
            assert_eq!(UdpPacket::decode(&encoded).unwrap(), pkt);
        }
    }

    #[test]
    fn json_control_roundtrip() {
        let hello = ClientMessage::Hello {
            protocol: PROTOCOL_VERSION,
            device_id: "dev-1".into(),
            device_name: "Pixel 9".into(),
            platform: "android".into(),
            app_version: "2.0.0".into(),
        };
        let s = serde_json::to_string(&hello).unwrap();
        assert!(s.contains(r#""type":"hello""#));
        assert_eq!(serde_json::from_str::<ClientMessage>(&s).unwrap(), hello);

        let media = ClientMessage::Media {
            action: MediaAction::BrightUp,
        };
        let s = serde_json::to_string(&media).unwrap();
        assert_eq!(s, r#"{"type":"media","action":"bright_up"}"#);
        assert_eq!(serde_json::from_str::<ClientMessage>(&s).unwrap(), media);

        let sleep = ClientMessage::Media {
            action: MediaAction::DisplaySleep,
        };
        let sleep_json = serde_json::to_string(&sleep).unwrap();
        assert_eq!(sleep_json, r#"{"type":"media","action":"display_sleep"}"#);
        assert_eq!(
            serde_json::from_str::<ClientMessage>(&sleep_json).unwrap(),
            sleep
        );

        let wake = ClientMessage::Media {
            action: MediaAction::DisplayWake,
        };
        let wake_json = serde_json::to_string(&wake).unwrap();
        assert_eq!(wake_json, r#"{"type":"media","action":"display_wake"}"#);
        assert_eq!(
            serde_json::from_str::<ClientMessage>(&wake_json).unwrap(),
            wake
        );

        let ms = ServerMessage::from(MediaState {
            is_playing: true,
            volume: Some(44),
            muted: false,
            app_name: Some("MusicFreeDesktop".into()),
            title: Some("晴天".into()),
            artist: Some("周杰伦".into()),
        });
        let ms_json = serde_json::to_string(&ms).unwrap();
        assert_eq!(
            ms_json,
            r#"{"type":"media_status","is_playing":true,"volume":44,"muted":false,"app_name":"MusicFreeDesktop","title":"晴天","artist":"周杰伦"}"#
        );
        assert_eq!(serde_json::from_str::<ServerMessage>(&ms_json).unwrap(), ms);

        // Backwards compatibility: old clipboard_set without `paste` defaults to paste=false.
        let legacy_clip: ClientMessage =
            serde_json::from_str(r#"{"type":"clipboard_set","text":"hi"}"#).unwrap();
        assert_eq!(
            legacy_clip,
            ClientMessage::ClipboardSet {
                text: "hi".into(),
                paste: false
            }
        );

        let open_url = ClientMessage::OpenUrl {
            url: "https://example.com".into(),
        };
        let u_json = serde_json::to_string(&open_url).unwrap();
        assert_eq!(serde_json::from_str::<ClientMessage>(&u_json).unwrap(), open_url);

        // Backwards compatibility: legacy HostPrefs/UpdatePrefs containing removed g4_* fields ignore them cleanly.
        let legacy_prefs: HostPrefs = serde_json::from_str(
            r#"{"natural_scroll":false,"g3_up":"none","g3_down":"none","g3_left":"page_back","g4_up":"show_desktop","g4_right":"space_right"}"#,
        )
        .unwrap();
        assert!(!legacy_prefs.natural_scroll);
        assert_eq!(legacy_prefs.g3_left, "page_back");
        assert_eq!(legacy_prefs.g3_right, "app_next");

        let legacy_update: ClientMessage = serde_json::from_str(
            r#"{"type":"update_prefs","g3_up":"show_desktop","g4_up":"lock_screen"}"#,
        )
        .unwrap();
        assert_eq!(
            legacy_update,
            ClientMessage::UpdatePrefs {
                natural_scroll: None,
                g3_up: Some("show_desktop".into()),
                g3_down: None,
                g3_left: None,
                g3_right: None,
            }
        );

        // File transfer signaling + PairOk backwards compatibility.
        let legacy_pair_ok: ServerMessage = serde_json::from_str(
            r#"{"type":"pair_ok","cred":"c","server_id":"s","server_name":"Mac"}"#,
        )
        .unwrap();
        assert_eq!(
            legacy_pair_ok,
            ServerMessage::PairOk {
                cred: "c".into(),
                server_id: "s".into(),
                server_name: "Mac".into(),
                udp_port: None,
                udp_token: None,
                file_token: None,
            }
        );

        let offer = ServerMessage::FileOffer {
            id: "f123".into(),
            name: "测试文档.pdf".into(),
            size: 123456,
            mime: "application/pdf".into(),
            created_at: 1_700_000_000,
        };
        let offer_json = serde_json::to_string(&offer).unwrap();
        assert_eq!(serde_json::from_str::<ServerMessage>(&offer_json).unwrap(), offer);

        let removed = ServerMessage::FileRemoved { id: "f123".into() };
        let rem_json = serde_json::to_string(&removed).unwrap();
        assert_eq!(serde_json::from_str::<ServerMessage>(&rem_json).unwrap(), removed);

        let ack = ClientMessage::FileAck {
            id: "f123".into(),
            status: "downloaded".into(),
        };
        let ack_json = serde_json::to_string(&ack).unwrap();
        assert_eq!(serde_json::from_str::<ClientMessage>(&ack_json).unwrap(), ack);
    }

    #[test]
    fn decode_rejects_malformed() {
        assert_eq!(PointerEvent::decode(&[]), Err(ProtocolError::TooShort(0)));
        assert_eq!(
            PointerEvent::decode(&[0x01, 0x00]),
            Err(ProtocolError::TooShort(2))
        );
        assert_eq!(
            PointerEvent::decode(&[0x02, 99, 0, 0, 0, 0]),
            Err(ProtocolError::InvalidEnum {
                field: "phase",
                value: 99
            })
        );
        assert_eq!(
            PointerEvent::decode(&[0xff]),
            Err(ProtocolError::UnknownFrameType(0xff))
        );
    }
}
