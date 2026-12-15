// Palm Web PWA v2 main application entry point.
// Zero runtime dependencies; connects GestureEngine, PalmConn, FileTransferClient, and ImeController.

import { FileTransferClient } from "./files";
import type { FileTransferSnapshot } from "./files";
import { GestureEngine, attachTouchpad, classifyRailSwipe } from "./gesture";
import type { HapticCue, VisualPointer } from "./gesture";
import { ImeController } from "./keyboard";
import {
  BTN,
  BTN_ACTION,
  GESTURE_DIR,
  buttonFrame,
  extractFirstHttpUrl,
  formatBytes,
  formatCode6,
  formatSpeed,
  gestureFrame,
  parsePairUri,
} from "./proto";
import type {
  GestureDirValue,
  HostPrefs,
  ModKey,
  MouseBtn,
  PairedHost,
  ParsedPairTarget,
} from "./proto";
import {
  GESTURE_OPTION_GROUPS,
  THREE_FINGER_TAP_OPTIONS,
  cleanupLegacyV1Storage,
  findPairedHost,
  gestureLabel,
  getLastServerId,
  loadPairedHosts,
  loadSettings,
  removePairedHost,
  saveSettings,
} from "./settings";
import type { AppSettings, ThemeMode } from "./settings";
import { PalmConn } from "./ws";
import type { ConnSnapshot } from "./ws";

// ---- DOM Helpers ----

const $ = <T extends HTMLElement>(id: string): T => {
  const el = document.getElementById(id);
  if (!el) throw new Error(`Missing DOM element #${id}`);
  return el as T;
};

type SheetName = "connect" | "remote" | "files" | "settings" | null;
type G3Key = "g3_up" | "g3_down" | "g3_left" | "g3_right";

const G3_TITLES: Record<G3Key, string> = {
  g3_up: "三指上滑",
  g3_down: "三指下滑",
  g3_left: "三指左滑",
  g3_right: "三指右滑",
};

interface BarcodeDetectorLike {
  detect(source: HTMLVideoElement): Promise<Array<{ rawValue?: string }>>;
}

interface BarcodeDetectorCtor {
  new (options?: { formats?: string[] }): BarcodeDetectorLike;
}

// ---- Startup Token Extraction & Immediate URL Strip ----

function consumeStartupTarget(): ParsedPairTarget | null {
  const rawHash = location.hash || "";
  const rawSearch = location.search || "";
  let target: ParsedPairTarget | null = null;
  let shouldStrip = false;

  // Check ?uri=palm://... first
  if (rawSearch) {
    const sp = new URLSearchParams(rawSearch);
    const uriParam = sp.get("uri");
    if (uriParam) {
      target = parsePairUri(uriParam, location.host || undefined);
      shouldStrip = true;
    }
  }

  // Prefer hash (#t=... or #h=...&p=...&t=... or #/t=...) over query (?t=...)
  if (!target && rawHash && /(?:^|[#&?/])(t|h)=/i.test(rawHash)) {
    target = parsePairUri(`${location.origin}${location.pathname}${rawHash}`, location.host || undefined);
    shouldStrip = true;
  }

  if (!target && rawSearch && /(?:^|[?&])(t|h)=/i.test(rawSearch)) {
    target = parsePairUri(
      `${location.origin}${location.pathname}${rawSearch}`,
      location.host || undefined,
    );
    shouldStrip = true;
  }

  if (shouldStrip) {
    try {
      history.replaceState(null, "", location.pathname);
    } catch {
      // ignore restricted history environments
    }
  }

  return target;
}

// ---- Boot ----

cleanupLegacyV1Storage();
const startupTarget = consumeStartupTarget();

let settings: AppSettings = loadSettings();
let pairedHosts: PairedHost[] = loadPairedHosts();
let activeSheet: SheetName = null;
let dockCollapsed = false;
let modDrawerOpen = false;
let isDragging = false;
let fnDrawerOpen = false;
let wechatDismissed = false;
let lastConnectedServerId: string | null = null;
let lastPhaseKind: ConnSnapshot["phase"]["kind"] = "idle";
let hudTimer: number | null = null;
let toastTimer: number | null = null;
let pairCountdownTimer: number | null = null;
let clipboardModalMode: "send" | "receive" = "send";
let renderedShortcutsOs = "";

// Wake Lock
let wakeLock: WakeLockSentinel | null = null;

// QR Scanner
let qrStream: MediaStream | null = null;
let qrScanTimer: number | null = null;

// Active pointers for canvas fingertip aura
let visualPointers: ReadonlyArray<VisualPointer> = [];

const isWeChat = /MicroMessenger/i.test(navigator.userAgent);
const canFullscreen = typeof document.documentElement.requestFullscreen === "function";
const hasBarcodeDetector =
  typeof (window as unknown as { BarcodeDetector?: BarcodeDetectorCtor }).BarcodeDetector ===
    "function" &&
  typeof navigator.mediaDevices?.getUserMedia === "function";
const hasHttpHost =
  (location.protocol === "http:" || location.protocol === "https:") && Boolean(location.host);

const landscapeMq = window.matchMedia("(orientation: landscape) and (max-height: 600px)");
const lightMq = window.matchMedia("(prefers-color-scheme: light)");

// ---- Cached DOM Elements ----

const touchpadEl = $<HTMLElement>("touchpad");
const canvasEl = $<HTMLCanvasElement>("touchpad-canvas");
const connPill = $<HTMLButtonElement>("conn-pill");
const connDot = $<HTMLElement>("conn-dot");
const connLabel = $<HTMLElement>("conn-label");
const connRtt = $<HTMLElement>("conn-rtt");
const filesBadgeTop = $<HTMLElement>("files-badge-top");
const filesBadgeRail = $<HTMLElement>("files-badge-rail");
const btnFsTop = $<HTMLButtonElement>("btn-fs-top");
const railFsBtn = $<HTMLButtonElement>("rail-fs-btn");

const portraitBanners = $<HTMLElement>("portrait-banners");
const landBanners = $<HTMLElement>("land-banners");
const wechatBanner = $<HTMLElement>("wechat-banner");
const activeTransferBanner = $<HTMLElement>("active-transfer-banner");
const atbTitle = $<HTMLElement>("atb-title");
const atbMeta = $<HTMLElement>("atb-meta");
const atbFill = $<HTMLElement>("atb-fill");
const offerBanner = $<HTMLElement>("offer-banner");
const offerBannerText = $<HTMLElement>("offer-banner-text");
const hostWarnBanner = $<HTMLElement>("host-warn-banner");
const hostWarnText = $<HTMLElement>("host-warn-text");

const switcherPill = $<HTMLElement>("switcher-pill");
const switcherModEl = $<HTMLElement>("switcher-mod");
const hudPill = $<HTMLElement>("hud-pill");
const onboardingPill = $<HTMLButtonElement>("onboarding-pill");
const onboardingText = $<HTMLElement>("onboarding-text");
const portraitExpandBtn = $<HTMLButtonElement>("portrait-expand-btn");
const landExpandPill = $<HTMLButtonElement>("land-expand-pill");
const landExpandDot = $<HTMLElement>("land-expand-dot");
const landExpandRtt = $<HTMLElement>("land-expand-rtt");
const landModDrawer = $<HTMLElement>("land-mod-drawer");

const clickBarEl = $<HTMLElement>("click-bar");
const landBottomBarEl = $<HTMLElement>("land-bottom-bar");
const gestureRailEl = $<HTMLElement>("gesture-rail");
const gestureRailLabel = $<HTMLElement>("gesture-rail-label");
const portraitDockEl = $<HTMLElement>("portrait-dock");
const btnClipDock = $<HTMLButtonElement>("btn-clip-dock");
const btnClipLand = $<HTMLButtonElement>("btn-clip-land");

const landRailEl = $<HTMLElement>("land-rail");
const railStatusDot = $<HTMLElement>("rail-status-dot");
const railStatusText = $<HTMLElement>("rail-status-text");
const railModBtn = $<HTMLButtonElement>("rail-mod-btn");
const railModGlyph = $<HTMLElement>("rail-mod-glyph");
const railModBadge = $<HTMLElement>("rail-mod-badge");

const sheetBackdrop = $<HTMLElement>("sheet-backdrop");
const sheetConnect = $<HTMLElement>("sheet-connect");
const sheetRemote = $<HTMLElement>("sheet-remote");
const sheetFiles = $<HTMLElement>("sheet-files");
const sheetSettings = $<HTMLElement>("sheet-settings");
const dialogGesturePicker = $<HTMLElement>("dialog-gesture-picker");
const dialogClipboard = $<HTMLElement>("dialog-clipboard");
const toastEl = $<HTMLElement>("toast");

// ---- Theme & Meta Theme Color ----

function isResolvedLight(): boolean {
  if (settings.themeMode === "light") return true;
  if (settings.themeMode === "dark") return false;
  return lightMq.matches;
}

function applyTheme(): void {
  document.documentElement.dataset.theme = settings.themeMode;
  const light = isResolvedLight();
  const meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');
  if (meta) {
    meta.content = light ? "#EEF0F4" : "#0A0B0E";
  }
  renderTouchpadCanvas();
}

lightMq.addEventListener("change", () => {
  if (settings.themeMode === "system") applyTheme();
});

// ---- Haptics, HUD, Toast ----

function triggerHaptic(cue: HapticCue): void {
  if (!settings.hapticsEnabled) return;
  if (typeof navigator.vibrate !== "function") return;
  try {
    switch (cue) {
      case "tap":
        navigator.vibrate(8);
        break;
      case "right_click":
      case "middle_click":
        navigator.vibrate(14);
        break;
      case "drag_start":
        navigator.vibrate([12, 24, 10]);
        break;
      case "drag_end":
        navigator.vibrate(10);
        break;
      case "pinch":
      case "three_finger":
        navigator.vibrate(12);
        break;
    }
  } catch {
    // ignore unsupported vibrate errors
  }
}

function showHud(text: string): void {
  if (!text) return;
  hudPill.textContent = text;
  hudPill.hidden = false;
  if (hudTimer !== null) clearTimeout(hudTimer);
  hudTimer = window.setTimeout(() => {
    hudTimer = null;
    hudPill.hidden = true;
  }, 1200);
}

function showToast(text: string): void {
  if (!text) return;
  toastEl.textContent = text;
  toastEl.hidden = false;
  if (toastTimer !== null) clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    toastTimer = null;
    toastEl.hidden = true;
  }, 2400);
}

