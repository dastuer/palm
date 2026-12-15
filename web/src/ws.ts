// Palm Protocol v2 WebSocket client.
// Matches `spec/protocol-v2.md` and Android `PalmConnection.kt` (no UDP/mDNS in browsers).

import {
  APP_VERSION,
  DEFAULT_HOST_PREFS,
  PROTOCOL_VERSION,
} from "./proto";
import type {
  ClientMessage,
  FileOffer,
  HostPrefs,
  MediaAction,
  MediaState,
  ModKey,
  ModKeyState,
  ModifierBarState,
  PairedHost,
  ParsedPairTarget,
  ServerMessage,
} from "./proto";
import {
  findPairedHost,
  getDeviceId,
  getDeviceName,
  removePairedHost,
  upsertPairedHost,
} from "./settings";

export type ConnPhase =
  | { kind: "idle" }
  | { kind: "connecting"; label: string }
  | {
      kind: "pending_approval";
      hostName: string;
      requestId: string;
      code: string;
      expiresAt: number;
    }
  | { kind: "connected"; serverId: string; hostName: string; rttMs: number }
  | { kind: "busy"; message: string }
  | { kind: "offline"; reason: string };

export interface ConnSnapshot {
  phase: ConnPhase;
  targetAddress: string | null;
  targetServerId: string | null;
  fileToken: string | null;
  hostOs: string;
  hostName: string;
  hostTrusted: boolean;
  hostPaused: boolean;
  clipboardEnabled: boolean;
  hostPrefs: HostPrefs;
  modifiers: ModifierBarState;
  media: MediaState;
  appSwitcherActive: boolean;
}

export interface PalmConnEvents {
  onStateChange?: (snap: ConnSnapshot) => void;
  onToast?: (msg: string) => void;
  onActionAck?: (msg: string, action: string) => void;
  onClipboardData?: (text: string) => void;
  onFileOffer?: (offer: FileOffer) => void;
  onFileRemoved?: (id: string) => void;
  onHostsChanged?: (hosts: PairedHost[]) => void;
}

export interface HostPrefsPatch {
  natural_scroll?: boolean;
  g3_up?: string;
  g3_down?: string;
  g3_left?: string;
  g3_right?: string;
}

const DOUBLE_TAP_LOCK_MS = 340;
const FIRST_PING_DELAY_MS = 1200;
const PING_INTERVAL_MS = 4000;

function emptyModifiers(): ModifierBarState {
  return { cmd: "off", alt: "off", ctrl: "off", shift: "off" };
}

function emptyMedia(): MediaState {
  return { is_playing: false, volume: null, muted: false, app_name: null, title: null, artist: null };
}

function defaultHostAddress(): string {
  if (typeof globalThis.location !== "undefined" && globalThis.location.host) {
    return globalThis.location.host;
  }
  return "127.0.0.1:8787";
}

function wsScheme(): "wss:" | "ws:" {
  if (typeof globalThis.location !== "undefined" && globalThis.location.protocol === "https:") {
    return "wss:";
  }
  return "ws:";
}

function isDocumentHidden(): boolean {
  return typeof globalThis.document !== "undefined" && globalThis.document.hidden === true;
}

export class PalmConn {
  private readonly events: PalmConnEvents;
  private readonly deviceId: string;
  private readonly deviceName: string;

  private ws: WebSocket | null = null;
  private gen = 0;
  private retry = 0;
  private reconnectTimer: number | null = null;
  private pingTimer: number | null = null;
  private lastPingSentMs = 0;

  private userDisconnected = false;
  private currentAddress: string | null = null;
  private currentLabel = "";
  private currentCred: string | null = null;
  private pendingToken: string | null = null;
  private currentServerId: string | null = null;
  private currentHostName = "Mac";

  // App switcher internal state
  private switcherMod: "cmd" | "alt" = "cmd";
  private gestureSwitcherActive = false;

  // Modifier double-tap tracking
  private readonly lastModTapMs: Record<ModKey, number> = {
    cmd: 0,
    alt: 0,
    ctrl: 0,
    shift: 0,
  };

