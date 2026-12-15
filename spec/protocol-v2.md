# Palm Protocol v2

Palm v2 uses a single WebSocket connection (`/ws`) carrying two clean channels:

- **Binary frames**: High-frequency pointer, scroll, button, pinch, and multi-finger gesture events (little-endian, fixed layout, Q4 fixed-point `1/16 px` sub-pixel precision).
- **Text frames**: Strongly-typed JSON control messages (`"type"` discriminator) for handshake, secure pairing, keyboard/IME, media keys, clipboard sync, host status push, and RTT ping/pong.

## 1. Design Principles

1. **Single scaling responsibility**: Clients normalize touch input into density-independent logical units (dp/pt), apply user sensitivity & acceleration curves, and emit Q4 fixed-point deltas (`px * 16`). The server **never** re-multiplies sensitivity or scroll speed; it only accumulates Q4 sub-pixel remainders and applies OS direction mapping (`natural_scroll`).
2. **Secure by default**: No unauthenticated open pairing. Clients authenticate via:
   - Saved high-entropy device credential (`pair_cred`, stored hashed on server),
   - One-time QR token (`pair_token`), or
   - LAN discovery approval (`pair_request` → 6-digit verification code displayed on both phone & Mac → approve on Mac or submit `pair_code`).
3. **Management plane isolation**: All admin actions (device revocation, pair approval, QR rotation, config edits, file offers) run exclusively over a local owner-only Unix Domain Socket (`0600`) or an authenticated `127.0.0.1` loopback console (256-bit per-run token + strict `Host`/`Origin` validation), never on the LAN HTTP port.

## 2. Binary Frames (Client → Server, Active Session Only)

All multi-byte integers are **little-endian**. `Q4` values represent `round(logical_px * 16)`.

| Type | Byte | Length | Layout | Semantics |
| --- | --- | --- | --- | --- |
| `POINTER_MOVE` | `0x01` | 5 B | `[u8 0x01][i16 dx_q4][i16 dy_q4]` | Relative pointer movement (`+x` right, `+y` down) |
| `SCROLL` | `0x02` | 6 B | `[u8 0x02][u8 phase][i16 dx_q4][i16 dy_q4]` | Finger displacement (`+x` finger right, `+y` finger down) |
| `MOUSE_BUTTON` | `0x03` | 4 B | `[u8 0x03][u8 btn][u8 action][u8 count]` | `btn`: `0=Left, 1=Right, 2=Middle`; `action`: `0=Up, 1=Down, 2=Click`; `count`: `0=auto`, `1..3=explicit` |
| `PINCH` | `0x04` | 4 B | `[u8 0x04][u8 phase][i16 delta_permille]` | `delta_permille`: scale delta × 1000 (`+` zoom in, `-` zoom out) |
| `GESTURE` | `0x05` | 3 B | `[u8 0x05][u8 fingers][u8 direction]` | `fingers`: `3` (others ignored); `direction`: `0=Up, 1=Down, 2=Left, 3=Right` |

### Scroll / Pinch Phases (`u8`)

| Value | Name | Meaning |
| --- | --- | --- |
| `0` | `MayBegin` | Two fingers touched down |
| `1` | `Began` | Active scroll / pinch started |
| `2` | `Changed` | Active scroll / pinch delta |
| `3` | `Ended` | Fingers lifted (before inertia) |
| `4` | `MomentumBegin` | First inertia frame |
| `5` | `MomentumChanged` | Subsequent inertia frames |
| `6` | `MomentumEnd` | Inertia coasted to stop |
| `7` | `Cancelled` | Immediately cancelled (e.g., finger touched down during inertia) |

## 3. JSON Control Frames (`"type"` tagged)

### Client → Server