// ---- HiDPI Fingertip Aura Canvas ----

const canvasCtx = canvasEl.getContext("2d");

function resizeTouchpadCanvas(): void {
  const rect = touchpadEl.getBoundingClientRect();
  const dpr = Math.min(3, window.devicePixelRatio || 1);
  const w = Math.max(1, Math.round(rect.width));
  const h = Math.max(1, Math.round(rect.height));
  if (canvasEl.width !== Math.round(w * dpr) || canvasEl.height !== Math.round(h * dpr)) {
    canvasEl.width = Math.round(w * dpr);
    canvasEl.height = Math.round(h * dpr);
  }
  if (canvasCtx) {
    canvasCtx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }
  renderTouchpadCanvas();
}

function renderTouchpadCanvas(): void {
  if (!canvasCtx) return;
  const dpr = Math.min(3, window.devicePixelRatio || 1);
  const w = canvasEl.width / dpr;
  const h = canvasEl.height / dpr;
  canvasCtx.clearRect(0, 0, w, h);

  if (visualPointers.length === 0) return;
  const rgb = isResolvedLight() ? "37, 99, 235" : "59, 130, 246";
  const draggingBorder = isDragging || conn.state.appSwitcherActive;
  const radius = draggingBorder ? 52 : 38;
  const alpha = draggingBorder ? 0.28 : 0.16;

  for (let i = 0; i < visualPointers.length; i++) {
    const pt = visualPointers[i];
    const grad = canvasCtx.createRadialGradient(pt.x, pt.y, 0, pt.x, pt.y, radius);
    grad.addColorStop(0, `rgba(${rgb}, ${alpha})`);
    grad.addColorStop(1, `rgba(${rgb}, 0)`);
    canvasCtx.fillStyle = grad;
    canvasCtx.beginPath();
    canvasCtx.arc(pt.x, pt.y, radius, 0, Math.PI * 2);
    canvasCtx.fill();
  }
}

if (typeof ResizeObserver !== "undefined") {
  new ResizeObserver(() => resizeTouchpadCanvas()).observe(touchpadEl);
}
window.addEventListener("resize", resizeTouchpadCanvas);

// ---- Gesture Helper ----

function gestureActionFor(prefs: HostPrefs, dir: GestureDirValue): string {
  switch (dir) {
    case GESTURE_DIR.UP:
      return prefs.g3_up;
    case GESTURE_DIR.DOWN:
      return prefs.g3_down;
    case GESTURE_DIR.LEFT:
      return prefs.g3_left;
    case GESTURE_DIR.RIGHT:
      return prefs.g3_right;
  }
}

// ---- Core Services: PalmConn + FileTransferClient + GestureEngine + ImeController ----

const conn = new PalmConn({
  onStateChange: (snap) => handleConnStateChange(snap),
  onToast: (msg) => showToast(msg),
  onActionAck: (msg) => showHud(msg),
  onClipboardData: (text) => void handleClipboardReceived(text),
  onFileOffer: (offer) => {
    fileClient.onFileOffer(offer);
    showHud(`电脑发来：${offer.name}`);
  },
  onFileRemoved: (id) => fileClient.onFileRemoved(id),
  onHostsChanged: (hosts) => {
    pairedHosts = hosts;
    renderConnectSheet();
  },
});

const fileClient = new FileTransferClient({
  getBaseUrl: () => {
    const addr = conn.state.targetAddress;
    if (!addr) return null;
    const proto = location.protocol === "https:" ? "https:" : "http:";
    return `${proto}//${addr}`;
  },
  getToken: () => conn.state.fileToken,
  sendFileAck: (id, status) => conn.sendFileAck(id, status),
  onChange: (snap) => renderFileTransferUi(snap),
  onNotify: (msg) => showHud(msg),
});

const engine = new GestureEngine(
  {
    sendBinary: (frame) => conn.sendBinary(frame),
    onHaptic: (cue) => triggerHaptic(cue),
    onDragChanged: (dragging) => {
      isDragging = dragging;
      syncTouchpadBorder();
      renderTouchpadCanvas();
    },
    onGestureHud: (label) => showHud(label),
    onFirstTouch: () => {
      if (!settings.onboardingDismissed) {
        updateSettings({ onboardingDismissed: true });
      }
    },
    onSingleClickCompleted: () => conn.clearStickyModifiers(),
    onThreeFingerLookUp: () => {
      if (conn.state.hostOs.toLowerCase() === "macos") {
        conn.sendKeyCombo(["ctrl", "cmd", "d"]);
        showHud("查询与预览");
      } else {
        showHud("查询与预览仅支持 macOS");
      }
    },
    onThreeFingerOpenSwitcher: () => {
      conn.startAppSwitcher(true, true);
    },
    onThreeFingerSwipe: (dir) => {
      const action = gestureActionFor(conn.state.hostPrefs, dir);
      showHud(gestureLabel(action));
    },
    shouldThreeFingerOpenSwitcher: (dir) => {
      return gestureActionFor(conn.state.hostPrefs, dir) === "app_switcher";
    },
    shouldThreeFingerAppSwitch: (dir) => {
      const action = gestureActionFor(conn.state.hostPrefs, dir);
      if (action === "app_next") return true;
      if (action === "app_prev") return false;
      return null;
    },
    onThreeFingerAppSwitchStart: (forward) => {
      conn.startAppSwitcher(forward, false);
    },
    onThreeFingerAppSwitchStep: (forward) => {
      conn.stepAppSwitcher(forward);
    },
    onThreeFingerAppSwitchEnd: (cancel) => {
      conn.endAppSwitcher(cancel);
    },
    isAppSwitcherActive: () => conn.state.appSwitcherActive,
    onAppSwitcherStep: (forward) => conn.stepAppSwitcher(forward),
    onAppSwitcherEnd: (cancel) => conn.endAppSwitcher(cancel),
  },
  {
    sensitivity: settings.sensitivity,
    scrollSpeed: settings.scrollSpeed,
    accelerated: settings.accelerated,
    tapToClick: settings.tapToClick,
    tapAndDrag: settings.tapAndDrag,
    longPressDrag: settings.longPressDrag,
    longPressMs: settings.longPressMs,
    pinchToZoom: settings.pinchToZoom,
    threeFingerTap: settings.threeFingerTap,
  },
);

attachTouchpad(touchpadEl, engine, (pointers, dragging) => {
  visualPointers = pointers;
  isDragging = dragging;
  syncTouchpadBorder();
  renderTouchpadCanvas();
});

const ime = new ImeController({
  overlay: $<HTMLElement>("ime-overlay"),
  conn,
  liveMode: settings.imeLiveMode,
  onToggleLiveMode: (live) => updateSettings({ imeLiveMode: live }),
  onPasteClipboard: () => void pushClipboard(true),
  onHaptic: () => triggerHaptic("tap"),
  onVisibilityChange: () => renderChromeLayout(),
});

// ---- Settings Persistence ----

function updateSettings(patch: Partial<AppSettings>): void {
  settings = { ...settings, ...patch };
  saveSettings(settings);
  engine.setOptions({
    sensitivity: settings.sensitivity,
    scrollSpeed: settings.scrollSpeed,
    accelerated: settings.accelerated,
    tapToClick: settings.tapToClick,
    tapAndDrag: settings.tapAndDrag,
    longPressDrag: settings.longPressDrag,
    longPressMs: settings.longPressMs,
    pinchToZoom: settings.pinchToZoom,
    threeFingerTap: settings.threeFingerTap,
  });
  applyTheme();
  renderChromeLayout();
  renderSettingsSheet();
  ime.syncState(conn.state, settings.imeLiveMode);
  void syncWakeLock();
}

// ---- Wake Lock ----

async function syncWakeLock(): Promise<void> {
  const want = conn.isConnected && settings.keepScreenOn && !document.hidden;
  if (want) {
    if (wakeLock || !("wakeLock" in navigator)) return;
    try {
      const sentinel = await navigator.wakeLock.request("screen");
      wakeLock = sentinel;
      sentinel.addEventListener("release", () => {
        if (wakeLock === sentinel) wakeLock = null;
      });
    } catch {
      // Silently ignore on unsupported browsers or non-secure HTTP LAN contexts
    }
  } else if (wakeLock) {
    const prev = wakeLock;
    wakeLock = null;
    try {
      await prev.release();
    } catch {
      // ignore
    }
  }
}

// ---- Fullscreen ----

function syncFullscreenButtons(): void {
  btnFsTop.hidden = !canFullscreen;
  railFsBtn.hidden = !canFullscreen;
  const active = Boolean(document.fullscreenElement);
  btnFsTop.classList.toggle("is-active", active);
  railFsBtn.classList.toggle("is-active", active);
}

async function toggleFullscreen(): Promise<void> {
  if (!canFullscreen) return;
  try {
    if (document.fullscreenElement) {
      await document.exitFullscreen();
    } else {
      await document.documentElement.requestFullscreen();
    }
  } catch {
    showToast("当前浏览器不支持切换全屏");
  }
}

document.addEventListener("fullscreenchange", syncFullscreenButtons);

// ---- Sheet & Modal Navigation ----

function cancelAppSwitcherIfActive(): void {
  if (conn.state.appSwitcherActive) {
    conn.endAppSwitcher(true);
  }
}

function closeSubDialogs(): void {
  dialogGesturePicker.hidden = true;
  dialogClipboard.hidden = true;
}

function openSheet(name: SheetName): void {
  cancelAppSwitcherIfActive();
  closeSubDialogs();
  if (name !== null) {
    ime.close();
    modDrawerOpen = false;
  }
  if (activeSheet === "connect" && name !== "connect") {
    stopQrScanner();
  }
  activeSheet = name;

  sheetConnect.hidden = name !== "connect";
  sheetRemote.hidden = name !== "remote";
  sheetFiles.hidden = name !== "files";
  sheetSettings.hidden = name !== "settings";
  sheetBackdrop.hidden = name === null;

  if (name === "connect") renderConnectSheet();
  if (name === "remote") renderRemoteSheet();
  if (name === "files") {
    renderFileTransferUi(fileClient.snapshot);
    void fileClient.refresh();
  }
  if (name === "settings") renderSettingsSheet();
  renderChromeLayout();
}