  private snap: ConnSnapshot = {
    phase: { kind: "idle" },
    targetAddress: null,
    targetServerId: null,
    fileToken: null,
    hostOs: "macos",
    hostName: "Mac",
    hostTrusted: true,
    hostPaused: false,
    clipboardEnabled: true,
    hostPrefs: { ...DEFAULT_HOST_PREFS },
    modifiers: emptyModifiers(),
    media: emptyMedia(),
    appSwitcherActive: false,
  };

  constructor(events: PalmConnEvents = {}) {
    this.events = events;
    this.deviceId = getDeviceId();
    this.deviceName = getDeviceName();
  }

  get state(): ConnSnapshot {
    return this.snap;
  }

  get isConnected(): boolean {
    return this.snap.phase.kind === "connected";
  }

  // ---- Connection Lifecycle ----

  connectToPaired(host: PairedHost): void {
    this.closeSocketOnly();
    this.userDisconnected = false;
    this.currentAddress = host.address;
    this.currentLabel = host.name;
    this.currentCred = host.cred;
    this.pendingToken = null;
    this.currentServerId = host.serverId || null;
    this.currentHostName = host.name;
    this.retry = 0;
    this.openSocket();
  }

  connectTarget(target: ParsedPairTarget): void {
    const addr = target.address || defaultHostAddress();
    const saved = findPairedHost(target.serverId, addr);
    if (!target.token && saved) {
      this.connectToPaired({
        ...saved,
        address: addr,
        name: target.serverName || saved.name,
      });
      return;
    }
    this.closeSocketOnly();
    this.userDisconnected = false;
    this.currentAddress = addr;
    this.currentLabel = target.serverName || addr;
    this.currentCred = target.token ? null : (saved?.cred ?? null);
    this.pendingToken = target.token;
    this.currentServerId = target.serverId || saved?.serverId || null;
    this.currentHostName = target.serverName || saved?.name || addr;
    this.retry = 0;
    this.openSocket();
  }

  connectCurrentHost(token?: string | null): void {
    const addr = defaultHostAddress();
    const saved = findPairedHost(null, addr);
    if (!token && saved) {
      this.connectToPaired({ ...saved, address: addr });
      return;
    }
    this.closeSocketOnly();
    this.userDisconnected = false;
    this.currentAddress = addr;
    this.currentLabel = saved?.name || addr;
    this.currentCred = token ? null : (saved?.cred ?? null);
    this.pendingToken = token ?? null;
    this.currentServerId = saved?.serverId ?? null;
    this.currentHostName = saved?.name || addr;
    this.retry = 0;
    this.openSocket();
  }

  disconnect(): void {
    this.userDisconnected = true;
    this.pendingToken = null;
    this.closeSocketOnly();
    this.gestureSwitcherActive = false;
    this.updateSnap({
      phase: { kind: "idle" },
      fileToken: null,
      modifiers: emptyModifiers(),
      media: emptyMedia(),
      appSwitcherActive: false,
    });
  }

  unpairCurrentHost(): void {
    const id = this.currentServerId || this.currentAddress;
    if (id) {
      const hosts = removePairedHost(id);
      this.events.onHostsChanged?.(hosts);
    }
    this.currentCred = null;
    this.disconnect();
  }

  onForeground(): void {
    if (this.userDisconnected || !this.currentCred || !this.currentAddress) return;
    if (this.snap.phase.kind === "offline" || this.snap.phase.kind === "idle") {
      this.retry = 0;
      this.openSocket();
    }
  }

  onBackground(): void {
    this.releaseTransient();
    this.clearReconnectTimer();
  }

  releaseTransient(): void {
    if (this.snap.appSwitcherActive || this.gestureSwitcherActive) {
      this.endAppSwitcher(true);
    }
    this.clearAllModifiers();
  }

  submitPairCode(code: string): void {
    const clean = code.replace(/\s+/g, "").trim();
    if (!clean) return;
    this.sendJson({ type: "pair_code", code: clean });
  }

  // ---- Input & Control Helpers ----

