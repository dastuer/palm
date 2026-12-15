// Palm Web PWA v2 settings, paired hosts, and gesture option catalogs.
// Defaults & option tables match Android v2.2.3 (`PrefsStore.kt` & `SettingsScreen.kt`).

import { randomId } from "./proto";
import type { PairedHost } from "./proto";

export type ThemeMode = "system" | "dark" | "light";
export type ThreeFingerTapAction = "look_up" | "middle_click" | "app_switcher" | "off";

export interface GestureOptionItem {
  id: string;
  label: string;
}

export interface GestureOptionGroup {
  title: string;
  items: readonly GestureOptionItem[];
}

export const GESTURE_OPTION_GROUPS: readonly GestureOptionGroup[] = [
  {
    title: "窗口与应用",
    items: [
      { id: "mission_control", label: "调度中心" },
      { id: "app_expose", label: "应用窗口" },
      { id: "app_switcher", label: "交互式切应用" },
      { id: "app_prev", label: "上一个应用" },
      { id: "app_next", label: "下一个应用" },
    ],
  },
  {
    title: "桌面与浏览",
    items: [
      { id: "space_left", label: "左侧桌面" },
      { id: "space_right", label: "右侧桌面" },
      { id: "page_back", label: "页面后退" },
      { id: "page_forward", label: "页面前进" },
    ],
  },
  {
    title: "系统与效率",
    items: [
      { id: "look_up", label: "查询与预览" },
      { id: "show_desktop", label: "显示桌面" },
      { id: "screenshot", label: "区域截屏" },
      { id: "lock_screen", label: "锁定屏幕" },
      { id: "display_sleep", label: "关闭显示器" },
    ],
  },
] as const;

const GESTURE_LABELS: Record<string, string> = (() => {
  const map: Record<string, string> = { none: "无动作" };
  for (const g of GESTURE_OPTION_GROUPS) {
    for (const item of g.items) {
      map[item.id] = item.label;
    }
  }
  return map;
})();

export function gestureLabel(id: string): string {
  return GESTURE_LABELS[id] ?? id;
}

export const THREE_FINGER_TAP_OPTIONS: readonly {
  id: ThreeFingerTapAction;
  label: string;
}[] = [
  { id: "look_up", label: "查询与预览" },
  { id: "middle_click", label: "中键点击" },
  { id: "app_switcher", label: "交互式切应用" },
  { id: "off", label: "关闭" },
] as const;

export interface AppSettings {
  sensitivity: number;
  accelerated: boolean;
  scrollSpeed: number;
  tapToClick: boolean;
  tapAndDrag: boolean;
  longPressDrag: boolean;
  longPressMs: number;
  pinchToZoom: boolean;
  threeFingerTap: ThreeFingerTapAction;
  showClickBar: boolean;
  showGestureBar: boolean;
  hapticsEnabled: boolean;
  keepScreenOn: boolean;
  themeMode: ThemeMode;
  imeLiveMode: boolean;
  onboardingDismissed: boolean;
}

export const DEFAULT_SETTINGS: AppSettings = {
  sensitivity: 1.0,
  accelerated: true,
  scrollSpeed: 1.0,
  tapToClick: true,
  tapAndDrag: true,
  longPressDrag: true,
  longPressMs: 420,
  pinchToZoom: true,
  threeFingerTap: "look_up",
  showClickBar: false,
  showGestureBar: true,
  hapticsEnabled: true,
  keepScreenOn: true,
  themeMode: "system",
  imeLiveMode: true,
  onboardingDismissed: false,
};

const KEY_SETTINGS = "palm_v2.settings";
const KEY_HOSTS = "palm_v2.hosts";
const KEY_LAST_HOST = "palm_v2.last_server_id";
const KEY_DEVICE_ID = "palm_v2.device_id";

function safeStorage(): Storage | null {
  try {
    return typeof globalThis.localStorage !== "undefined" ? globalThis.localStorage : null;
  } catch {
    return null;
  }
}

/** Clean up obsolete v1 token key so it cannot linger in storage. */
export function cleanupLegacyV1Storage(): void {
  const ls = safeStorage();
  if (!ls) return;
  try {
    ls.removeItem("palm.token");
  } catch {
    // ignore storage errors
  }
}