function openClipboardDialog(mode: "send" | "receive", initialText = ""): void {
  cancelAppSwitcherIfActive();
  ime.close();
  clipboardModalMode = mode;
  const titleEl = $<HTMLElement>("clip-dialog-title");
  const hintEl = $<HTMLElement>("clip-dialog-hint");
  const textarea = $<HTMLTextAreaElement>("clip-dialog-text");
  const copyBtn = $<HTMLButtonElement>("clip-dlg-copy");
  const sendBtn = $<HTMLButtonElement>("clip-dlg-send");
  const pasteBtn = $<HTMLButtonElement>("clip-dlg-paste");

  if (mode === "receive") {
    titleEl.textContent = "已获取电脑剪贴板";
    hintEl.textContent = "点击下方「复制内容」或长按文本框全选复制：";
    copyBtn.hidden = false;
    sendBtn.hidden = true;
    pasteBtn.hidden = true;
  } else {
    titleEl.textContent = "剪贴板与打开链接";
    hintEl.textContent = "在此粘贴文本或网页链接，可发送到电脑剪贴板或直接在电脑浏览器打开：";
    copyBtn.hidden = true;
    sendBtn.hidden = false;
    pasteBtn.hidden = false;
  }

  textarea.value = initialText;
  updateClipboardDialogUrlBtn();
  dialogClipboard.hidden = false;
  sheetBackdrop.hidden = false;
  textarea.focus();
  if (mode === "receive") {
    textarea.select();
  }
}

function updateClipboardDialogUrlBtn(): void {
  const textarea = $<HTMLTextAreaElement>("clip-dialog-text");
  const openUrlBtn = $<HTMLButtonElement>("clip-dlg-open-url");
  const found = extractFirstHttpUrl(textarea.value);
  openUrlBtn.hidden = !found;
  openUrlBtn.dataset.url = found ?? "";
}

function openGesturePicker(key: G3Key): void {
  if (!conn.isConnected) {
    showToast("连接电脑后即可配置三指手势");
    return;
  }
  $<HTMLElement>("gesture-picker-title").textContent = G3_TITLES[key];
  const body = $<HTMLElement>("gesture-picker-body");
  body.innerHTML = "";

  const currentVal = conn.state.hostPrefs[key];

  const renderGroup = (title: string, items: ReadonlyArray<{ id: string; label: string }>) => {
    const wrap = document.createElement("div");
    const head = document.createElement("div");
    head.className = "picker-group-title";
    head.textContent = title;
    wrap.appendChild(head);

    const list = document.createElement("div");
    list.className = "picker-list";
    for (const item of items) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = `picker-option${item.id === currentVal ? " is-selected" : ""}`;
      const span = document.createElement("span");
      span.textContent = item.label;
      btn.appendChild(span);
      if (item.id === currentVal) {
        const check = document.createElement("span");
        check.innerHTML = `<svg class="icon icon-xs" viewBox="0 0 24 24"><path d="M20 6L9 17l-5-5"/></svg>`;
        btn.appendChild(check);
      }
      btn.addEventListener("click", () => {
        triggerHaptic("tap");
        conn.sendUpdatePrefs({ [key]: item.id });
        dialogGesturePicker.hidden = true;
        if (activeSheet === null) sheetBackdrop.hidden = true;
      });
      list.appendChild(btn);
    }
    wrap.appendChild(list);
    body.appendChild(wrap);
  };

  for (const g of GESTURE_OPTION_GROUPS) {
    renderGroup(g.title, g.items);
  }
  renderGroup("禁用", [{ id: "none", label: "无动作" }]);

  dialogGesturePicker.hidden = false;
  sheetBackdrop.hidden = false;
}

// ---- Clipboard Actions ----

async function pushClipboard(paste: boolean): Promise<void> {
  if (!conn.isConnected) {
    showToast("请先连接电脑");
    return;
  }
  if (!conn.state.clipboardEnabled) {
    showToast("电脑端已关闭剪贴板同步");
    return;
  }
  if (typeof navigator.clipboard?.readText === "function") {
    try {
      const text = await navigator.clipboard.readText();
      if (text) {
        conn.sendClipboardSet(text, paste);
        if (paste) showHud("已发送并粘贴");
        return;
      }
      openClipboardDialog("send", "");
      return;
    } catch {
      // Plain HTTP LAN or denied permission -> graceful inline modal fallback
    }
  }
  openClipboardDialog("send", "");
}

function pullClipboard(): void {
  if (!conn.isConnected) {
    showToast("请先连接电脑");
    return;
  }
  if (!conn.state.clipboardEnabled) {
    showToast("电脑端已关闭剪贴板同步");
    return;
  }
  conn.sendClipboardGet();
}

async function handleClipboardReceived(text: string): Promise<void> {
  if (!text) {
    showHud("电脑剪贴板为空");
    return;
  }
  if (typeof navigator.clipboard?.writeText === "function") {
    try {
      await navigator.clipboard.writeText(text);
      showHud("已获取电脑剪贴板");
      return;
    } catch {
      // Fall through to modal fallback
    }
  }
  openClipboardDialog("receive", text);
}

async function sendClipboardImageFile(file: File): Promise<void> {
  if (!conn.isConnected) {
    showToast("请先连接电脑");
    return;
  }
  const MAX_CLIP_IMG = 2 * 1024 * 1024;
  if (file.size > MAX_CLIP_IMG) {
    showToast("剪贴板图片不能超过 2 MB，请改用文件互传");
    return;
  }

  let mime = file.type;
  let blob: Blob = file;

  // Protocol v2 accepts image/png or image/jpeg; transcode webp/others via canvas if needed.
  if (mime !== "image/png" && mime !== "image/jpeg") {
    try {
      const bmp = await createImageBitmap(file);
      const c = document.createElement("canvas");
      c.width = bmp.width;
      c.height = bmp.height;
      const ctx = c.getContext("2d");
      if (ctx) {
        ctx.drawImage(bmp, 0, 0);
        const pngBlob = await new Promise<Blob | null>((res) => c.toBlob(res, "image/png"));
        if (pngBlob && pngBlob.size <= MAX_CLIP_IMG) {
          blob = pngBlob;
          mime = "image/png";
        }
      }
      bmp.close();
    } catch {
      showToast("暂不支持此图片格式，请选择 PNG 或 JPG");
      return;
    }
  }

  const dataUrl = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error("read failed"));
    reader.readAsDataURL(blob);
  }).catch(() => "");

  const comma = dataUrl.indexOf(",");
  if (comma < 0) {
    showToast("读取图片失败");
    return;
  }
  const b64 = dataUrl.slice(comma + 1);
  conn.sendClipboardSetImage(mime, b64, false);
}

// ---- Connection State Rendering ----

function handleConnStateChange(snap: ConnSnapshot): void {
  const prevKind = lastPhaseKind;
  lastPhaseKind = snap.phase.kind;

  // Auto-open connect sheet when awaiting host approval
  if (snap.phase.kind === "pending_approval" && prevKind !== "pending_approval") {
    openSheet("connect");
  }

  // Auto-close connect sheet ONLY when transitioning to connected (or switching host)
  const connectedId = snap.phase.kind === "connected" ? snap.phase.serverId || snap.targetAddress : null;
  if (connectedId !== null && connectedId !== lastConnectedServerId) {
    lastConnectedServerId = connectedId;
    if (activeSheet === "connect") openSheet(null);
    if (snap.fileToken) {
      void fileClient.refresh();
    }
  } else if (connectedId === null && lastConnectedServerId !== null) {
    lastConnectedServerId = null;
    fileClient.reset();
  }

  // Countdown timer for pending_approval
  if (snap.phase.kind === "pending_approval") {
    startPairCountdown();
  } else {
    stopPairCountdown();
  }

  renderStatusChrome(snap);
  renderModifiersUi(snap);
  renderChromeLayout();
  ime.syncState(snap, settings.imeLiveMode);

  if (activeSheet === "connect") renderConnectSheet();
  if (activeSheet === "remote") renderRemoteSheet();
  if (activeSheet === "files") renderFileTransferUi(fileClient.snapshot);
  if (activeSheet === "settings") renderSettingsSheet();

  void syncWakeLock();
}

function syncTouchpadBorder(): void {
  const active = isDragging || conn.state.appSwitcherActive;
  touchpadEl.classList.toggle("is-active-border", active);
}

function statusDotClass(snap: ConnSnapshot): { dot: string; label: string; rtt: string; short: string } {
  switch (snap.phase.kind) {
    case "connected": {
      if (!snap.hostTrusted || snap.hostPaused) {
        return {
          dot: "status-dot is-warn",
          label: snap.hostPaused ? `${snap.phase.hostName}（已暂停）` : `${snap.phase.hostName}（缺权限）`,
          rtt: snap.phase.rttMs > 0 ? `${snap.phase.rttMs}ms` : "",
          short: snap.hostPaused ? "暂停" : "权限",
        };
      }
      const rttStr = snap.phase.rttMs > 0 ? `${snap.phase.rttMs}ms` : "已连";
      return {
        dot: "status-dot is-ok",
        label: snap.phase.hostName,
        rtt: snap.phase.rttMs > 0 ? `${snap.phase.rttMs}ms` : "",
        short: rttStr,
      };
    }
    case "connecting":
      return {
        dot: "status-dot is-pulse",
        label: `连接 ${snap.phase.label}…`,
        rtt: "",
        short: "连接",
      };
    case "pending_approval":
      return {
        dot: "status-dot is-warn",
        label: "等待电脑端确认",
        rtt: "",
        short: "确认",
      };
    case "busy":
      return {
        dot: "status-dot is-danger",
        label: "电脑正被其他设备控制",
        rtt: "",
        short: "占用",
      };
    case "offline":
      return {
        dot: "status-dot is-danger",
        label: "已断开 · 点击重连",
        rtt: "",
        short: "断开",
      };
    case "idle":
      return {
        dot: "status-dot is-idle",
        label: "未连接电脑",
        rtt: "",
        short: "未连",
      };
  }
}

