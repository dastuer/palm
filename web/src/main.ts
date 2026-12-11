// Palm 前端入口：token 解析、连接/配对、面板切换、Wake Lock、PWA 注册。

import { GestureEngine } from "./gesture";
import { KeyboardCtl } from "./keyboard";
import { Settings } from "./settings";
import { PalmConn, type WelcomeCfg } from "./ws";

// ---- token（一次性配对凭证，URL #/t=xxx 承载）----
const hashTok = location.hash.match(/t=([0-9a-f]{8,64})/)?.[1];
if (hashTok) {
  localStorage.setItem("palm.token", hashTok);
  history.replaceState(null, "", location.pathname + location.search);
}
const token = localStorage.getItem("palm.token");
const cred = localStorage.getItem("palm.cred");
/** 用户主动解除过配对：本次打开不自动连、不弹配对卡（点「配对电脑」才恢复） */
const unpaired = !cred && !token && localStorage.getItem("palm.unpaired") === "1";

// ---- 稳定设备标识（同一浏览器重复配对只占用一条已配对设备记录）----
let deviceId = localStorage.getItem("palm.device");
if (!deviceId) {
  // crypto.randomUUID 仅安全上下文可用；LAN 下是 http，需回退
  deviceId = typeof crypto.randomUUID === "function"
    ? crypto.randomUUID()
    : `d-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 12)}`;
  localStorage.setItem("palm.device", deviceId);
}

// ---- DOM ----
const $ = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const pad = $("touchpad");
const dot = $("dot");
const rttEl = $("rtt");
const toastEl = $("toast");

let toastTimer = 0;
function toast(msg: string) {
  toastEl.textContent = msg;
  toastEl.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => toastEl.classList.remove("show"), 2600) as unknown as number;
}

// ---- 状态与控件 ----
const settings = new Settings();

const engine = new GestureEngine(
  pad,
  (f) => conn.sendBin(f),
  {
    sens: settings.cfg.sens,
    accelK: settings.cfg.precise ? 0 : 1.8,
    scrollSpeed: settings.cfg.scrollSpeed,
    tapEnabled: settings.cfg.tapEnabled,
    longPressMs: settings.cfg.longPressMs,
  },
);

const conn = new PalmConn(
  {
    onState: (s, detail) => {
      dot.className = { paired: "ok", connecting: "off", pending: "pairing", offline: "off", busy: "off", need_token: "off" }[s] ?? "off";
      rttEl.textContent = s === "paired" ? rttEl.textContent : "—";
      // 配对卡只在真的需要用户给凭证时展示；连接中/离线不抢展示权
      // （首次打开时卡片先出现，若在这里因 connecting 就隐藏，用户什么都看不到）
      if (s === "need_token") {
        localStorage.removeItem("palm.token");
        showPairCard();
        $("pair-status").textContent = detail ?? "";
      } else if (s === "paired") {
        $("paircard").classList.add("hidden");
      } else if (s === "busy") {
        toast(detail ?? "有设备正在控制");
      }
    },
    onRtt: (ms) => {
      rttEl.textContent = `${ms}ms`;
    },
    onWelcome: (cfg: WelcomeCfg, trusted: boolean) => {
      settings.applyServer(cfg);
      if (!trusted) toast("电脑端缺少辅助功能权限，输入注入暂不可用");
    },
    onPaired: (name) => {
      $("paircard").classList.add("hidden");
      $("pinentry").classList.add("hidden");
      // 真正连上了：清掉"用户断开/未配对"标记，下次打开正常自动连
      localStorage.removeItem("palm.disconnected");
      localStorage.removeItem("palm.unpaired");
      toast(`已连接：${name}`);
    },
    onPinNeeded: () => {
      $("pinentry").classList.remove("hidden");
      $("pin-input").focus();
    },
    onToast: toast,
  },
  cred,
  token,
  deviceId,
);