function clampNum(v: unknown, min: number, max: number, fallback: number): number {
  const n = typeof v === "number" ? v : Number(v);
  if (!Number.isFinite(n)) return fallback;
  return Math.max(min, Math.min(max, n));
}

function parseThemeMode(v: unknown): ThemeMode {
  return v === "dark" || v === "light" || v === "system" ? v : "system";
}

function parseThreeTap(v: unknown): ThreeFingerTapAction {
  return v === "look_up" || v === "middle_click" || v === "app_switcher" || v === "off"
    ? v
    : "look_up";
}

export function loadSettings(): AppSettings {
  const ls = safeStorage();
  if (!ls) return { ...DEFAULT_SETTINGS };
  try {
    const raw = ls.getItem(KEY_SETTINGS);
    if (!raw) return { ...DEFAULT_SETTINGS };
    const p = JSON.parse(raw) as Record<string, unknown>;
    return {
      sensitivity: clampNum(p.sensitivity, 0.3, 3.0, DEFAULT_SETTINGS.sensitivity),
      accelerated: typeof p.accelerated === "boolean" ? p.accelerated : DEFAULT_SETTINGS.accelerated,
      scrollSpeed: clampNum(p.scrollSpeed, 0.3, 3.0, DEFAULT_SETTINGS.scrollSpeed),
      tapToClick: typeof p.tapToClick === "boolean" ? p.tapToClick : DEFAULT_SETTINGS.tapToClick,
      tapAndDrag: typeof p.tapAndDrag === "boolean" ? p.tapAndDrag : DEFAULT_SETTINGS.tapAndDrag,
      longPressDrag:
        typeof p.longPressDrag === "boolean" ? p.longPressDrag : DEFAULT_SETTINGS.longPressDrag,
      longPressMs: Math.round(clampNum(p.longPressMs, 250, 750, DEFAULT_SETTINGS.longPressMs)),
      pinchToZoom: typeof p.pinchToZoom === "boolean" ? p.pinchToZoom : DEFAULT_SETTINGS.pinchToZoom,
      threeFingerTap: parseThreeTap(p.threeFingerTap),
      showClickBar:
        typeof p.showClickBar === "boolean" ? p.showClickBar : DEFAULT_SETTINGS.showClickBar,
      showGestureBar:
        typeof p.showGestureBar === "boolean" ? p.showGestureBar : DEFAULT_SETTINGS.showGestureBar,
      hapticsEnabled:
        typeof p.hapticsEnabled === "boolean" ? p.hapticsEnabled : DEFAULT_SETTINGS.hapticsEnabled,
      keepScreenOn:
        typeof p.keepScreenOn === "boolean" ? p.keepScreenOn : DEFAULT_SETTINGS.keepScreenOn,
      themeMode: parseThemeMode(p.themeMode),
      imeLiveMode: typeof p.imeLiveMode === "boolean" ? p.imeLiveMode : DEFAULT_SETTINGS.imeLiveMode,
      onboardingDismissed:
        typeof p.onboardingDismissed === "boolean"
          ? p.onboardingDismissed
          : DEFAULT_SETTINGS.onboardingDismissed,
    };
  } catch {
    return { ...DEFAULT_SETTINGS };
  }
}

export function saveSettings(next: AppSettings): void {
  const ls = safeStorage();
  if (!ls) return;
  try {
    ls.setItem(KEY_SETTINGS, JSON.stringify(next));
  } catch {
    // ignore quota errors
  }
}

export function loadPairedHosts(): PairedHost[] {
  const ls = safeStorage();
  if (!ls) return [];
  try {
    const raw = ls.getItem(KEY_HOSTS);
    if (!raw) return [];
    const arr = JSON.parse(raw);
    if (!Array.isArray(arr)) return [];
    const out: PairedHost[] = [];
    for (const item of arr) {
      if (!item || typeof item !== "object") continue;
      const o = item as Record<string, unknown>;
      const serverId = typeof o.serverId === "string" ? o.serverId : "";
      const address = typeof o.address === "string" ? o.address : "";
      const cred = typeof o.cred === "string" ? o.cred : "";
      if ((!serverId && !address) || !cred) continue;
      out.push({
        serverId,
        name: typeof o.name === "string" && o.name.trim() ? o.name.trim() : address || "Computer",
        address,
        os: typeof o.os === "string" && o.os ? o.os : "macos",
        cred,
        lastUsedMs: typeof o.lastUsedMs === "number" ? o.lastUsedMs : 0,
      });
    }
    return out.sort((a, b) => b.lastUsedMs - a.lastUsedMs);
  } catch {
    return [];
  }
}