function renderStatusChrome(snap: ConnSnapshot): void {
  const info = statusDotClass(snap);
  connDot.className = info.dot;
  connLabel.textContent = info.label;
  connRtt.textContent = info.rtt;
  connRtt.hidden = !info.rtt;

  railStatusDot.className = info.dot;
  railStatusText.textContent = info.short;
  landExpandDot.className = info.dot;
  landExpandRtt.textContent = info.short;

  // App switcher status pill
  switcherPill.hidden = !snap.appSwitcherActive;
  switcherModEl.textContent = snap.hostOs.toLowerCase() === "macos" ? "⌘" : "Alt";
  if (snap.appSwitcherActive) {
    hudPill.hidden = true;
  }
  syncTouchpadBorder();

  // Host warning banner
  if (snap.phase.kind === "connected" && (!snap.hostTrusted || snap.hostPaused)) {
    hostWarnBanner.hidden = false;
    hostWarnText.textContent = !snap.hostTrusted
      ? "电脑端缺少辅助功能权限，请先在电脑系统设置中授权 Palm"
      : "电脑端已暂停接收控制，请在电脑菜单栏恢复";
  } else {
    hostWarnBanner.hidden = true;
  }
}

function renderModifiersUi(snap: ConnSnapshot): void {
  const isMac = snap.hostOs.toLowerCase() === "macos";
  const labels: Record<ModKey, string> = isMac
    ? { cmd: "⌘", alt: "⌥", ctrl: "⌃", shift: "⇧" }
    : { cmd: "Win", alt: "Alt", ctrl: "Ctrl", shift: "⇧" };

  document.querySelectorAll<HTMLButtonElement>(".mod-chip[data-mod]").forEach((btn) => {
    const k = btn.dataset.mod as ModKey | undefined;
    if (!k) return;
    const st = snap.modifiers[k];
    btn.textContent = labels[k];
    btn.classList.toggle("is-sticky", st === "sticky");
    btn.classList.toggle("is-locked", st === "locked");
    btn.setAttribute("aria-pressed", st !== "off" ? "true" : "false");
  });

  const anyActive =
    snap.modifiers.cmd !== "off" ||
    snap.modifiers.alt !== "off" ||
    snap.modifiers.ctrl !== "off" ||
    snap.modifiers.shift !== "off";
  railModGlyph.textContent = isMac ? "⌘" : "Ctrl";
  railModBadge.hidden = !anyActive;
  railModBtn.classList.toggle("is-active", modDrawerOpen || anyActive);

  btnClipDock.hidden = !snap.clipboardEnabled;
  btnClipLand.hidden = !snap.clipboardEnabled;
}

function syncBannerHost(): void {
  const target = landscapeMq.matches ? landBanners : portraitBanners;
  const banners = [wechatBanner, activeTransferBanner, offerBanner, hostWarnBanner];
  for (const el of banners) {
    if (el.parentElement !== target) {
      target.appendChild(el);
    }
  }
}

function renderChromeLayout(): void {
  syncBannerHost();
  const isLand = landscapeMq.matches;
  const imeOpen = ime.isOpen;

  wechatBanner.hidden = !isWeChat || wechatDismissed || imeOpen;

  if (isLand) {
    portraitDockEl.hidden = true;
    portraitExpandBtn.hidden = true;
    landRailEl.hidden = dockCollapsed || imeOpen;
    landExpandPill.hidden = !dockCollapsed || imeOpen;
    landModDrawer.hidden = !modDrawerOpen || dockCollapsed || imeOpen;

    if (!dockCollapsed && !imeOpen) {
      landBottomBarEl.hidden = !settings.showGestureBar;
      clickBarEl.hidden = settings.showGestureBar || !settings.showClickBar;
    } else {
      landBottomBarEl.hidden = true;
      clickBarEl.hidden = true;
    }
    onboardingText.textContent = "轻点左键 · 双指滚动 / 右键 · 底部宽大左右键与手势轨";
  } else {
    landRailEl.hidden = true;
    landExpandPill.hidden = true;
    landModDrawer.hidden = true;
    landBottomBarEl.hidden = true;

    clickBarEl.hidden = !settings.showClickBar || imeOpen;
    portraitDockEl.hidden = dockCollapsed || imeOpen;
    portraitExpandBtn.hidden = !dockCollapsed || imeOpen;
    onboardingText.textContent = "轻点左键 · 双指滚动 / 右键 · 三指手势";
  }

  onboardingPill.hidden = settings.onboardingDismissed || imeOpen || activeSheet !== null;
  renderFileBanners(fileClient.snapshot);
}

landscapeMq.addEventListener("change", () => {
  renderChromeLayout();
  resizeTouchpadCanvas();
});

// ---- Connect Sheet & QR Scanner ----

function startPairCountdown(): void {
  stopPairCountdown();
  const tick = () => {
    const p = conn.state.phase;
    if (p.kind !== "pending_approval") {
      stopPairCountdown();
      return;
    }
    const leftSec = Math.max(0, Math.ceil((p.expiresAt - Date.now()) / 1000));
    $<HTMLElement>("pair-countdown").textContent = `${leftSec}s`;
  };
  tick();
  pairCountdownTimer = window.setInterval(tick, 1000);
}

function stopPairCountdown(): void {
  if (pairCountdownTimer !== null) {
    clearInterval(pairCountdownTimer);
    pairCountdownTimer = null;
  }
}

function renderConnectSheet(): void {
  const snap = conn.state;

  // Pending approval card
  const pendingCard = $<HTMLElement>("pair-pending-card");
  if (snap.phase.kind === "pending_approval") {
    pendingCard.hidden = false;
    $<HTMLElement>("pair-pending-host").textContent = `等待「${snap.phase.hostName}」确认`;
    $<HTMLElement>("pair-code-display").textContent = formatCode6(snap.phase.code);
    const leftSec = Math.max(0, Math.ceil((snap.phase.expiresAt - Date.now()) / 1000));
    $<HTMLElement>("pair-countdown").textContent = `${leftSec}s`;
  } else {
    pendingCard.hidden = true;
  }

  // Busy / Offline notice
  const noticeEl = $<HTMLElement>("connect-notice");
  const noticeText = $<HTMLElement>("connect-notice-text");
  const retryBtn = $<HTMLButtonElement>("connect-retry-btn");
  if (snap.phase.kind === "busy") {
    noticeEl.hidden = false;
    noticeText.textContent = snap.phase.message;
    retryBtn.hidden = !snap.targetAddress;
  } else if (snap.phase.kind === "offline") {
    noticeEl.hidden = false;
    noticeText.textContent = snap.phase.reason;
    retryBtn.hidden = !snap.targetAddress;
  } else {
    noticeEl.hidden = true;
  }

  // Current page host button
  const curBtn = $<HTMLButtonElement>("btn-connect-current");
  curBtn.hidden = !hasHttpHost;
  if (hasHttpHost) {
    $<HTMLElement>("current-host-addr").textContent = location.host;
  }

  // Saved paired hosts list
  const savedSection = $<HTMLElement>("saved-hosts-section");
  const listEl = $<HTMLElement>("saved-hosts-list");
  listEl.innerHTML = "";
  savedSection.hidden = pairedHosts.length === 0;
  for (const host of pairedHosts) {
    const isCurrent =
      snap.phase.kind === "connected" &&
      (snap.phase.serverId === host.serverId || snap.targetAddress === host.address);
    const row = document.createElement("div");
    row.className = `host-row${isCurrent ? " is-current" : ""}`;

    const mainBtn = document.createElement("button");
    mainBtn.type = "button";
    mainBtn.className = "host-row-main";
    const nameRow = document.createElement("div");
    nameRow.className = "host-row-name";
    const nameSpan = document.createElement("span");
    nameSpan.textContent = host.name;
    nameRow.appendChild(nameSpan);

    const osTag = document.createElement("span");
    osTag.className = `tag-badge${isCurrent ? " is-ok" : ""}`;
    osTag.textContent = isCurrent
      ? "已连接"
      : host.os.toLowerCase() === "macos"
        ? "macOS"
        : host.os.toLowerCase() === "windows"
          ? "Windows"
          : "Linux";
    nameRow.appendChild(osTag);

    const sub = document.createElement("div");
    sub.className = "host-row-sub";
    sub.textContent = host.address;

    mainBtn.appendChild(nameRow);
    mainBtn.appendChild(sub);
    mainBtn.addEventListener("click", () => {
      triggerHaptic("tap");
      conn.connectToPaired(host);
    });

    const delBtn = document.createElement("button");
    delBtn.type = "button";
    delBtn.className = "banner-x";
    delBtn.setAttribute("aria-label", `移除 ${host.name}`);
    delBtn.innerHTML = `<svg class="icon icon-xs" viewBox="0 0 24 24"><path d="M18 6L6 18M6 6l12 12"/></svg>`;
    delBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      if (isCurrent) {
        conn.unpairCurrentHost();
      } else {
        pairedHosts = removePairedHost(host.serverId || host.address);
        renderConnectSheet();
      }
    });

    row.appendChild(mainBtn);
    row.appendChild(delBtn);
    listEl.appendChild(row);
  }

  // Camera QR scan button availability
  $<HTMLButtonElement>("btn-qr-scan").hidden = !hasBarcodeDetector;
}

async function startQrScanner(): Promise<void> {
  if (!hasBarcodeDetector) return;
  stopQrScanner();
  const box = $<HTMLElement>("qr-scanner-box");
  const video = $<HTMLVideoElement>("qr-video");
  try {
    const stream = await navigator.mediaDevices.getUserMedia({
      video: { facingMode: { ideal: "environment" } },
      audio: false,
    });
    qrStream = stream;
    video.srcObject = stream;
    await video.play();
    box.hidden = false;

    const DetectorCtor = (window as unknown as { BarcodeDetector: BarcodeDetectorCtor })
      .BarcodeDetector;
    const detector = new DetectorCtor({ formats: ["qr_code"] });

    const scan = async () => {
      if (!qrStream) return;
      try {
        const codes = await detector.detect(video);
        for (const c of codes) {
          const val = c.rawValue?.trim();
          if (!val) continue;
          const parsed = parsePairUri(val, location.host || undefined);
          if (parsed) {
            triggerHaptic("tap");
            stopQrScanner();
            conn.connectTarget(parsed);
            return;
          }
        }
      } catch {
        // ignore transient frame decode error
      }
      if (qrStream) {
        qrScanTimer = window.setTimeout(() => void scan(), 220);
      }
    };
    void scan();
  } catch {
    stopQrScanner();
    showToast("无法打开相机，请检查权限或粘贴配对链接");
  }
}

