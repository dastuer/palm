// Palm Protocol v2 wire codec & shared domain types.
// Matches `spec/protocol-v2.md` and `crates/palm-protocol/src/lib.rs`.

export const PROTOCOL_VERSION = 2 as const;
export const APP_VERSION = "2.2.3" as const;
export const Q4_SCALE = 16;

export const FRAME = {
  MOVE: 0x01,
  SCROLL: 0x02,
  BUTTON: 0x03,
  PINCH: 0x04,
  GESTURE: 0x05,
} as const;

export const ScrollPhase = {
  MayBegin: 0,
  Began: 1,
  Changed: 2,
  Ended: 3,
  MomentumBegin: 4,
  MomentumChanged: 5,
  MomentumEnd: 6,
  Cancelled: 7,
} as const;
export type ScrollPhaseValue = (typeof ScrollPhase)[keyof typeof ScrollPhase];

export const BTN = {
  LEFT: 0,
  RIGHT: 1,
  MIDDLE: 2,
} as const;
export type MouseBtn = (typeof BTN)[keyof typeof BTN];

export const BTN_ACTION = {
  UP: 0,
  DOWN: 1,
  CLICK: 2,
} as const;
export type ButtonActionValue = (typeof BTN_ACTION)[keyof typeof BTN_ACTION];

export const GESTURE_DIR = {
  UP: 0,
  DOWN: 1,
  LEFT: 2,
  RIGHT: 3,
} as const;
export type GestureDirValue = (typeof GESTURE_DIR)[keyof typeof GESTURE_DIR];

// ---- Binary little-endian Q4 encoders ----

function clampI16(v: number): number {
  const r = Math.round(v);
  return Math.max(-32768, Math.min(32767, r));
}

export function toQ4(px: number): number {
  return clampI16(px * Q4_SCALE);
}

function putI16LE(out: Uint8Array, off: number, val: number): void {
  const x = clampI16(val);
  out[off] = x & 0xff;
  out[off + 1] = (x >> 8) & 0xff;
}

/** 0x01 POINTER_MOVE (5 bytes): [0x01][dx_q4: i16 LE][dy_q4: i16 LE] */
export function moveFrame(dxQ4: number, dyQ4: number): Uint8Array {
  const b = new Uint8Array(5);
  b[0] = FRAME.MOVE;
  putI16LE(b, 1, dxQ4);
  putI16LE(b, 3, dyQ4);
  return b;
}

/** 0x02 SCROLL (6 bytes): [0x02][phase: u8][dx_q4: i16 LE][dy_q4: i16 LE] */
export function scrollFrame(phase: ScrollPhaseValue, dxQ4: number, dyQ4: number): Uint8Array {
  const b = new Uint8Array(6);
  b[0] = FRAME.SCROLL;
  b[1] = phase & 0xff;
  putI16LE(b, 2, dxQ4);
  putI16LE(b, 4, dyQ4);
  return b;
}

/** 0x03 MOUSE_BUTTON (4 bytes): [0x03][btn: u8][action: u8][count: u8 (0..3)] */
export function buttonFrame(
  btn: MouseBtn,
  action: ButtonActionValue,
  count = 0,
): Uint8Array {
  const c = Math.max(0, Math.min(3, Math.round(count)));
  return new Uint8Array([FRAME.BUTTON, btn & 0xff, action & 0xff, c]);
}

/** 0x04 PINCH (4 bytes): [0x04][phase: u8][delta_permille: i16 LE] */
export function pinchFrame(phase: ScrollPhaseValue, deltaPermille: number): Uint8Array {
  const b = new Uint8Array(4);
  b[0] = FRAME.PINCH;
  b[1] = phase & 0xff;
  putI16LE(b, 2, deltaPermille);
  return b;
}

/** 0x05 GESTURE (3 bytes): [0x05][fingers: u8][dir: u8] */
export function gestureFrame(fingers: number, dir: GestureDirValue): Uint8Array {
  return new Uint8Array([FRAME.GESTURE, fingers & 0xff, dir & 0xff]);
}

// ---- Shared JSON / Domain Types ----

export interface HostPrefs {
  natural_scroll: boolean;
  g3_up: string;
  g3_down: string;
  g3_left: string;
  g3_right: string;
}

export const DEFAULT_HOST_PREFS: HostPrefs = {
  natural_scroll: true,
  g3_up: "mission_control",
  g3_down: "app_expose",
  g3_left: "app_prev",
  g3_right: "app_next",
};