export function savePairedHosts(hosts: PairedHost[]): void {
  const ls = safeStorage();
  if (!ls) return;
  try {
    ls.setItem(KEY_HOSTS, JSON.stringify(hosts));
  } catch {
    // ignore
  }
}

export function upsertPairedHost(host: PairedHost): PairedHost[] {
  const list = loadPairedHosts();
  const keyMatch = (h: PairedHost) =>
    host.serverId ? h.serverId === host.serverId : h.address === host.address;
  const idx = list.findIndex(keyMatch);
  if (idx >= 0) {
    list[idx] = host;
  } else {
    list.unshift(host);
  }
  list.sort((a, b) => b.lastUsedMs - a.lastUsedMs);
  savePairedHosts(list);
  setLastServerId(host.serverId || host.address);
  return list;
}

export function removePairedHost(serverIdOrAddress: string): PairedHost[] {
  const list = loadPairedHosts().filter(
    (h) => h.serverId !== serverIdOrAddress && h.address !== serverIdOrAddress,
  );
  savePairedHosts(list);
  if (getLastServerId() === serverIdOrAddress) {
    setLastServerId(null);
  }
  return list;
}

export function findPairedHost(serverId?: string | null, address?: string | null): PairedHost | null {
  const list = loadPairedHosts();
  if (serverId) {
    const byId = list.find((h) => h.serverId === serverId);
    if (byId) return byId;
  }
  if (address) {
    const byAddr = list.find((h) => h.address === address);
    if (byAddr) return byAddr;
  }
  return null;
}

export function getLastServerId(): string | null {
  const ls = safeStorage();
  if (!ls) return null;
  try {
    return ls.getItem(KEY_LAST_HOST);
  } catch {
    return null;
  }
}

export function setLastServerId(id: string | null): void {
  const ls = safeStorage();
  if (!ls) return;
  try {
    if (id) ls.setItem(KEY_LAST_HOST, id);
    else ls.removeItem(KEY_LAST_HOST);
  } catch {
    // ignore
  }
}

export function getDeviceId(): string {
  const ls = safeStorage();
  if (ls) {
    try {
      const existing = ls.getItem(KEY_DEVICE_ID);
      if (existing) return existing;
      const fresh = randomId();
      ls.setItem(KEY_DEVICE_ID, fresh);
      return fresh;
    } catch {
      // fall through
    }
  }
  return randomId();
}

export function getDeviceName(): string {
  const nav = typeof globalThis.navigator !== "undefined" ? globalThis.navigator : null;
  const ua = nav?.userAgent ?? "";
  if (!ua) return "Web Browser";

  let os = "";
  if (/iPhone/i.test(ua)) os = "iPhone";
  else if (/iPad/i.test(ua) || (/Macintosh/i.test(ua) && (nav?.maxTouchPoints ?? 0) > 1)) os = "iPad";
  else if (/Android/i.test(ua)) os = "Android";
  else if (/Macintosh|Mac OS X/i.test(ua)) os = "macOS";
  else if (/Windows/i.test(ua)) os = "Windows";
  else if (/Linux/i.test(ua)) os = "Linux";

  let browser = "Browser";
  if (/MicroMessenger/i.test(ua)) browser = "WeChat";
  else if (/EdgA?|EdgiOS/i.test(ua)) browser = "Edge";
  else if (/CriOS|Chrome/i.test(ua)) browser = "Chrome";
  else if (/FxiOS|Firefox/i.test(ua)) browser = "Firefox";
  else if (/Safari/i.test(ua)) browser = "Safari";

  return os ? `${os} ${browser}` : `Web ${browser}`;
}