function stopQrScanner(): void {
  if (qrScanTimer !== null) {
    clearTimeout(qrScanTimer);
    qrScanTimer = null;
  }
  if (qrStream) {
    for (const track of qrStream.getTracks()) {
      track.stop();
    }
    qrStream = null;
  }
  const video = $<HTMLVideoElement>("qr-video");
  video.srcObject = null;
  $<HTMLElement>("qr-scanner-box").hidden = true;
}

// ---- Remote Sheet ----

interface ShortcutDef {
  title: string;
  badge: string;
  keys: string[];
  iconSvg: string;
  isAppSwitcher?: boolean;
}

function shortcutsForOs(os: string): ShortcutDef[] {
  const isMac = os.toLowerCase() === "macos";
  const primary = isMac ? "cmd" : "ctrl";
  const sym = isMac ? "⌘" : "Ctrl+";
  return [
    {
      title: "复制",
      badge: `${sym}C`,
      keys: [primary, "c"],
      iconSvg: `<rect x="9" y="9" width="11" height="11" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>`,
    },
    {
      title: "粘贴",
      badge: `${sym}V`,
      keys: [primary, "v"],
      iconSvg: `<path d="M9 5H7a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V7a2 2 0 0 0-2-2h-2"/><rect x="9" y="3" width="6" height="4" rx="1"/>`,
    },
    {
      title: "撤销",
      badge: `${sym}Z`,
      keys: [primary, "z"],
      iconSvg: `<path d="M9 14L4 9l5-5"/><path d="M20 20v-7a4 4 0 0 0-4-4H4"/>`,
    },
    {
      title: "全选",
      badge: `${sym}A`,
      keys: [primary, "a"],
      iconSvg: `<path d="M4 7V5a1 1 0 0 1 1-1h2M17 4h2a1 1 0 0 1 1 1v2M20 17v2a1 1 0 0 1-1 1h-2M7 20H5a1 1 0 0 1-1-1v-2M8 12h8M12 8v8"/>`,
    },
    {
      title: "聚焦搜索",
      badge: isMac ? "⌘Space" : "Win",
      keys: isMac ? ["cmd", "space"] : ["cmd"],
      iconSvg: `<circle cx="11" cy="11" r="7"/><path d="M21 21l-4.35-4.35"/>`,
    },
    {
      title: "切换应用",
      badge: isMac ? "⌘Tab" : "Alt+Tab",
      keys: isMac ? ["cmd", "tab"] : ["alt", "tab"],
      iconSvg: `<rect x="3" y="4" width="7" height="7" rx="1.5"/><rect x="14" y="4" width="7" height="7" rx="1.5"/><rect x="3" y="14" width="7" height="7" rx="1.5"/><rect x="14" y="14" width="7" height="7" rx="1.5"/>`,
      isAppSwitcher: true,
    },
    {
      title: "截屏",
      badge: isMac ? "⇧⌘4" : "Win+⇧S",
      keys: isMac ? ["cmd", "shift", "4"] : ["cmd", "shift", "s"],
      iconSvg: `<path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M18 22V8a2 2 0 0 0-2-2H2"/>`,
    },
    {
      title: "锁屏",
      badge: isMac ? "⌃⌘Q" : "Win+L",
      keys: isMac ? ["ctrl", "cmd", "q"] : ["cmd", "l"],
      iconSvg: `<rect x="5" y="11" width="14" height="10" rx="2"/><path d="M8 11V7a4 4 0 0 1 8 0v4"/>`,
    },
  ];
}

function renderRemoteSheet(): void {
  const snap = conn.state;
  const osKey = snap.hostOs.toLowerCase();

  if (renderedShortcutsOs !== osKey) {
    renderedShortcutsOs = osKey;
    const grid = $<HTMLElement>("remote-shortcuts");
    grid.innerHTML = "";
    for (const sc of shortcutsForOs(osKey)) {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "shortcut-tile";
      btn.innerHTML = `
        <svg class="icon icon-sm accent-fg" viewBox="0 0 24 24" aria-hidden="true">${sc.iconSvg}</svg>
        <span class="shortcut-name">${sc.title}</span>
        <span class="shortcut-badge">${sc.badge}</span>
      `;
      btn.addEventListener("click", () => {
        triggerHaptic("tap");
        if (sc.isAppSwitcher) {
          openSheet(null);
          conn.startAppSwitcher(true, true);
        } else {
          conn.sendKeyCombo(sc.keys);
          showHud(sc.title);
        }
      });
      grid.appendChild(btn);
    }
  }

  // Live media_status
  const m = snap.media;
  $<HTMLElement>("media-title").textContent = m.title || (m.is_playing ? "正在播放" : "暂无媒体播放");
  const subParts = [m.artist, m.app_name].filter(Boolean);
  $<HTMLElement>("media-sub").textContent = subParts.length > 0 ? subParts.join(" · ") : "媒体与亮度控制";

  const volBadge = $<HTMLElement>("media-vol-badge");
  if (m.muted) {
    volBadge.hidden = false;
    volBadge.textContent = "已静音";
  } else if (typeof m.volume === "number") {
    volBadge.hidden = false;
    volBadge.textContent = `音量 ${m.volume}%`;
  } else {
    volBadge.hidden = true;
  }

  const playBtn = $<HTMLButtonElement>("btn-media-play");
  playBtn.innerHTML = m.is_playing
    ? `<svg class="icon icon-sm" viewBox="0 0 24 24"><rect x="6" y="4" width="4" height="16" rx="1"/><rect x="14" y="4" width="4" height="16" rx="1"/></svg>`
    : `<svg class="icon icon-sm" viewBox="0 0 24 24"><path d="M8 5v14l11-7z"/></svg>`;
  $<HTMLButtonElement>("btn-media-mute").classList.toggle("is-accent-soft", m.muted);

  // Portrait file transfer entry
  const fileSnap = fileClient.snapshot;
  $<HTMLElement>("remote-files-entry").hidden = landscapeMq.matches;
  const rBadge = $<HTMLElement>("remote-files-badge");
  rBadge.hidden = fileSnap.pendingCount <= 0;
  rBadge.textContent = String(fileSnap.pendingCount);

  // Clipboard deck
  $<HTMLElement>("remote-clip-section").hidden = !snap.clipboardEnabled;

  // F1-F12 drawer
  $<HTMLElement>("remote-fn-drawer").hidden = !fnDrawerOpen;
  const fnToggle = $<HTMLButtonElement>("btn-toggle-fn");
  fnToggle.textContent = fnDrawerOpen ? "收起 F 键" : "F1–F12";
  fnToggle.classList.toggle("is-active", fnDrawerOpen);
}

// ---- File Transfer Banners & Sheet ----

function renderFileBanners(fSnap: FileTransferSnapshot): void {
  const showDot = fSnap.pendingCount > 0 || fSnap.active !== null;
  filesBadgeTop.hidden = !showDot;
  filesBadgeRail.hidden = !showDot;

  const imeOpen = ime.isOpen;
  if (fSnap.active && !imeOpen) {
    activeTransferBanner.hidden = false;
    offerBanner.hidden = true;
    const dirLabel = fSnap.active.direction === "upload" ? "正在发送到电脑" : "正在保存到手机";
    atbTitle.textContent = `${dirLabel} · ${fSnap.active.fileName}`;
    const pct = fSnap.active.fraction >= 0 ? `${Math.round(fSnap.active.fraction * 100)}%` : "";
    const spd = formatSpeed(fSnap.active.bytesPerSec);
    atbMeta.textContent = [pct, spd].filter(Boolean).join(" · ");
    atbFill.style.width = fSnap.active.fraction >= 0 ? `${Math.round(fSnap.active.fraction * 100)}%` : "35%";
  } else if (fSnap.bannerOffer && !imeOpen) {
    activeTransferBanner.hidden = true;
    offerBanner.hidden = false;
    offerBannerText.textContent = `电脑发来 ${fSnap.bannerOffer.name} (${formatBytes(fSnap.bannerOffer.size)})`;
  } else {
    activeTransferBanner.hidden = true;
    offerBanner.hidden = true;
  }
}