- `hello`: `{ "type": "hello", "protocol": 2, "device_id": "...", "device_name": "...", "platform": "android", "app_version": "2.0.0" }`
- `pair_cred`: `{ "type": "pair_cred", "cred": "..." }`
- `pair_token`: `{ "type": "pair_token", "token": "..." }`
- `pair_request`: `{ "type": "pair_request" }`
- `pair_code`: `{ "type": "pair_code", "code": "482917" }`
- `key`: `{ "type": "key", "key": "enter", "down": true }`
- `key_tap`: `{ "type": "key_tap", "key": "esc" }`
- `key_combo`: `{ "type": "key_combo", "keys": ["cmd", "c"] }`
- `modifiers`: `{ "type": "modifiers", "cmd": true, "alt": false, "ctrl": false, "shift": false }`
- `text`: `{ "type": "text", "text": "你好世界" }`
- `backspace`: `{ "type": "backspace", "count": 1 }`
- `media`: `{ "type": "media", "action": "play_pause" | "next" | "prev" | "vol_up" | "vol_down" | "mute" | "bright_up" | "bright_down" | "display_sleep" | "display_wake" }` (`display_sleep` puts all attached built-in/HDMI/DP monitors into OS DPMS sleep without sleeping the host; `display_wake` wakes them back up)
- `clipboard_set`: `{ "type": "clipboard_set", "text": "...", "paste": false }` (`paste` optional, default `false`; when `true`, writes clipboard and triggers host Paste shortcut)
- `clipboard_set_image`: `{ "type": "clipboard_set_image", "mime": "image/png" | "image/jpeg", "data_b64": "...", "paste": false }` (writes decoded image bytes ≤ 2 MB to host clipboard and optionally pastes)
- `clipboard_get`: `{ "type": "clipboard_get" }`
- `open_url`: `{ "type": "open_url", "url": "https://..." }` (strictly validated `http://` or `https://` URL opened in host default browser)
- `file_ack`: `{ "type": "file_ack", "id": "...", "status": "downloaded" | "dismissed" }` (reports client download completion or dismissal for a host-offered file)
- `update_prefs`: `{ "type": "update_prefs", "natural_scroll": true, "g3_up": "mission_control", ... }`
- `ping`: `{ "type": "ping", "ts": 1700000000000, "rtt_ms": 5 }` (strict unsigned integer ms; optional `rtt_ms` carries client's last measured round-trip RTT)

### Server → Client

- `welcome`: `{ "type": "welcome", "protocol": 2, "server_id": "...", "server_name": "...", "os": "macos", "version": "2.0.0", "trusted": true, "paused": false, "clipboard_enabled": true, "prefs": { ... } }`
- `pair_pending`: `{ "type": "pair_pending", "request_id": "...", "code": "482917", "expires_in": 60 }`
- `pair_ok`: `{ "type": "pair_ok", "cred": "...", "server_id": "...", "server_name": "...", "udp_port": 8787, "udp_token": "0123456789abcdef", "file_token": "..." }` (`udp_port`/`udp_token` optional for zero-HoL UDP pointer fast-path; `file_token` optional 256-bit per-session bearer token for authenticated HTTP streaming file transfer)
- `pair_err`: `{ "type": "pair_err", "code": "...", "message": "...", "retry_after_secs": null }`
- `clipboard_data`: `{ "type": "clipboard_data", "text": "..." }`
- `host_status`: `{ "type": "host_status", "trusted": true, "paused": false, "server_name": "...", "clipboard_enabled": true, "prefs": { ... } }`
- `media_status`: `{ "type": "media_status", "is_playing": true, "volume": 44, "muted": false, "app_name": "MusicFreeDesktop", "title": "...", "artist": "..." }` (sent after authentication and whenever host audio playback/track/volume/mute changes; `title`/`artist`/`app_name`/`volume` optional)
- `file_offer`: `{ "type": "file_offer", "id": "...", "name": "report.pdf", "size": 1048576, "mime": "application/pdf", "created_at": 1700000000 }` (pushed immediately when the host offers a file for the client to download via `/api/files/{id}`)
- `file_removed`: `{ "type": "file_removed", "id": "..." }` (pushed when the host removes or cancels an offered file)
- `pong`: `{ "type": "pong", "ts": 1700000000000 }`
- `action_ack`: `{ "type": "action_ack", "action": "open_url" | "clipboard_paste" | "clipboard_image" | "display_sleep" | "display_wake", "message": "..." }`
- `error`: `{ "type": "error", "code": "...", "message": "..." }`

## 4. Authenticated Bidirectional File Transfer (HTTP Streaming)

When `pair_ok` includes `file_token` (256-bit random per-session hex token, invalidated immediately on disconnect/revoke/takeover), the client can stream files of up to 2 GB directly over HTTP without blocking the WebSocket pointer channel. Every `/api/files*` request MUST carry `Authorization: Bearer <file_token>`:

- `POST /api/files/upload` — Streams a raw file body from client to host download directory (`X-Palm-Filename` percent-encoded UTF-8 header, optional `X-Palm-Mime`). Server sanitizes filenames, prevents path traversal, resolves collisions (`name (1).ext`), writes via temp `.part` file, and atomically renames. Returns `{ "ok": true, "id": "...", "name": "...", "size": 12345 }`.
- `GET /api/files` — Lists active outgoing host offers (`offers[]`) and recent incoming records (`received[]`).
- `GET /api/files/{id}` — Streams an offered host file directly from disk (`Content-Type`, `Content-Length`, `Content-Disposition`, `X-Palm-Filename`). Only opaque IDs explicitly registered by the local host user (via mode-0600 Admin UDS or local CLI) are served.

## 5. Authenticated UDP Pointer Fast-Path (Optional, Zero-HoL)

When `pair_ok` includes `udp_port` and `udp_token` (64-bit random per-session hex token, invalidated immediately on disconnect/revoke/pause), the client may probe UDP reachability and route high-frequency pointer moves over UDP (automatically falling back to WebSocket TCP if UDP is blocked):

| Op | Direction | Size | Layout (Little-Endian) |
| --- | --- | --- | --- |
| `0x02` `UDP_PING` | Client → Server | 9 B | `[u8 0x02][u64 token]` |
| `0x82` `UDP_PONG` | Server → Client | 9 B | `[u8 0x82][u64 token]` |
| `0x03` `UDP_STOP` | Client → Server | 9 B | `[u8 0x03][u64 token]` |
| `0x01` `UDP_MOVE` | Client → Server | 21 B | `[u8 0x01][u64 token][u32 seq][i32 cum_x_q4][i32 cum_y_q4]` |

Because each `UDP_MOVE` carries monotonic `seq` and **cumulative** Q4 coordinates, dropped Wi-Fi packets never stall subsequent packets (no TCP Head-of-Line blocking) and 100% of displacement is recovered on the very next packet 8ms later.

## 6. Discovery & QR Deep Link

- **mDNS service**: `_palm._tcp.local.`
  - TXT records: `id=<server_id>`, `name=<server_name>`, `os=<macos|windows|linux>`, `proto=2`, `ver=2.0.0`
- **App QR URI**: `palm://pair?h=<ip>&p=<port>&t=<one_time_token>&id=<server_id>&n=<url_encoded_name>`
- **Web PWA v2 QR URL**: `http://<ip>:<port>/#t=<one_time_token>` (token stays in the URL fragment, is never sent over HTTP, and is stripped immediately on load via `history.replaceState`)