// 启动策略：从未配对过 → 直接展示配对卡；
// 解除过配对（palm.unpaired）→ 保持静默，不自动连也不弹窗，等用户点「配对」；
// 上次主动断开（palm.disconnected）→ 本次打开也不自动连，用户点「配对电脑」恢复
const showPairCard = () => {
  $("paircard").classList.remove("hidden");
  $("pair-status").textContent = "";
};
const wasDisconnected = localStorage.getItem("palm.disconnected") === "1";
if (unpaired) {
  conn.suspend();
  $("pair-status").textContent = "已解除配对，点击下方按钮重新连接电脑";
} else if (!cred && !token) {
  showPairCard();
} else if (wasDisconnected) {
  conn.suspend();
}

settings.onChange = (s) => {
  engine.setOpts({
    sens: s.sens,
    accelK: s.precise ? 0 : 1.8,
    scrollSpeed: s.scrollSpeed,
    tapEnabled: s.tapEnabled,
    longPressMs: s.longPressMs,
  });
  conn.send(settings.serverPatch());
};

// ---- 键盘 ----
const kb = new KeyboardCtl((o) => conn.send(o), {
  keybar: $("keybar"),
  keysPanel: $("keys"),
  ime: $("ime") as HTMLInputElement,
  onToast: toast,
});
$("ime-toggle").addEventListener("click", () => kb.focusIme());
$("pin-go").addEventListener("click", () => {
  const pin = ($("pin-input") as HTMLInputElement).value.trim();
  if (/^\d{4}$/.test(pin)) {
    conn.submitPin(pin);
    $("pinentry").classList.add("hidden");
  } else {
    toast("PIN 为 4 位数字");
  }
});
$("pin-input").addEventListener("keydown", (e) => {
  if (e.key === "Enter") $("pin-go").click();
});

// ---- 面板切换 ----
const panels: Array<[string, HTMLElement]> = [
  ["tab-touch", pad],
  ["tab-keys", $("keys")],
  ["tab-cfg", $("cfg")],
];
for (const [tabId, panel] of panels) {
  $(tabId).addEventListener("click", () => {
    for (const [t2, p2] of panels) {
      $(t2).classList.toggle("on", t2 === tabId);
      p2.classList.toggle("hidden", p2 !== panel);
    }
    if (tabId !== "tab-keys") kb.blurIme();
  });
}

// ---- 配对卡片 ----
$("pair-go").addEventListener("click", () => {
  const url = ($("pair-url") as HTMLInputElement).value.trim();
  const m = url.match(/t=([0-9a-f]{8,64})/);
  if (m) {
    localStorage.setItem("palm.token", m[1]);
    localStorage.removeItem("palm.unpaired");
    location.reload();
  } else {
    toast("链接里没有 #/t=… token");
  }
});
$("pair-close").addEventListener("click", () => {
  // 用户主动关闭：不自动重连，也不在重连循环里反复弹（设置页「配对电脑」可再打开）
  $("paircard").classList.add("hidden");
  conn.suspend();
});
/** 顶栏/设置页的「配对电脑」入口：恢复连接并展示配对卡 */
function openPairCard() {
  localStorage.removeItem("palm.unpaired");
  localStorage.removeItem("palm.disconnected");
  conn.resume();
  showPairCard();
  conn.connect();
}
$("pair-open").addEventListener("click", openPairCard);

/** 断开连接：只停连接、保留配对凭证；下次打开页面/点「配对电脑」可恢复 */
$("disconnect").addEventListener("click", () => {
  localStorage.setItem("palm.disconnected", "1");
  conn.suspend();
  dot.className = "off";
  rttEl.textContent = "—";
  toast("已断开连接（配对已保留）");
});

// ---- Wake Lock（防息屏，iOS 16.4+）----
async function requestWakeLock() {
  try {
    await (navigator as any).wakeLock?.request("screen");
  } catch {
    /* 不支持或被拒绝 */
  }
}
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) requestWakeLock();
});
requestWakeLock();

// ---- 微信内置浏览器提示（§11）----
if (/MicroMessenger/i.test(navigator.userAgent)) {
  toast("微信内可能无法连接，请用 Safari/Chrome 打开本页");
}

// ---- 启动 ----
if (!unpaired && !wasDisconnected) conn.connect();

// PWA Service Worker（仅 https 或 localhost 有意义）
if ("serviceWorker" in navigator && (location.protocol === "https:" || ["localhost", "127.0.0.1"].includes(location.hostname))) {
  navigator.serviceWorker.register("/sw.js").catch(() => {});
}