function renderFileTransferUi(fSnap: FileTransferSnapshot): void {
  renderFileBanners(fSnap);

  const snap = conn.state;
  const ready = snap.phase.kind === "connected" && Boolean(snap.fileToken);
  const sub = $<HTMLElement>("files-host-sub");
  if (snap.phase.kind === "connected") {
    sub.textContent = snap.fileToken
      ? `${snap.phase.hostName} · 局域网直传`
      : `${snap.phase.hostName} · 请升级电脑端`;
  } else {
    sub.textContent = "未连接电脑 · 局域网直传";
  }

  $<HTMLButtonElement>("btn-pick-files").disabled = !ready;
  $<HTMLButtonElement>("btn-pick-media").disabled = !ready;

  // Active transfer card
  const activeCard = $<HTMLElement>("files-active-card");
  if (fSnap.active) {
    activeCard.hidden = false;
    const qNote =
      fSnap.active.queueTotal > 1
        ? ` (${fSnap.active.queueIndex}/${fSnap.active.queueTotal})`
        : "";
    $<HTMLElement>("fac-dir").textContent =
      (fSnap.active.direction === "upload" ? "正在发送到电脑" : "正在保存到手机") + qNote;
    $<HTMLElement>("fac-name").textContent = fSnap.active.fileName;
    const pct = fSnap.active.fraction >= 0 ? Math.round(fSnap.active.fraction * 100) : 0;
    $<HTMLElement>("fac-fill").style.width = `${pct}%`;
    const parts = [
      `${formatBytes(fSnap.active.loaded)} / ${formatBytes(fSnap.active.total)}`,
      fSnap.active.fraction >= 0 ? `${pct}%` : "",
      formatSpeed(fSnap.active.bytesPerSec),
    ].filter(Boolean);
    $<HTMLElement>("fac-meta").textContent = parts.join(" · ");
  } else {
    activeCard.hidden = true;
  }

  // Incoming offers list
  const offersList = $<HTMLElement>("files-offers-list");
  offersList.innerHTML = "";
  $<HTMLElement>("files-offers-empty").hidden = fSnap.offers.length > 0;
  for (const offer of fSnap.offers) {
    const row = document.createElement("div");
    row.className = "file-item-row";

    const info = document.createElement("div");
    info.className = "file-item-info";
    const name = document.createElement("div");
    name.className = "file-item-name";
    name.textContent = offer.name;
    const meta = document.createElement("div");
    meta.className = "file-item-meta";
    const statusLabel =
      offer.localStatus === "downloaded"
        ? "已保存"
        : offer.localStatus === "downloading"
          ? "下载中…"
          : offer.localStatus === "failed"
            ? "下载失败"
            : "待接收";
    meta.textContent = `${formatBytes(offer.size)} · ${statusLabel}`;
    info.appendChild(name);
    info.appendChild(meta);

    const actions = document.createElement("div");
    actions.className = "file-item-actions";

    const saveBtn = document.createElement("button");
    saveBtn.type = "button";
    saveBtn.className = `mini-pill-btn${offer.localStatus === "downloaded" ? "" : " is-accent"}`;
    saveBtn.textContent =
      offer.localStatus === "failed"
        ? "重试"
        : offer.localStatus === "downloaded"
          ? "重新保存"
          : "保存";
    saveBtn.disabled = !ready || fSnap.active !== null;
    saveBtn.addEventListener("click", () => {
      triggerHaptic("tap");
      fileClient.downloadOffer(offer);
    });

    const dismissBtn = document.createElement("button");
    dismissBtn.type = "button";
    dismissBtn.className = "banner-x";
    dismissBtn.setAttribute("aria-label", `忽略 ${offer.name}`);
    dismissBtn.innerHTML = `<svg class="icon icon-xs" viewBox="0 0 24 24"><path d="M18 6L6 18M6 6l12 12"/></svg>`;
    dismissBtn.addEventListener("click", () => {
      fileClient.dismissOffer(offer.id);
    });

    actions.appendChild(saveBtn);
    actions.appendChild(dismissBtn);
    row.appendChild(info);
    row.appendChild(actions);
    offersList.appendChild(row);
  }

  // Sent list
  const sentList = $<HTMLElement>("files-sent-list");
  sentList.innerHTML = "";
  $<HTMLElement>("files-sent-empty").hidden = fSnap.sent.length > 0;
  for (const item of fSnap.sent) {
    const row = document.createElement("div");
    row.className = "file-item-row";
    row.innerHTML = `
      <div class="file-item-info">
        <div class="file-item-name"></div>
        <div class="file-item-meta"></div>
      </div>
      <span class="tag-badge is-ok">已到达</span>
    `;
    const nameEl = row.querySelector<HTMLElement>(".file-item-name");
    const metaEl = row.querySelector<HTMLElement>(".file-item-meta");
    if (nameEl) nameEl.textContent = item.name;
    if (metaEl) metaEl.textContent = formatBytes(item.size);
    sentList.appendChild(row);
  }

  if (activeSheet === "remote") renderRemoteSheet();
}

// ---- Settings Sheet Rendering ----

function renderSettingsSheet(): void {
  const snap = conn.state;
  const connected = snap.phase.kind === "connected";

  $<HTMLInputElement>("cfg-sensitivity").value = String(settings.sensitivity);
  $<HTMLElement>("val-sensitivity").textContent = `${settings.sensitivity.toFixed(2)}×`;
  $<HTMLInputElement>("cfg-accelerated").checked = settings.accelerated;
  $<HTMLInputElement>("cfg-scroll-speed").value = String(settings.scrollSpeed);
  $<HTMLElement>("val-scroll-speed").textContent = `${settings.scrollSpeed.toFixed(2)}×`;

  const natEl = $<HTMLInputElement>("cfg-natural-scroll");
  natEl.checked = snap.hostPrefs.natural_scroll;
  natEl.disabled = !connected;

  $<HTMLInputElement>("cfg-tap-click").checked = settings.tapToClick;
  $<HTMLInputElement>("cfg-tap-drag").checked = settings.tapAndDrag;
  $<HTMLInputElement>("cfg-long-press").checked = settings.longPressDrag;
  $<HTMLElement>("row-long-press-ms").hidden = !settings.longPressDrag;
  $<HTMLInputElement>("cfg-long-press-ms").value = String(settings.longPressMs);
  $<HTMLElement>("val-long-press-ms").textContent = `${settings.longPressMs} ms`;
  $<HTMLInputElement>("cfg-pinch").checked = settings.pinchToZoom;
  $<HTMLInputElement>("cfg-gesture-bar").checked = settings.showGestureBar;
  $<HTMLInputElement>("cfg-click-bar").checked = settings.showClickBar;

  // 2x2 three-finger tap options
  const tapGrid = $<HTMLElement>("cfg-three-tap-grid");
  tapGrid.querySelectorAll<HTMLButtonElement>(".seg-btn").forEach((btn) => {
    btn.classList.toggle("is-active", btn.dataset.threeTap === settings.threeFingerTap);
  });

  // 3-finger host gesture rows
  $<HTMLElement>("val-g3-up").textContent = gestureLabel(snap.hostPrefs.g3_up);
  $<HTMLElement>("val-g3-down").textContent = gestureLabel(snap.hostPrefs.g3_down);
  $<HTMLElement>("val-g3-left").textContent = gestureLabel(snap.hostPrefs.g3_left);
  $<HTMLElement>("val-g3-right").textContent = gestureLabel(snap.hostPrefs.g3_right);
  sheetSettings.querySelectorAll<HTMLButtonElement>("[data-g3-key]").forEach((btn) => {
    btn.disabled = !connected;
  });

  // Theme segmented buttons
  $<HTMLElement>("cfg-theme-seg")
    .querySelectorAll<HTMLButtonElement>("[data-theme-opt]")
    .forEach((btn) => {
      btn.classList.toggle("is-active", btn.dataset.themeOpt === settings.themeMode);
    });

  $<HTMLInputElement>("cfg-haptics").checked = settings.hapticsEnabled;
  $<HTMLInputElement>("cfg-keep-on").checked = settings.keepScreenOn;

  // Connection management row
  if (snap.phase.kind === "connected") {
    $<HTMLElement>("cfg-conn-name").textContent = snap.phase.hostName;
    $<HTMLElement>("cfg-conn-addr").textContent = snap.targetAddress || "";
  } else {
    $<HTMLElement>("cfg-conn-name").textContent = "未连接电脑";
    $<HTMLElement>("cfg-conn-addr").textContent = snap.targetAddress || "点击顶部状态胶囊连接";
  }
  $<HTMLButtonElement>("btn-cfg-disconnect").disabled = snap.phase.kind === "idle";
  $<HTMLButtonElement>("btn-cfg-unpair").disabled = !snap.targetServerId && !snap.targetAddress;
}

// ---- Multi-touch Hardware Click Bar + Landscape Gesture Rail ----

function bindClickZones(container: HTMLElement): void {
  const activePointers = new Map<number, MouseBtn>();
  const consumedSwitcherBtns = new Set<MouseBtn>();

  const updateVisual = () => {
    const held = new Set(activePointers.values());
    container.querySelectorAll<HTMLElement>(".click-zone[data-btn]").forEach((zone) => {
      const b = Number(zone.dataset.btn) as MouseBtn;
      zone.classList.toggle("is-pressed", held.has(b));
    });
  };

  const countForBtn = (btn: MouseBtn): number => {
    let n = 0;
    for (const v of activePointers.values()) {
      if (v === btn) n++;
    }
    return n;
  };

  container.querySelectorAll<HTMLElement>(".click-zone[data-btn]").forEach((zone) => {
    const btn = Number(zone.dataset.btn) as MouseBtn;

    zone.addEventListener(
      "pointerdown",
      (e) => {
        e.preventDefault();
        try {
          zone.setPointerCapture(e.pointerId);
        } catch {
          // ignore
        }
        const wasHeld = countForBtn(btn) > 0;
        activePointers.set(e.pointerId, btn);
        updateVisual();
        if (!wasHeld) {
          if (conn.state.appSwitcherActive) {
            consumedSwitcherBtns.add(btn);
            triggerHaptic("tap");
            conn.endAppSwitcher(btn !== BTN.LEFT);
          } else {
            triggerHaptic(btn === BTN.RIGHT ? "right_click" : "tap");
            conn.sendBinary(buttonFrame(btn, BTN_ACTION.DOWN, 0));
          }
        }
      },
      { passive: false },
    );

    const release = (e: PointerEvent) => {
      e.preventDefault();
      const prevBtn = activePointers.get(e.pointerId);
      if (prevBtn === undefined) return;
      activePointers.delete(e.pointerId);
      updateVisual();
      if (countForBtn(prevBtn) === 0) {
        if (consumedSwitcherBtns.has(prevBtn)) {
          consumedSwitcherBtns.delete(prevBtn);
        } else {
          conn.sendBinary(buttonFrame(prevBtn, BTN_ACTION.UP, 0));
          conn.clearStickyModifiers();
        }
      }
    };

    zone.addEventListener("pointerup", release, { passive: false });
    zone.addEventListener("pointercancel", release, { passive: false });
    zone.addEventListener("contextmenu", (e) => e.preventDefault());
  });
}