export type MediaAction =
  | "play_pause"
  | "next"
  | "prev"
  | "vol_up"
  | "vol_down"
  | "mute"
  | "bright_up"
  | "bright_down"
  | "display_sleep"
  | "display_wake";

export interface MediaState {
  is_playing: boolean;
  volume?: number | null;
  muted: boolean;
  app_name?: string | null;
  title?: string | null;
  artist?: string | null;
}

export type ModKey = "cmd" | "alt" | "ctrl" | "shift";

export type ModKeyState = "off" | "sticky" | "locked";

export interface ModifierState {
  cmd: boolean;
  alt: boolean;
  ctrl: boolean;
  shift: boolean;
}

export interface ModifierBarState {
  cmd: ModKeyState;
  alt: ModKeyState;
  ctrl: ModKeyState;
  shift: ModKeyState;
}

export interface FileOffer {
  id: string;
  name: string;
  size: number;
  mime: string;
  created_at: number;
  status?: string;
}

export interface FileReceived {
  id: string;
  name: string;
  size: number;
  mime: string;
  created_at: number;
}

export interface PairedHost {
  serverId: string;
  name: string;
  address: string;
  os: string;
  cred: string;
  lastUsedMs: number;
}

export type ClientMessage =
  | {
      type: "hello";
      protocol: 2;
      device_id: string;
      device_name: string;
      platform: string;
      app_version: string;
    }
  | { type: "pair_cred"; cred: string }
  | { type: "pair_token"; token: string }
  | { type: "pair_request" }
  | { type: "pair_code"; code: string }
  | { type: "key"; key: string; down: boolean }
  | { type: "key_tap"; key: string }
  | { type: "key_combo"; keys: string[] }
  | ({ type: "modifiers" } & ModifierState)
  | { type: "text"; text: string }
  | { type: "backspace"; count: number }
  | { type: "media"; action: MediaAction }
  | { type: "clipboard_set"; text: string; paste?: boolean }
  | { type: "clipboard_set_image"; mime: string; data_b64: string; paste?: boolean }
  | { type: "clipboard_get" }
  | { type: "open_url"; url: string }
  | { type: "file_ack"; id: string; status: "downloaded" | "dismissed" }
  | {
      type: "update_prefs";
      natural_scroll?: boolean;
      g3_up?: string;
      g3_down?: string;
      g3_left?: string;
      g3_right?: string;
    }
  | { type: "ping"; ts: number; rtt_ms?: number };

export type ServerMessage =
  | {
      type: "welcome";
      protocol: number;
      server_id: string;
      server_name: string;
      os: string;
      version: string;
      trusted: boolean;
      paused: boolean;
      clipboard_enabled: boolean;
      prefs?: Partial<HostPrefs>;
    }
  | {
      type: "pair_pending";
      request_id: string;
      code: string;
      expires_in: number;
    }
  | {
      type: "pair_ok";
      cred: string;
      server_id: string;
      server_name: string;
      udp_port?: number | null;
      udp_token?: string | null;
      file_token?: string | null;
    }
  | {
      type: "pair_err";
      code: string;
      message: string;
      retry_after_secs?: number | null;
    }
  | { type: "clipboard_data"; text: string }
  | {
      type: "host_status";
      trusted: boolean;
      paused: boolean;
      server_name: string;
      clipboard_enabled: boolean;
      prefs?: Partial<HostPrefs>;
    }
  | ({ type: "media_status" } & MediaState)
  | {
      type: "file_offer";
      id: string;
      name: string;
      size: number;
      mime: string;
      created_at: number;
    }
  | { type: "file_removed"; id: string }
  | { type: "pong"; ts: number }
  | { type: "action_ack"; action: string; message: string }
  | { type: "error"; code: string; message: string };

// ---- URI / Filename / Formatting / Link Helpers ----

export interface ParsedPairTarget {
  host: string;
  port: number;
  address: string;
  token: string | null;
  serverId: string | null;
  serverName: string | null;
}

function parsePort(raw: string | null | undefined, fallback = 8787): number {
  if (!raw) return fallback;
  const n = Number(raw);
  if (Number.isInteger(n) && n >= 1 && n <= 65535) return n;
  return fallback;
}