  sendBinary(frame: Uint8Array): void {
    const ws = this.ws;
    if (ws && ws.readyState === WebSocket.OPEN && this.snap.phase.kind === "connected") {
      ws.send(frame);
    }
  }

  sendJson(msg: ClientMessage): void {
    const ws = this.ws;
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify(msg));
    }
  }

  sendKey(key: string, down: boolean): void {
    if (!this.isConnected) return;
    this.sendJson({ type: "key", key, down });
  }

  sendKeyTap(key: string): void {
    if (!this.isConnected) return;
    const active = this.activeModifierNames();
    if (active.length > 0) {
      this.sendJson({ type: "key_combo", keys: [...active, key] });
      this.clearStickyModifiers();
    } else {
      this.sendJson({ type: "key_tap", key });
    }
  }

  sendKeyCombo(keys: string[]): void {
    if (!this.isConnected || keys.length === 0) return;
    this.sendJson({ type: "key_combo", keys });
    this.clearStickyModifiers();
  }

  sendText(text: string): void {
    if (!this.isConnected || !text) return;
    this.sendJson({ type: "text", text });
  }

  sendBackspace(count = 1): void {
    if (!this.isConnected) return;
    const clamped = Math.max(1, Math.min(100, Math.round(count)));
    this.sendJson({ type: "backspace", count: clamped });
  }

  sendMedia(action: MediaAction): void {
    if (!this.isConnected) return;
    this.sendJson({ type: "media", action });
  }

  sendClipboardSet(text: string, paste = false): void {
    if (!this.isConnected) return;
    if (!text) {
      this.events.onToast?.("剪贴板内容为空");
      return;
    }
    this.sendJson({ type: "clipboard_set", text, paste });
    if (!paste) {
      this.events.onToast?.("已发送到电脑剪贴板");
    }
  }

  sendClipboardSetImage(mime: string, dataB64: string, paste = false): void {
    if (!this.isConnected || !dataB64) return;
    this.sendJson({ type: "clipboard_set_image", mime, data_b64: dataB64, paste });
  }

  sendClipboardGet(): void {
    if (!this.isConnected) return;
    this.sendJson({ type: "clipboard_get" });
  }

  sendOpenUrl(url: string): void {
    if (!this.isConnected) return;
    const trimmed = url.trim();
    if (!trimmed) return;
    this.sendJson({ type: "open_url", url: trimmed });
  }

  sendFileAck(id: string, status: "downloaded" | "dismissed"): void {
    if (!this.isConnected || !id) return;
    this.sendJson({ type: "file_ack", id, status });
  }

  sendUpdatePrefs(patch: HostPrefsPatch): void {
    if (!this.isConnected) return;
    const msg: ClientMessage = { type: "update_prefs", ...patch };
    this.sendJson(msg);
  }

  // ---- 3-State Modifiers (off / sticky / locked) ----

  tapModifier(key: ModKey, forceLock = false): void {
    const cur = this.snap.modifiers[key];
    const now = Date.now();
    let nextVal: ModKeyState;

    if (cur === "locked") {
      nextVal = "off";
      this.lastModTapMs[key] = 0;
    } else if (forceLock || (cur === "sticky" && now - this.lastModTapMs[key] <= DOUBLE_TAP_LOCK_MS)) {
      nextVal = "locked";
      this.lastModTapMs[key] = 0;
    } else if (cur === "off") {
      nextVal = "sticky";
      this.lastModTapMs[key] = now;
    } else {
      nextVal = "off";
      this.lastModTapMs[key] = 0;
    }

    const next: ModifierBarState = { ...this.snap.modifiers, [key]: nextVal };
    this.applyModifiers(next);
  }

  clearStickyModifiers(): void {
    const cur = this.snap.modifiers;
    const next: ModifierBarState = {
      cmd: cur.cmd === "locked" ? "locked" : "off",
      alt: cur.alt === "locked" ? "locked" : "off",
      ctrl: cur.ctrl === "locked" ? "locked" : "off",
      shift: cur.shift === "locked" ? "locked" : "off",
    };
    if (
      next.cmd !== cur.cmd ||
      next.alt !== cur.alt ||
      next.ctrl !== cur.ctrl ||
      next.shift !== cur.shift
    ) {
      this.applyModifiers(next);
    }
  }

  clearAllModifiers(): void {
    const cur = this.snap.modifiers;
    if (cur.cmd === "off" && cur.alt === "off" && cur.ctrl === "off" && cur.shift === "off") {
      return;
    }
    this.applyModifiers(emptyModifiers());
  }

  private activeModifierNames(): ModKey[] {
    const m = this.snap.modifiers;
    const out: ModKey[] = [];
    if (m.cmd !== "off") out.push("cmd");
    if (m.alt !== "off") out.push("alt");
    if (m.ctrl !== "off") out.push("ctrl");
    if (m.shift !== "off") out.push("shift");
    return out;
  }

  private applyModifiers(next: ModifierBarState): void {
    const prev = this.snap.modifiers;
    const maskChanged =
      (prev.cmd !== "off") !== (next.cmd !== "off") ||
      (prev.alt !== "off") !== (next.alt !== "off") ||
      (prev.ctrl !== "off") !== (next.ctrl !== "off") ||
      (prev.shift !== "off") !== (next.shift !== "off");

    this.updateSnap({ modifiers: next });
    if (maskChanged && this.isConnected) {
      this.sendJson({
        type: "modifiers",
        cmd: next.cmd !== "off",
        alt: next.alt !== "off",
        ctrl: next.ctrl !== "off",
        shift: next.shift !== "off",
      });
    }
  }

  // ---- Interactive App Switcher (Cmd+Tab on macOS, Alt+Tab on Windows/Linux) ----

  startAppSwitcher(forward = true, persistent = true): void {
    if (!this.isConnected || this.snap.hostPaused) return;
    if (this.snap.appSwitcherActive || this.gestureSwitcherActive) {
      if (persistent && !this.snap.appSwitcherActive) {
        this.updateSnap({ appSwitcherActive: true });
      }
      this.sendTabStep(forward);
      return;
    }
    this.clearAllModifiers();
    this.switcherMod = this.snap.hostOs.toLowerCase() === "macos" ? "cmd" : "alt";
    if (persistent) {
      this.updateSnap({ appSwitcherActive: true });
    } else {
      this.gestureSwitcherActive = true;
    }
    this.sendJson({ type: "key", key: this.switcherMod, down: true });
    this.sendTabStep(forward);
  }

  stepAppSwitcher(forward: boolean): void {
    if (!this.snap.appSwitcherActive && !this.gestureSwitcherActive) return;
    this.sendTabStep(forward);
  }

  endAppSwitcher(cancel: boolean): void {
    if (!this.snap.appSwitcherActive && !this.gestureSwitcherActive) return;
    this.gestureSwitcherActive = false;
    if (cancel) {
      this.sendJson({ type: "key_tap", key: "esc" });
    }
    this.sendJson({ type: "key", key: this.switcherMod, down: false });
    if (this.snap.appSwitcherActive) {
      this.updateSnap({ appSwitcherActive: false });
    }
  }

  private sendTabStep(forward: boolean): void {
    if (forward) {
      this.sendJson({ type: "key_tap", key: "tab" });
    } else {
      this.sendJson({ type: "key_combo", keys: ["shift", "tab"] });
    }
  }

  // ---- Internal WebSocket State Machine ----

  private clearReconnectTimer(): void {
    if (this.reconnectTimer !== null) {
      globalThis.clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
  }

  private clearPingTimer(): void {
    if (this.pingTimer !== null) {
      globalThis.clearTimeout(this.pingTimer);
      this.pingTimer = null;
    }
  }

  private closeSocketOnly(): void {
    this.gen++;
    this.clearReconnectTimer();
    this.clearPingTimer();
    const prev = this.ws;
    this.ws = null;
    if (prev) {
      prev.onopen = null;
      prev.onmessage = null;
      prev.onerror = null;
      prev.onclose = null;
      try {
        prev.close(1000, "client disconnect");
      } catch {
        // ignore
      }
    }
  }

  private openSocket(): void {
    const addr = this.currentAddress;
    if (!addr) return;
    this.closeSocketOnly();
    const myGen = this.gen;

    this.updateSnap({
      phase: { kind: "connecting", label: this.currentLabel || addr },
      targetAddress: addr,
      targetServerId: this.currentServerId,
      fileToken: null,
      appSwitcherActive: false,
    });

    const url = `${wsScheme()}//${addr}/ws`;
    let ws: WebSocket;
    try {
      ws = new WebSocket(url);
    } catch {
      this.updateSnap({ phase: { kind: "offline", reason: "地址格式无效" } });
      return;
    }
    ws.binaryType = "arraybuffer";
    this.ws = ws;

    ws.onopen = () => {
      if (myGen !== this.gen) {
        try {
          ws.close();
        } catch {
          // ignore
        }
        return;
      }
      this.retry = 0;
      this.sendJson({
        type: "hello",
        protocol: PROTOCOL_VERSION,
        device_id: this.deviceId,
        device_name: this.deviceName,
        platform: "web",
        app_version: APP_VERSION,
      });
    };

    ws.onmessage = (ev) => {
      if (myGen !== this.gen) return;
      if (typeof ev.data !== "string") return;
      let msg: ServerMessage;
      try {
        msg = JSON.parse(ev.data) as ServerMessage;
      } catch {
        return;
      }
      this.handleMessage(msg, myGen);
    };

    ws.onerror = () => {
      // onclose always follows onerror; let onclose handle state transition & reconnect.
    };

    ws.onclose = () => {
      if (myGen !== this.gen) return;
      this.clearPingTimer();
      this.ws = null;
      this.gestureSwitcherActive = false;

      if (this.userDisconnected) return;
      const k = this.snap.phase.kind;
      if (k !== "idle" && k !== "busy" && k !== "offline") {
        this.updateSnap({
          phase: { kind: "offline", reason: "连接已断开，请确认电脑端 Palm 正在运行" },
          fileToken: null,
          appSwitcherActive: false,
        });
      } else {
        this.updateSnap({ fileToken: null, appSwitcherActive: false });
      }
      this.scheduleReconnect(myGen);
    };
  }

  private scheduleReconnect(myGen: number): void {
    if (this.userDisconnected || isDocumentHidden() || !this.currentCred || !this.currentAddress) {
      return;
    }
    this.clearReconnectTimer();
    const delayMs = Math.min(2000, 250 * Math.pow(2, Math.min(this.retry, 3)));
    this.retry++;
    this.reconnectTimer = globalThis.setTimeout(() => {
      this.reconnectTimer = null;
      if (myGen !== this.gen || this.userDisconnected || isDocumentHidden()) return;
      this.openSocket();
    }, delayMs) as unknown as number;
  }

  private startPingLoop(myGen: number): void {
    this.clearPingTimer();
    const schedule = (delayMs: number) => {
      this.pingTimer = globalThis.setTimeout(() => {
        this.pingTimer = null;
        if (myGen !== this.gen || !this.isConnected) return;
        this.lastPingSentMs = Math.floor(Date.now());
        const rtt =
          this.snap.phase.kind === "connected" && this.snap.phase.rttMs > 0
            ? this.snap.phase.rttMs
            : undefined;
        this.sendJson(
          rtt !== undefined
            ? { type: "ping", ts: this.lastPingSentMs, rtt_ms: rtt }
            : { type: "ping", ts: this.lastPingSentMs },
        );
        schedule(PING_INTERVAL_MS);
      }, delayMs) as unknown as number;
    };
    schedule(FIRST_PING_DELAY_MS);
  }

  private mergePrefs(raw?: Partial<HostPrefs>): HostPrefs {
    if (!raw) return this.snap.hostPrefs;
    return {
      natural_scroll:
        typeof raw.natural_scroll === "boolean"
          ? raw.natural_scroll
          : this.snap.hostPrefs.natural_scroll,
      g3_up: typeof raw.g3_up === "string" ? raw.g3_up : this.snap.hostPrefs.g3_up,
      g3_down: typeof raw.g3_down === "string" ? raw.g3_down : this.snap.hostPrefs.g3_down,
      g3_left: typeof raw.g3_left === "string" ? raw.g3_left : this.snap.hostPrefs.g3_left,
      g3_right: typeof raw.g3_right === "string" ? raw.g3_right : this.snap.hostPrefs.g3_right,
    };
  }

  private handleMessage(msg: ServerMessage, myGen: number): void {
    switch (msg.type) {
      case "welcome": {
        this.currentServerId = msg.server_id || this.currentServerId;
        this.currentHostName = msg.server_name || this.currentHostName;
        this.updateSnap({
          targetServerId: this.currentServerId,
          hostOs: msg.os || "macos",
          hostName: this.currentHostName,
          hostTrusted: msg.trusted,
          hostPaused: msg.paused,
          clipboardEnabled: msg.clipboard_enabled,
          hostPrefs: this.mergePrefs(msg.prefs),
        });

        // Auth precedence: saved pair_cred -> in-memory pair_token -> pair_request
        const saved = findPairedHost(this.currentServerId, this.currentAddress);
        const cred = this.currentCred || saved?.cred || null;
        if (cred) {
          this.currentCred = cred;
          this.sendJson({ type: "pair_cred", cred });
        } else if (this.pendingToken) {
          this.sendJson({ type: "pair_token", token: this.pendingToken });
        } else {
          this.sendJson({ type: "pair_request" });
        }
        break;
      }

      case "pair_pending": {
        const expiresIn = typeof msg.expires_in === "number" && msg.expires_in > 0 ? msg.expires_in : 60;
        this.updateSnap({
          phase: {
            kind: "pending_approval",
            hostName: this.currentHostName,
            requestId: msg.request_id,
            code: msg.code,
            expiresAt: Date.now() + expiresIn * 1000,
          },
        });
        break;
      }

      case "pair_ok": {
        const serverId = msg.server_id || this.currentServerId || "";
        const serverName = msg.server_name || this.currentHostName;
        this.currentCred = msg.cred;
        this.pendingToken = null;
        this.currentServerId = serverId || null;
        this.currentHostName = serverName;
        const addr = this.currentAddress || defaultHostAddress();
        if (msg.cred && (serverId || addr)) {
          const hosts = upsertPairedHost({
            serverId: serverId || addr,
            name: serverName,
            address: addr,
            os: this.snap.hostOs,
            cred: msg.cred,
            lastUsedMs: Date.now(),
          });
          this.events.onHostsChanged?.(hosts);
        }
        const fileToken = msg.file_token?.trim() || null;
        this.updateSnap({
          phase: { kind: "connected", serverId, hostName: serverName, rttMs: 0 },
          targetServerId: serverId || null,
          hostName: serverName,
          fileToken,
          modifiers: emptyModifiers(),
        });
        this.startPingLoop(myGen);
        break;
      }

      case "pair_err": {
        if (msg.code === "unknown_device") {
          const staleKey = this.currentServerId || this.currentAddress;
          this.currentCred = null;
          if (staleKey) {
            const hosts = removePairedHost(staleKey);
            this.events.onHostsChanged?.(hosts);
          }
          if (this.pendingToken) {
            this.sendJson({ type: "pair_token", token: this.pendingToken });
          } else {
            this.sendJson({ type: "pair_request" });
          }
          return;
        }
        if (msg.code === "bad_code") {
          this.events.onToast?.(msg.message || "验证码不正确");
          return;
        }
        this.pendingToken = null;
        this.userDisconnected = true;
        const retryNote =
          typeof msg.retry_after_secs === "number" && msg.retry_after_secs > 0
            ? `（请 ${msg.retry_after_secs} 秒后重试）`
            : "";
        const fullMsg = `${msg.message || "配对失败"}${retryNote}`;
        this.events.onToast?.(fullMsg);
        this.updateSnap({ phase: { kind: "offline", reason: fullMsg }, fileToken: null });
        break;
      }

      case "host_status": {
        const name = msg.server_name || this.currentHostName;
        this.currentHostName = name;
        const nextPhase: ConnPhase =
          this.snap.phase.kind === "connected"
            ? { ...this.snap.phase, hostName: name }
            : this.snap.phase;
        this.updateSnap({
          phase: nextPhase,
          hostName: name,
          hostTrusted: msg.trusted,
          hostPaused: msg.paused,
          clipboardEnabled: msg.clipboard_enabled,
          hostPrefs: this.mergePrefs(msg.prefs),
        });
        break;
      }

      case "media_status": {
        this.updateSnap({
          media: {
            is_playing: Boolean(msg.is_playing),
            volume:
              typeof msg.volume === "number" && msg.volume >= 0 && msg.volume <= 100
                ? Math.round(msg.volume)
                : null,
            muted: Boolean(msg.muted),
            app_name: msg.app_name?.trim() || null,
            title: msg.title?.trim() || null,
            artist: msg.artist?.trim() || null,
          },
        });
        break;
      }

      case "clipboard_data": {
        this.events.onClipboardData?.(msg.text ?? "");
        break;
      }

      case "file_offer": {
        if (msg.id && msg.name) {
          this.events.onFileOffer?.({
            id: msg.id,
            name: msg.name,
            size: Math.max(0, msg.size ?? 0),
            mime: msg.mime || "application/octet-stream",
            created_at: msg.created_at ?? 0,
            status: "pending",
          });
        }
        break;
      }

      case "file_removed": {
        if (msg.id) {
          this.events.onFileRemoved?.(msg.id);
        }
        break;
      }

      case "action_ack": {
        if (msg.message) {
          this.events.onActionAck?.(msg.message, msg.action);
        }
        break;
      }

      case "pong": {
        const sent = typeof msg.ts === "number" ? msg.ts : this.lastPingSentMs;
        const rtt = Math.max(1, Math.min(9999, Math.round(Date.now() - sent)));
        if (this.snap.phase.kind === "connected") {
          this.updateSnap({ phase: { ...this.snap.phase, rttMs: rtt } });
        }
        break;
      }

      case "error": {
        const text = msg.message || "连接异常";
        switch (msg.code) {
          case "revoked": {
            const key = this.currentServerId || this.currentAddress;
            if (key) {
              const hosts = removePairedHost(key);
              this.events.onHostsChanged?.(hosts);
            }
            this.currentCred = null;
            this.userDisconnected = true;
            this.gestureSwitcherActive = false;
            this.events.onToast?.(text);
            this.updateSnap({
              phase: { kind: "idle" },
              fileToken: null,
              appSwitcherActive: false,
            });
            break;
          }
          case "disconnected": {
            this.userDisconnected = true;
            this.gestureSwitcherActive = false;
            this.events.onToast?.(text);
            this.updateSnap({
              phase: { kind: "idle" },
              fileToken: null,
              appSwitcherActive: false,
            });
            break;
          }
          case "replaced": {
            this.userDisconnected = true;
            this.clearPingTimer();
            this.clearReconnectTimer();
            this.gestureSwitcherActive = false;
            this.events.onToast?.(text);
            this.updateSnap({
              phase: { kind: "offline", reason: text },
              fileToken: null,
              appSwitcherActive: false,
            });
            break;
          }
          case "busy": {
            this.userDisconnected = true;
            this.gestureSwitcherActive = false;
            this.events.onToast?.(text);
            this.updateSnap({
              phase: { kind: "busy", message: text },
              fileToken: null,
              appSwitcherActive: false,
            });
            break;
          }
          case "no_accessibility": {
            this.updateSnap({ hostTrusted: false });
            this.events.onToast?.(text);
            break;
          }
          default:
            this.events.onToast?.(text);
            break;
        }
        break;
      }
    }
  }

  private updateSnap(patch: Partial<ConnSnapshot>): void {
    this.snap = { ...this.snap, ...patch };
    this.events.onStateChange?.(this.snap);
  }
}