function bindGestureRail(): void {
  let pointerId: number | null = null;
  let startX = 0;
  let startY = 0;
  let downMs = 0;
  let fired = false;

  const DEFAULT_TEXT = "← 切应用 · ↑调度 · 轻点选应用 →";

  const resetRail = () => {
    pointerId = null;
    fired = false;
    gestureRailEl.classList.remove("is-active");
    gestureRailLabel.textContent = DEFAULT_TEXT;
  };

  gestureRailEl.addEventListener(
    "pointerdown",
    (e) => {
      e.preventDefault();
      if (pointerId !== null) return;
      pointerId = e.pointerId;
      startX = e.clientX;
      startY = e.clientY;
      downMs = performance.now();
      fired = false;
      try {
        gestureRailEl.setPointerCapture(e.pointerId);
      } catch {
        // ignore
      }
      gestureRailEl.classList.add("is-active");
    },
    { passive: false },
  );

  gestureRailEl.addEventListener(
    "pointermove",
    (e) => {
      if (pointerId !== e.pointerId || fired) return;
      e.preventDefault();
      const dx = e.clientX - startX;
      const dy = e.clientY - startY;
      const dir = classifyRailSwipe(dx, dy);
      if (dir === null) return;

      fired = true;
      gestureRailLabel.textContent =
        dir === GESTURE_DIR.LEFT
          ? "← 左滑手势"
          : dir === GESTURE_DIR.RIGHT
            ? "右滑手势 →"
            : dir === GESTURE_DIR.UP
              ? "↑ 上滑手势"
              : "↓ 下滑手势";

      const action = gestureActionFor(conn.state.hostPrefs, dir);
      triggerHaptic("three_finger");
      if (action === "app_switcher") {
        conn.startAppSwitcher(true, true);
      } else {
        cancelAppSwitcherIfActive();
        conn.sendBinary(gestureFrame(3, dir));
        showHud(gestureLabel(action));
      }
    },
    { passive: false },
  );

  gestureRailEl.addEventListener(
    "pointerup",
    (e) => {
      if (pointerId !== e.pointerId) return;
      e.preventDefault();
      const dt = performance.now() - downMs;
      const dist = Math.hypot(e.clientX - startX, e.clientY - startY);
      const wasTap = !fired && dt <= 240 && dist < 10;
      resetRail();
      if (wasTap) {
        triggerHaptic("three_finger");
        conn.startAppSwitcher(true, true);
      }
    },
    { passive: false },
  );

  gestureRailEl.addEventListener("pointercancel", () => resetRail());
  gestureRailEl.addEventListener("contextmenu", (e) => e.preventDefault());
}

// ---- Dock Clipboard Short-Tap Push / Long-Press Pull ----

function bindClipboardLongPressButton(btn: HTMLButtonElement): void {
  let pressTimer: number | null = null;
  let longFired = false;

  const clearTimer = () => {
    if (pressTimer !== null) {
      clearTimeout(pressTimer);
      pressTimer = null;
    }
  };

  btn.addEventListener("pointerdown", (e) => {
    e.preventDefault();
    longFired = false;
    clearTimer();
    pressTimer = window.setTimeout(() => {
      pressTimer = null;
      longFired = true;
      triggerHaptic("right_click");
      pullClipboard();
    }, 450);
  });

  btn.addEventListener("pointerup", (e) => {
    e.preventDefault();
    const didLong = longFired;
    clearTimer();
    if (!didLong) {
      triggerHaptic("tap");
      void pushClipboard(false);
    }
  });

  btn.addEventListener("pointercancel", clearTimer);
  btn.addEventListener("pointerleave", clearTimer);
  btn.addEventListener("contextmenu", (e) => e.preventDefault());
}

// ---- Static Event Bindings ----