function parseParamsString(raw: string): Record<string, string> {
  const out: Record<string, string> = {};
  const cleaned = raw.replace(/^[#?/]+/, "");
  if (!cleaned) return out;
  for (const seg of cleaned.split("&")) {
    const eq = seg.indexOf("=");
    if (eq <= 0) continue;
    try {
      const k = decodeURIComponent(seg.slice(0, eq).replace(/\+/g, " "));
      const v = decodeURIComponent(seg.slice(eq + 1).replace(/\+/g, " "));
      if (k) out[k] = v;
    } catch {
      const k = seg.slice(0, eq);
      const v = seg.slice(eq + 1);
      if (k) out[k] = v;
    }
  }
  return out;
}

function splitHostPort(hostPort: string, defaultPort = 8787): { host: string; port: number } | null {
  const trimmed = hostPort.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith("[")) {
    const end = trimmed.indexOf("]");
    if (end <= 1) return null;
    const host = trimmed.slice(0, end + 1);
    const rest = trimmed.slice(end + 1);
    const port = rest.startsWith(":") ? parsePort(rest.slice(1), defaultPort) : defaultPort;
    return { host, port };
  }
  const colonIdx = trimmed.lastIndexOf(":");
  if (colonIdx > 0 && trimmed.indexOf(":") === colonIdx) {
    const host = trimmed.slice(0, colonIdx).trim();
    if (!host) return null;
    const port = parsePort(trimmed.slice(colonIdx + 1).trim(), defaultPort);
    return { host, port };
  }
  return { host: trimmed, port: defaultPort };
}

/**
 * Parses:
 * - `palm://pair?h=<ip>&p=<port>&t=<token>&id=<id>&n=<name>`
 * - `http(s)://host[:port][/][?t=...][#t=...]` (also supports `#h=...&p=...&t=...&id=...&n=...` and `#/t=...`)
 * - bare `t=<token>` (optional `fallbackHostPort` such as `location.host`)
 * - `host:port` or `host` (default port 8787)
 */
export function parsePairUri(rawInput: string, fallbackHostPort?: string): ParsedPairTarget | null {
  const raw = rawInput.trim();
  if (!raw) return null;

  // 1) palm://pair?...
  if (/^palm:\/\//i.test(raw)) {
    const qIdx = raw.indexOf("?");
    const hIdx = raw.indexOf("#");
    const queryStr =
      qIdx >= 0 ? raw.slice(qIdx + 1, hIdx >= 0 && hIdx > qIdx ? hIdx : undefined) : "";
    const hashStr = hIdx >= 0 ? raw.slice(hIdx + 1) : "";
    const params = { ...parseParamsString(queryStr), ...parseParamsString(hashStr) };
    const host = params.h?.trim() ?? "";
    if (!host) return null;
    const port = parsePort(params.p, 8787);
    const token = params.t?.trim() || null;
    const serverId = params.id?.trim() || null;
    const serverName = params.n?.trim() || null;
    const address = `${host}:${port}`;
    return { host, port, address, token, serverId, serverName };
  }

  // 2) bare t=<token> (or #t=... / ?t=...)
  if (/^[#?/]*t=[^&\s]+/i.test(raw) && !/^https?:\/\//i.test(raw)) {
    const params = parseParamsString(raw);
    const token = params.t?.trim() || null;
    if (!token) return null;
    const paramHost = params.h?.trim();
    const fb = paramHost
      ? { host: paramHost, port: parsePort(params.p, 8787) }
      : fallbackHostPort
        ? splitHostPort(fallbackHostPort, 8787)
        : null;
    const host = fb?.host ?? "";
    const port = fb?.port ?? parsePort(params.p, 8787);
    return {
      host,
      port,
      address: host ? `${host}:${port}` : "",
      token,
      serverId: params.id?.trim() || null,
      serverName: params.n?.trim() || null,
    };
  }

  // 3) http(s)://host[:port][/][?query][#hash]
  if (/^https?:\/\//i.test(raw)) {
    try {
      const url = new URL(raw);
      const qParams = parseParamsString(url.search);
      const hParams = parseParamsString(url.hash);
      const params = { ...qParams, ...hParams };
      const host = params.h?.trim() || url.hostname;
      if (!host) return null;
      const defaultPort = url.port ? parsePort(url.port, 8787) : 8787;
      const port = params.p ? parsePort(params.p, defaultPort) : defaultPort;
      const token = params.t?.trim() || null;
      const serverId = params.id?.trim() || null;
      const serverName = params.n?.trim() || null;
      return { host, port, address: `${host}:${port}`, token, serverId, serverName };
    } catch {
      return null;
    }
  }

  // 4) host[:port][/...]
  const beforeSlash = raw.split(/[/?#]/, 1)[0] ?? "";
  const hp = splitHostPort(beforeSlash, 8787);
  if (!hp) return null;
  if (/\s/.test(hp.host)) return null;
  return {
    host: hp.host,
    port: hp.port,
    address: `${hp.host}:${hp.port}`,
    token: null,
    serverId: null,
    serverName: null,
  };
}

const RFC3986_UNRESERVED = new Uint8Array(128);
for (let c = 0x41; c <= 0x5a; c++) RFC3986_UNRESERVED[c] = 1; // A-Z
for (let c = 0x61; c <= 0x7a; c++) RFC3986_UNRESERVED[c] = 1; // a-z
for (let c = 0x30; c <= 0x39; c++) RFC3986_UNRESERVED[c] = 1; // 0-9
for (const ch of "-._~") RFC3986_UNRESERVED[ch.charCodeAt(0)] = 1;

const HEX = "0123456789ABCDEF";
const utf8Encoder = new TextEncoder();

/** RFC 3986 UTF-8 percent-encoding preserving `-._~A-Za-z0-9` (matches Rust `percent_encode_utf8`). */
export function encodeFilenameRfc3986(name: string): string {
  const bytes = utf8Encoder.encode(name);
  let out = "";
  for (let i = 0; i < bytes.length; i++) {
    const b = bytes[i];
    if (b < 128 && RFC3986_UNRESERVED[b] === 1) {
      out += String.fromCharCode(b);
    } else {
      out += "%" + HEX[b >> 4] + HEX[b & 0x0f];
    }
  }
  return out;
}

export function formatBytes(n: number): string {
  const bytes = Math.max(0, Number.isFinite(n) ? n : 0);
  const KB = 1024;
  const MB = KB * 1024;
  const GB = MB * 1024;
  if (bytes >= GB) return `${(bytes / GB).toFixed(2)} GB`;
  if (bytes >= MB) return `${(bytes / MB).toFixed(1)} MB`;
  if (bytes >= KB) return `${(bytes / KB).toFixed(1)} KB`;
  return `${Math.round(bytes)} B`;
}

export function formatSpeed(bytesPerSec: number): string {
  if (!Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return "";
  return `${formatBytes(bytesPerSec)}/s`;
}

export function formatCode6(code: string): string {
  const clean = code.replace(/\s+/g, "");
  if (clean.length === 6) {
    return `${clean.slice(0, 3)} ${clean.slice(3)}`;
  }
  return clean;
}

const URL_REGEX = /https?:\/\/[^\s<>"'{}|\\^`[\]\u2018-\u201F\u3000-\u303F\uFF00-\uFFEF]+/i;
const TRAILING_PUNCT = ".,;:!?)]}>";

/**
 * Extracts the first valid http/https URL from text (matches Android `ShareLinkExtractor`).
 */
export function extractFirstHttpUrl(raw: string | null | undefined): string | null {
  const text = (raw ?? "").trim();
  if (!text) return null;
  const match = URL_REGEX.exec(text);
  if (!match) return null;
  let candidate = match[0];
  while (candidate.length > 0 && TRAILING_PUNCT.includes(candidate[candidate.length - 1])) {
    if (candidate[candidate.length - 1] === ")") {
      let opens = 0;
      let closes = 0;
      for (let i = 0; i < candidate.length; i++) {
        if (candidate[i] === "(") opens++;
        else if (candidate[i] === ")") closes++;
      }
      if (opens >= closes) break;
    }
    candidate = candidate.slice(0, -1);
  }
  const lower = candidate.toLowerCase();
  let afterScheme = "";
  if (lower.startsWith("https://")) {
    afterScheme = candidate.slice(8);
  } else if (lower.startsWith("http://")) {
    afterScheme = candidate.slice(7);
  } else {
    return null;
  }
  const host = afterScheme.split(/[/?#]/, 1)[0] ?? "";
  return host.length > 0 && !host.startsWith("-") ? candidate : null;
}

/** Safe UUID/ID generator that works in non-secure HTTP LAN contexts. */
export function randomId(): string {
  try {
    if (typeof globalThis.crypto?.randomUUID === "function") {
      return globalThis.crypto.randomUUID();
    }
    if (typeof globalThis.crypto?.getRandomValues === "function") {
      const bytes = new Uint8Array(16);
      globalThis.crypto.getRandomValues(bytes);
      bytes[6] = (bytes[6] & 0x0f) | 0x40;
      bytes[8] = (bytes[8] & 0x3f) | 0x80;
      const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
      return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
    }
  } catch {
    // Fallback below
  }
  return `palm-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`;
}