function initStaticBindings(): void {
  // Populate static F1-F12 grid
  const fnGrid = $<HTMLElement>("fn-keys-grid");
  for (let i = 1; i <= 12; i++) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "fn-key";
    btn.dataset.remoteKey = `f${i}`;
    btn.textContent = `F${i}`;
    fnGrid.appendChild(btn);
  }

  // Populate 2x2 three-finger tap selector
  const tapGrid = $<HTMLElement>("cfg-three-tap-grid");
  for (const opt of THREE_FINGER_TAP_OPTIONS) {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "seg-btn";
    btn.dataset.threeTap = opt.id;
    btn.textContent = opt.label;
    btn.addEventListener("click", () => {
      triggerHaptic("tap");
      updateSettings({ threeFingerTap: opt.id });
    });
    tapGrid.appendChild(btn);
  }

  // Top bar & landscape rail triggers
  connPill.addEventListener("click", () => openSheet("connect"));
  $<HTMLButtonElement>("rail-status-btn").addEventListener("click", () => openSheet("connect"));
  $<HTMLButtonElement>("btn-files-top").addEventListener("click", () => openSheet("files"));
  $<HTMLButtonElement>("rail-files-btn").addEventListener("click", () => openSheet("files"));
  $<HTMLButtonElement>("btn-remote-top").addEventListener("click", () => openSheet("remote"));
  $<HTMLButtonElement>("rail-remote-btn").addEventListener("click", () => openSheet("remote"));
  $<HTMLButtonElement>("btn-settings-top").addEventListener("click", () => openSheet("settings"));
  $<HTMLButtonElement>("rail-settings-btn").addEventListener("click", () => openSheet("settings"));
  btnFsTop.addEventListener("click", () => void toggleFullscreen());
  railFsBtn.addEventListener("click", () => void toggleFullscreen());

  // IME launcher buttons
  const openImeHandler = () => {
    cancelAppSwitcherIfActive();
    modDrawerOpen = false;
    openSheet(null);
    ime.open();
  };
  $<HTMLButtonElement>("btn-ime-dock").addEventListener("click", openImeHandler);
  $<HTMLButtonElement>("rail-ime-btn").addEventListener("click", openImeHandler);

  // Landscape modifier popover drawer toggle
  railModBtn.addEventListener("click", () => {
    triggerHaptic("tap");
    modDrawerOpen = !modDrawerOpen;
    renderModifiersUi(conn.state);
    renderChromeLayout();
  });

  // Dock / Rail collapse & Zen expand
  const collapse = () => {
    dockCollapsed = true;
    modDrawerOpen = false;
    renderChromeLayout();
  };
  const expand = () => {
    dockCollapsed = false;
    renderChromeLayout();
  };
  $<HTMLButtonElement>("btn-collapse-dock").addEventListener("click", collapse);
  $<HTMLButtonElement>("rail-collapse-btn").addEventListener("click", collapse);
  portraitExpandBtn.addEventListener("click", expand);
  landExpandPill.addEventListener("click", expand);

  // Modifiers (portrait dock + landscape floating drawer)
  document.querySelectorAll<HTMLButtonElement>(".mod-chip[data-mod]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const mod = btn.dataset.mod as ModKey | undefined;
      if (!mod) return;
      cancelAppSwitcherIfActive();
      triggerHaptic("tap");
      conn.tapModifier(mod);
    });
  });

  // Clipboard dock & drawer buttons (short tap = push, long press = pull)
  bindClipboardLongPressButton(btnClipDock);
  bindClipboardLongPressButton(btnClipLand);

  // Touchpad overlays
  $<HTMLButtonElement>("switcher-cancel-btn").addEventListener("click", () => {
    triggerHaptic("tap");
    conn.endAppSwitcher(true);
  });
  onboardingPill.addEventListener("click", () => updateSettings({ onboardingDismissed: true }));

  // Inline banners
  $<HTMLButtonElement>("wechat-banner-close").addEventListener("click", () => {
    wechatDismissed = true;
    renderChromeLayout();
  });
  activeTransferBanner.addEventListener("click", () => openSheet("files"));
  $<HTMLElement>("offer-banner-body").addEventListener("click", () => openSheet("files"));
  $<HTMLButtonElement>("offer-banner-save").addEventListener("click", () => {
    const offer = fileClient.snapshot.bannerOffer;
    if (offer) {
      triggerHaptic("tap");
      fileClient.downloadOffer(offer);
    }
  });
  $<HTMLButtonElement>("offer-banner-close").addEventListener("click", () => {
    fileClient.dismissBanner();
  });

  // Multi-touch click bars & gesture rail
  bindClickZones(clickBarEl);
  bindClickZones(landBottomBarEl);
  bindGestureRail();

  // Sheet backdrop & close buttons
  sheetBackdrop.addEventListener("click", () => {
    if (!dialogGesturePicker.hidden || !dialogClipboard.hidden) {
      closeSubDialogs();
      if (activeSheet === null) sheetBackdrop.hidden = true;
      return;
    }
    openSheet(null);
  });
  document.querySelectorAll<HTMLButtonElement>("[data-close-sheet]").forEach((btn) => {
    btn.addEventListener("click", () => openSheet(null));
  });
  $<HTMLButtonElement>("gesture-picker-close").addEventListener("click", () => {
    closeSubDialogs();
    if (activeSheet === null) sheetBackdrop.hidden = true;
  });
  $<HTMLButtonElement>("clip-dialog-close").addEventListener("click", () => {
    closeSubDialogs();
    if (activeSheet === null) sheetBackdrop.hidden = true;
  });

  // Connect sheet controls
  $<HTMLButtonElement>("btn-connect-current").addEventListener("click", () => {
    triggerHaptic("tap");
    conn.connectCurrentHost();
  });
  $<HTMLButtonElement>("connect-retry-btn").addEventListener("click", () => {
    const addr = conn.state.targetAddress;
    if (!addr) return;
    const parsed = parsePairUri(addr);
    if (parsed) conn.connectTarget(parsed);
  });
  const submitManual = () => {
    const input = $<HTMLInputElement>("manual-addr-input");
    const parsed = parsePairUri(input.value, location.host || undefined);
    if (!parsed) {
      showToast("请输入有效的地址（如 192.168.1.10:8787）或配对链接");
      return;
    }
    triggerHaptic("tap");
    input.value = "";
    conn.connectTarget(parsed);
  };
  $<HTMLButtonElement>("manual-connect-btn").addEventListener("click", submitManual);
  $<HTMLInputElement>("manual-addr-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      submitManual();
    }
  });

  // Pair 6-digit approval form
  const submitCode = () => {
    const input = $<HTMLInputElement>("pair-code-input");
    const code = input.value.replace(/\s+/g, "").trim();
    if (code.length < 4) {
      showToast("请输入 6 位验证码");
      return;
    }
    conn.submitPairCode(code);
    input.value = "";
  };
  $<HTMLButtonElement>("pair-code-submit").addEventListener("click", submitCode);
  $<HTMLInputElement>("pair-code-input").addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      submitCode();
    }
  });
  $<HTMLButtonElement>("pair-cancel-btn").addEventListener("click", () => conn.disconnect());

  // QR Scanner
  $<HTMLButtonElement>("btn-qr-scan").addEventListener("click", () => void startQrScanner());
  $<HTMLButtonElement>("qr-stop-btn").addEventListener("click", () => stopQrScanner());

  // Remote sheet controls
  $<HTMLButtonElement>("btn-toggle-fn").addEventListener("click", () => {
    fnDrawerOpen = !fnDrawerOpen;
    renderRemoteSheet();
  });
  sheetRemote.querySelectorAll<HTMLButtonElement>("[data-media]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const action = btn.dataset.media;
      if (!action) return;
      triggerHaptic("tap");
      conn.sendMedia(action as Parameters<PalmConn["sendMedia"]>[0]);
    });
  });
  sheetRemote.querySelectorAll<HTMLButtonElement>("[data-remote-key]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const key = btn.dataset.remoteKey;
      if (!key) return;
      triggerHaptic("tap");
      conn.sendKeyTap(key);
    });
  });
  $<HTMLButtonElement>("remote-files-entry").addEventListener("click", () => openSheet("files"));
  $<HTMLButtonElement>("btn-clip-push-paste").addEventListener("click", () => void pushClipboard(true));
  $<HTMLButtonElement>("btn-clip-push").addEventListener("click", () => void pushClipboard(false));
  $<HTMLButtonElement>("btn-clip-pull").addEventListener("click", () => pullClipboard());
  $<HTMLButtonElement>("btn-clip-manual").addEventListener("click", () => openClipboardDialog("send", ""));
  const imgInput = $<HTMLInputElement>("clip-image-input");
  $<HTMLButtonElement>("btn-clip-img").addEventListener("click", () => {
    imgInput.value = "";
    imgInput.click();
  });
  imgInput.addEventListener("change", () => {
    const file = imgInput.files?.[0];
    if (file) void sendClipboardImageFile(file);
  });

  // Clipboard Fallback Modal
  const clipTextarea = $<HTMLTextAreaElement>("clip-dialog-text");
  clipTextarea.addEventListener("input", updateClipboardDialogUrlBtn);
  $<HTMLButtonElement>("clip-dlg-open-url").addEventListener("click", () => {
    const url = $<HTMLButtonElement>("clip-dlg-open-url").dataset.url;
    if (!url) return;
    triggerHaptic("tap");
    conn.sendOpenUrl(url);
    closeSubDialogs();
    if (activeSheet === null) sheetBackdrop.hidden = true;
  });
  $<HTMLButtonElement>("clip-dlg-send").addEventListener("click", () => {
    const text = clipTextarea.value;
    if (!text) return;
    triggerHaptic("tap");
    conn.sendClipboardSet(text, false);
    closeSubDialogs();
    if (activeSheet === null) sheetBackdrop.hidden = true;
  });
  $<HTMLButtonElement>("clip-dlg-paste").addEventListener("click", () => {
    const text = clipTextarea.value;
    if (!text) return;
    triggerHaptic("tap");
    conn.sendClipboardSet(text, true);
    showHud("已发送并粘贴");
    closeSubDialogs();
    if (activeSheet === null) sheetBackdrop.hidden = true;
  });
  $<HTMLButtonElement>("clip-dlg-copy").addEventListener("click", async () => {
    const text = clipTextarea.value;
    if (!text) return;
    try {
      if (typeof navigator.clipboard?.writeText === "function") {
        await navigator.clipboard.writeText(text);
      } else {
        clipTextarea.select();
        document.execCommand("copy");
      }
      showHud("已复制到手机剪贴板");
      if (clipboardModalMode === "receive") {
        closeSubDialogs();
        if (activeSheet === null) sheetBackdrop.hidden = true;
      }
    } catch {
      clipTextarea.select();
      showToast("请长按文本框手动复制");
    }
  });

  // File Transfer Sheet
  const pickFilesInput = $<HTMLInputElement>("input-pick-files");
  const pickMediaInput = $<HTMLInputElement>("input-pick-media");
  $<HTMLButtonElement>("btn-pick-files").addEventListener("click", () => {
    pickFilesInput.value = "";
    pickFilesInput.click();
  });
  $<HTMLButtonElement>("btn-pick-media").addEventListener("click", () => {
    pickMediaInput.value = "";
    pickMediaInput.click();
  });
  pickFilesInput.addEventListener("change", () => {
    if (pickFilesInput.files && pickFilesInput.files.length > 0) {
      fileClient.uploadFiles(pickFilesInput.files);
    }
  });
  pickMediaInput.addEventListener("change", () => {
    if (pickMediaInput.files && pickMediaInput.files.length > 0) {
      fileClient.uploadFiles(pickMediaInput.files);
    }
  });
  $<HTMLButtonElement>("btn-files-refresh").addEventListener("click", () => void fileClient.refresh());
  $<HTMLButtonElement>("fac-cancel").addEventListener("click", () => fileClient.cancelActive());

  // Settings Sheet Controls
  $<HTMLInputElement>("cfg-sensitivity").addEventListener("input", (e) => {
    const v = Number((e.target as HTMLInputElement).value);
    updateSettings({ sensitivity: Math.round(v * 100) / 100 });
  });
  $<HTMLInputElement>("cfg-accelerated").addEventListener("change", (e) => {
    updateSettings({ accelerated: (e.target as HTMLInputElement).checked });
  });
  $<HTMLInputElement>("cfg-scroll-speed").addEventListener("input", (e) => {
    const v = Number((e.target as HTMLInputElement).value);
    updateSettings({ scrollSpeed: Math.round(v * 100) / 100 });
  });
  $<HTMLInputElement>("cfg-natural-scroll").addEventListener("change", (e) => {
    conn.sendUpdatePrefs({ natural_scroll: (e.target as HTMLInputElement).checked });
  });
  $<HTMLInputElement>("cfg-tap-click").addEventListener("change", (e) => {
    updateSettings({ tapToClick: (e.target as HTMLInputElement).checked });
  });
  $<HTMLInputElement>("cfg-tap-drag").addEventListener("change", (e) => {
    updateSettings({ tapAndDrag: (e.target as HTMLInputElement).checked });
  });
  $<HTMLInputElement>("cfg-long-press").addEventListener("change", (e) => {
    updateSettings({ longPressDrag: (e.target as HTMLInputElement).checked });
  });
  $<HTMLInputElement>("cfg-long-press-ms").addEventListener("input", (e) => {
    const v = Math.round(Number((e.target as HTMLInputElement).value));
    updateSettings({ longPressMs: v });
  });
  $<HTMLInputElement>("cfg-pinch").addEventListener("change", (e) => {
    updateSettings({ pinchToZoom: (e.target as HTMLInputElement).checked });
  });
  $<HTMLInputElement>("cfg-gesture-bar").addEventListener("change", (e) => {
    updateSettings({ showGestureBar: (e.target as HTMLInputElement).checked });
  });
  $<HTMLInputElement>("cfg-click-bar").addEventListener("change", (e) => {
    updateSettings({ showClickBar: (e.target as HTMLInputElement).checked });
  });
  $<HTMLInputElement>("cfg-haptics").addEventListener("change", (e) => {
    updateSettings({ hapticsEnabled: (e.target as HTMLInputElement).checked });
  });
  $<HTMLInputElement>("cfg-keep-on").addEventListener("change", (e) => {
    updateSettings({ keepScreenOn: (e.target as HTMLInputElement).checked });
  });

  sheetSettings.querySelectorAll<HTMLButtonElement>("[data-g3-key]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const k = btn.dataset.g3Key as G3Key | undefined;
      if (k) openGesturePicker(k);
    });
  });

  $<HTMLElement>("cfg-theme-seg")
    .querySelectorAll<HTMLButtonElement>("[data-theme-opt]")
    .forEach((btn) => {
      btn.addEventListener("click", () => {
        const mode = btn.dataset.themeOpt as ThemeMode | undefined;
        if (mode) {
          triggerHaptic("tap");
          updateSettings({ themeMode: mode });
        }
      });
    });

  $<HTMLButtonElement>("btn-cfg-disconnect").addEventListener("click", () => {
    conn.disconnect();
    openSheet(null);
  });
  $<HTMLButtonElement>("btn-cfg-unpair").addEventListener("click", () => {
    conn.unpairCurrentHost();
    openSheet("connect");
  });

  // Global keyboard Escape closes overlays / cancels app switcher
  document.addEventListener("keydown", (e) => {
    if (e.key !== "Escape") return;
    if (!dialogGesturePicker.hidden || !dialogClipboard.hidden) {
      closeSubDialogs();
      if (activeSheet === null) sheetBackdrop.hidden = true;
    } else if (activeSheet !== null) {
      openSheet(null);
    } else if (conn.state.appSwitcherActive) {
      conn.endAppSwitcher(true);
    }
  });

  // Visibility / lifecycle cleanup
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      engine.releaseAll();
      stopQrScanner();
      conn.onBackground();
      void syncWakeLock();
    } else {
      conn.onForeground();
      void syncWakeLock();
    }
  });
  window.addEventListener("pagehide", () => {
    engine.releaseAll();
    stopQrScanner();
    conn.releaseTransient();
  });
}

// ---- Service Worker Registration (Secure Contexts Only) ----

if (window.isSecureContext && "serviceWorker" in navigator) {
  window.addEventListener("load", () => {
    navigator.serviceWorker.register("/sw.js").catch(() => {
      // ignore SW registration failure
    });
  });
}

// ---- Initialize UI & Auto-Connect ----

initStaticBindings();
applyTheme();
syncFullscreenButtons();
renderStatusChrome(conn.state);
renderModifiersUi(conn.state);
renderChromeLayout();
renderSettingsSheet();
resizeTouchpadCanvas();

if (startupTarget) {
  conn.connectTarget(startupTarget);
} else {
  const currentSaved = hasHttpHost ? findPairedHost(null, location.host) : null;
  const lastId = getLastServerId();
  const lastSaved = lastId ? findPairedHost(lastId, null) : null;
  const preferred = currentSaved ?? lastSaved ?? pairedHosts[0] ?? null;
  if (preferred) {
    conn.connectToPaired(preferred);
  } else {
    openSheet("connect");
  }
}
