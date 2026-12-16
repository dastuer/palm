//! Self-contained Local Admin Console HTML/CSS/JS served ONLY on authenticated `127.0.0.1` loopback.
//!
//! Brings full macOS `Palm.app` parity (live SSE status, App/Web PWA dual QR, 6-digit pair approval,
//! device revocation, native/drag-drop file transfer, grouped 3-finger gesture settings, autostart,
//! file-manager share integration, and one-click self-update) to Windows and Linux with zero
//! external runtime or webview dependencies.

pub const CONSOLE_HTML: &str = r##"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Palm 控制面板</title>
<style>
  :root {
    color-scheme: dark light;
    --canvas: #0A0B0E;
    --surface: #161920;
    --elev: #1E222C;
    --hairline: rgba(255,255,255,.09);
    --text: #F1F3F7;
    --text2: #9AA3B5;
    --muted: #667085;
    --accent: #3B82F6;
    --accent-soft: rgba(59,130,246,.16);
    --success: #22C55E;
    --success-soft: rgba(34,197,94,.16);
    --warn: #F59E0B;
    --warn-soft: rgba(245,158,11,.16);
    --danger: #EF4444;
    --danger-soft: rgba(239,68,68,.16);
    --radius: 16px;
  }
  @media (prefers-color-scheme: light) {
    :root:not([data-theme="dark"]) {
      --canvas: #EEF0F4;
      --surface: #FFFFFF;
      --elev: #E6EAF0;
      --hairline: rgba(15,23,42,.10);
      --text: #111827;
      --text2: #5B6475;
      --muted: #94A3B8;
      --accent: #2563EB;
      --accent-soft: rgba(37,99,235,.12);
      --success: #16A34A;
      --success-soft: rgba(22,163,74,.13);
      --warn: #D97706;
      --warn-soft: rgba(217,119,6,.13);
      --danger: #DC2626;
      --danger-soft: rgba(220,38,38,.12);
    }
  }
  :root[data-theme="light"] {
    color-scheme: light;
    --canvas: #F3F5F9;
    --surface: #FFFFFF;
    --elev: #E9EDF4;
    --hairline: rgba(15,23,42,.10);
    --text: #111827;
    --text2: #5B6475;
    --muted: #94A3B8;
    --accent: #2563EB;
    --accent-soft: rgba(37,99,235,.12);
    --success: #16A34A;
    --success-soft: rgba(22,163,74,.13);
    --warn: #D97706;
    --warn-soft: rgba(217,119,6,.13);
    --danger: #DC2626;
    --danger-soft: rgba(220,38,38,.12);
  }
  :root[data-theme="dark"] {
    color-scheme: dark;
    --canvas: #111318;
    --surface: #181B22;
    --elev: #20242E;
  }
  * { box-sizing: border-box; }
  body {
    margin: 0; min-height: 100dvh; background: var(--canvas); color: var(--text);
    font: 14px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", "PingFang SC", "Microsoft YaHei", "Noto Sans SC", sans-serif;
    -webkit-font-smoothing: antialiased;
  }
  .wrap { max-width: 960px; margin: 0 auto; padding: 20px 18px 40px; }
  header.top {
    display: flex; align-items: center; justify-content: space-between; gap: 14px; flex-wrap: wrap;
    background: var(--surface); border: 1px solid var(--hairline); border-radius: 18px;
    padding: 14px 18px; margin-bottom: 16px;
  }
  .brand { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .brand-icon {
    width: 38px; height: 38px; border-radius: 10px; flex-shrink: 0;
    background: linear-gradient(135deg, #1B212C, #0C0E13);
    border: 1px solid rgba(255,255,255,.12);
    display: grid; place-items: center;
  }
  .brand-title { font-size: 16px; font-weight: 650; display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .brand-sub { font-size: 12px; color: var(--text2); display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .badge {
    display: inline-flex; align-items: center; gap: 6px; padding: 3px 9px; border-radius: 999px;
    font-size: 11.5px; font-weight: 600; background: var(--elev); color: var(--text2);
  }
  .badge.ok { background: var(--success-soft); color: var(--success); }
  .badge.warn { background: var(--warn-soft); color: var(--warn); }
  .badge.err { background: var(--danger-soft); color: var(--danger); }
  .badge.accent { background: var(--accent-soft); color: var(--accent); }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: currentColor; display: inline-block; }
  .top-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .tabs {
    display: inline-flex; gap: 4px; background: var(--surface); border: 1px solid var(--hairline);
    border-radius: 12px; padding: 4px; margin-bottom: 16px;
  }
  .tab {
    border: 0; background: transparent; color: var(--text2); padding: 7px 16px; border-radius: 9px;
    font: inherit; font-weight: 600; cursor: pointer; transition: .15s;
  }
  .tab.active { background: var(--accent); color: #fff; }
  .grid { display: grid; grid-template-columns: minmax(0, 1.05fr) minmax(0, 1fr); gap: 16px; align-items: start; }
  @media (max-width: 780px) { .grid { grid-template-columns: 1fr; } }
  .col { display: flex; flex-direction: column; gap: 16px; min-width: 0; }
  .card {
    background: var(--surface); border: 1px solid var(--hairline); border-radius: var(--radius);
    padding: 16px; min-width: 0;
  }
  .card h2 {
    margin: 0 0 12px; font-size: 14px; font-weight: 650; display: flex; align-items: center;
    justify-content: space-between; gap: 8px;
  }
  .muted { color: var(--text2); font-size: 12.5px; }
  .mono { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
  .banner {
    border-radius: 14px; padding: 13px 16px; margin-bottom: 16px;
    display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap;
    border: 1px solid var(--hairline);
  }
  .banner.warn { background: var(--warn-soft); border-color: rgba(245,158,11,.35); }
  .banner.pair { background: var(--accent-soft); border-color: rgba(59,130,246,.42); }
  .pair-code { font-size: 24px; font-weight: 750; letter-spacing: 3px; color: var(--accent); }
  button, select, input[type="text"], input[type="number"] {
    font: inherit; color: var(--text);
  }
  .btn {
    border: 1px solid var(--hairline); background: var(--elev); color: var(--text);
    padding: 7px 13px; border-radius: 10px; font-size: 13px; font-weight: 600;
    cursor: pointer; display: inline-flex; align-items: center; justify-content: center; gap: 6px;
    transition: opacity .15s, background .15s;
  }
  .btn:hover { opacity: .9; }
  .btn:disabled { opacity: .45; cursor: not-allowed; }
  .btn.primary { background: var(--accent); border-color: transparent; color: #fff; }
  .btn.danger { background: var(--danger-soft); border-color: rgba(239,68,68,.32); color: var(--danger); }
  .btn.danger.solid { background: var(--danger); color: #fff; border-color: transparent; }
  .btn.sm { padding: 5px 10px; font-size: 12px; border-radius: 8px; }
  .seg {
    display: inline-flex; background: var(--elev); border: 1px solid var(--hairline);
    border-radius: 10px; padding: 3px; gap: 3px;
  }
  .seg button {
    border: 0; background: transparent; color: var(--text2); padding: 5px 11px;
    border-radius: 7px; font-size: 12.5px; font-weight: 600; cursor: pointer;
  }
  .seg button.active { background: var(--surface); color: var(--text); box-shadow: 0 1px 3px rgba(0,0,0,.18); }
  .qr-wrap { display: flex; flex-direction: column; align-items: center; gap: 10px; margin-top: 10px; }
  .qr-box {
    width: 196px; height: 196px; padding: 10px; border-radius: 14px; background: #fff;
    display: grid; place-items: center; box-shadow: 0 4px 16px rgba(0,0,0,.14);
  }
  .qr-box svg { width: 100%; height: 100%; display: block; }
  .url-chip {
    width: 100%; padding: 7px 10px; border-radius: 9px; background: var(--elev);
    border: 1px solid var(--hairline); font-size: 11.5px; color: var(--text2);
    word-break: break-all; user-select: all;
  }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap; }
  .row-nowrap { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .grow { flex: 1; min-width: 0; }
  .list { display: flex; flex-direction: column; gap: 8px; }
  .item {
    display: flex; align-items: center; justify-content: space-between; gap: 10px;
    padding: 10px 12px; border-radius: 12px; background: var(--elev); border: 1px solid var(--hairline);
  }
  .item-main { min-width: 0; flex: 1; }
  .item-title { font-weight: 600; font-size: 13.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .item-sub { font-size: 12px; color: var(--text2); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .dropzone {
    border: 1.5px dashed var(--hairline); border-radius: 12px; padding: 14px; text-align: center;
    background: rgba(59,130,246,.04); transition: .15s; margin-bottom: 10px;
  }
  .dropzone.over { border-color: var(--accent); background: var(--accent-soft); }
  .field { display: flex; flex-direction: column; gap: 5px; margin-bottom: 12px; }
  .field:last-child { margin-bottom: 0; }
  .field label { font-size: 12.5px; font-weight: 600; color: var(--text2); }
  input[type="text"], input[type="number"], select {
    width: 100%; padding: 8px 10px; border-radius: 10px; border: 1px solid var(--hairline);
    background: var(--elev); outline: none;
  }
  input[type="text"]:focus, input[type="number"]:focus, select:focus { border-color: var(--accent); }
  .switch-row {
    display: flex; align-items: center; justify-content: space-between; gap: 12px;
    padding: 9px 0; border-bottom: 1px solid var(--hairline);
  }
  .switch-row:last-child { border-bottom: 0; padding-bottom: 0; }
  .switch-row:first-child { padding-top: 0; }
  input[type="checkbox"].toggle {
    appearance: none; width: 40px; height: 22px; border-radius: 999px; background: var(--muted);
    position: relative; cursor: pointer; flex-shrink: 0; transition: .18s;
  }
  input[type="checkbox"].toggle:checked { background: var(--accent); }
  input[type="checkbox"].toggle::after {
    content: ""; position: absolute; top: 3px; left: 3px; width: 16px; height: 16px;
    border-radius: 50%; background: #fff; transition: transform .18s;
  }
  input[type="checkbox"].toggle:checked::after { transform: translateX(18px); }
  .g3-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 10px; }
  @media (max-width: 540px) { .g3-grid { grid-template-columns: 1fr; } }
  .toast {
    position: fixed; bottom: 20px; left: 50%; transform: translateX(-50%) translateY(16px);
    background: var(--surface); color: var(--text); border: 1px solid var(--hairline);
    padding: 9px 16px; border-radius: 999px; font-size: 13px; font-weight: 600;
    box-shadow: 0 8px 28px rgba(0,0,0,.3); opacity: 0; pointer-events: none; transition: .2s;
    z-index: 99;
  }
  .toast.show { opacity: 1; transform: translateX(-50%) translateY(0); }
  .hidden { display: none !important; }
  .notes {
    white-space: pre-wrap; font-size: 12px; color: var(--text2); background: var(--elev);
    border-radius: 10px; padding: 10px; max-height: 160px; overflow: auto; margin-top: 8px;
  }

  /* Compact Windows native tray popover mode (?popover=1) */
  body.popover {
    min-height: 0; font-size: 13px; line-height: 1.42; overflow-x: hidden; user-select: none;
  }
  body.popover input, body.popover select, body.popover .url-chip, body.popover .notes {
    user-select: text;
  }
  body.popover::-webkit-scrollbar { width: 6px; }
  body.popover::-webkit-scrollbar-track { background: transparent; }
  body.popover::-webkit-scrollbar-thumb {
    background: rgba(148,163,184,.28); border-radius: 999px;
  }
  body.popover::-webkit-scrollbar-thumb:hover { background: rgba(148,163,184,.45); }
  body.popover .wrap {
    max-width: none; padding: 0 12px 12px;
  }
  body.popover header.top {
    position: sticky; top: 0; z-index: 20;
    margin: 0 -12px 10px; padding: 10px 12px; border-radius: 0;
    border: 0; border-bottom: 1px solid var(--hairline); gap: 8px; flex-wrap: nowrap;
  }
  body.popover .brand { gap: 9px; flex: 1; min-width: 0; }
  body.popover .brand-icon { width: 32px; height: 32px; border-radius: 8px; }
  body.popover .brand-icon svg { width: 20px; height: 20px; }
  body.popover .brand-title { font-size: 14px; gap: 5px; flex-wrap: nowrap; }
  body.popover #host-name {
    overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 118px; display: inline-block;
  }
  body.popover #os-badge { display: none; }
  body.popover .brand-sub { font-size: 11px; gap: 5px; margin-top: 1px; }
  body.popover .badge { padding: 2px 7px; font-size: 10.5px; }
  body.popover #addr-badge { display: none; }
  body.popover .top-actions { gap: 5px; flex-wrap: nowrap; flex-shrink: 0; }
  body.popover .top-actions .btn { padding: 5px 8px; font-size: 11.5px; border-radius: 8px; }
  body.popover .tabs {
    display: flex; width: 100%; margin-bottom: 10px; padding: 3px; border-radius: 10px;
  }
  body.popover .tab { flex: 1; padding: 5px 10px; font-size: 12.5px; border-radius: 7px; }
  body.popover .grid { grid-template-columns: 1fr; gap: 10px; }
  body.popover .col { gap: 10px; }
  body.popover .card { padding: 12px; border-radius: 13px; }
  body.popover .card h2 { margin: 0 0 9px; font-size: 13px; }
  body.popover .card.qr-collapsed h2 { margin-bottom: 0; }
  body.popover .banner { padding: 10px 12px; margin-bottom: 10px; border-radius: 12px; gap: 8px; }
  body.popover .pair-code { font-size: 20px; letter-spacing: 2px; }
  body.popover .qr-wrap { gap: 8px; margin-top: 8px; }
  body.popover .qr-box { width: 156px; height: 156px; padding: 8px; border-radius: 12px; }
  body.popover .url-chip { font-size: 10.5px; padding: 6px 8px; }
  body.popover .dropzone { padding: 10px; margin-bottom: 8px; }
  body.popover #btn-browser-files { display: none; }
  body.popover .item { padding: 8px 10px; border-radius: 10px; gap: 8px; }
  body.popover .item-title { font-size: 12.5px; }
  body.popover .item-sub { font-size: 11px; }
  body.popover .g3-grid { grid-template-columns: 1fr; gap: 8px; }
  body.popover .field { margin-bottom: 9px; }
  body.popover .toast { bottom: 12px; padding: 7px 13px; font-size: 12px; max-width: calc(100% - 24px); }
</style>
</head>
<body>
<div class="wrap">
  <header class="top">
    <div class="brand">
      <div class="brand-icon" aria-hidden="true">
        <svg width="24" height="24" viewBox="0 0 24 24" fill="none">
          <rect x="3" y="4" width="18" height="16" rx="4" fill="#1E2430" stroke="rgba(255,255,255,.22)" stroke-width="1.2"/>
          <circle cx="12.5" cy="11.5" r="4.2" fill="rgba(59,130,246,.28)"/>
          <circle cx="12.5" cy="11.5" r="2.1" fill="#60A5FA"/>
          <line x1="6" y1="16.5" x2="18" y2="16.5" stroke="rgba(255,255,255,.2)" stroke-width="1.1"/>
        </svg>
      </div>
      <div>
        <div class="brand-title">
          <span id="host-name">Palm</span>
          <span class="badge" id="ver-badge">v--</span>
          <span class="badge" id="os-badge">--</span>
        </div>
        <div class="brand-sub">
          <span class="badge" id="status-badge"><span class="dot"></span>连接中…</span>
          <span class="mono" id="addr-badge"></span>
        </div>
      </div>
    </div>
    <div class="top-actions">
      <button class="btn" id="btn-pause" type="button">暂停接收</button>
      <button class="btn hidden" id="btn-popout" type="button" title="在浏览器打开完整面板">↗</button>
      <button class="btn danger" id="btn-quit" type="button">退出服务</button>
    </div>
  </header>

  <div id="trust-banner" class="banner warn hidden">
    <div>
      <strong>未获取到系统输入注入权限</strong>
      <div class="muted" id="trust-msg"></div>
    </div>
  </div>

  <div id="pending-box"></div>

  <nav class="tabs" role="tablist">
    <button class="tab active" data-tab="main" type="button">控制面板</button>
    <button class="tab" data-tab="settings" type="button">偏好设置</button>
  </nav>

  <section id="panel-main" class="grid">
    <div class="col">
      <div class="card hidden" id="active-card">
        <h2>
          <span>当前控制设备</span>
          <span class="badge ok" id="active-rtt">-- ms</span>
        </h2>
        <div class="item">
          <div class="item-main">
            <div class="item-title" id="active-name"></div>
            <div class="item-sub" id="active-meta"></div>
          </div>
          <button class="btn danger sm" id="btn-disconnect" type="button">断开连接</button>
        </div>
      </div>

      <div class="card" id="qr-card">
        <h2>
          <span>连接新手机</span>
          <div class="row-nowrap">
            <div class="seg" id="qr-mode-seg" role="tablist">
              <button type="button" id="qr-mode-app" class="active">App 扫码</button>
              <button type="button" id="qr-mode-web">网页应急 (PWA)</button>
            </div>
            <button class="btn sm hidden" id="btn-toggle-qr" type="button">收起</button>
          </div>
        </h2>
        <div id="qr-body">
          <div class="muted" id="qr-desc">在同局域网打开 Palm App 自动发现本机，或扫码直接配对。</div>
          <div class="qr-wrap">
            <div class="qr-box" id="qr-box"><span class="muted">加载二维码…</span></div>
            <div class="row" style="width:100%">
              <select id="ip-select" aria-label="选择局域网网卡" style="flex:1"></select>
              <button class="btn sm" id="btn-copy-uri" type="button">复制链接</button>
              <button class="btn sm" id="btn-rotate-qr" type="button">刷新</button>
            </div>
            <div class="url-chip mono" id="qr-url-text"></div>
          </div>
        </div>
      </div>

      <div class="card">
        <h2>
          <span>已配对设备</span>
          <span class="badge" id="dev-count">0</span>
        </h2>
        <div class="list" id="devices-list"></div>
      </div>
    </div>

    <div class="col">
      <div class="card">
        <h2>
          <span>局域网文件互传</span>
          <div class="row-nowrap">
            <button class="btn sm" id="btn-open-dir" type="button">下载目录</button>
            <button class="btn sm" id="btn-clear-files" type="button">清理已完成</button>
          </div>
        </h2>
        <div class="dropzone" id="dropzone">
          <div style="font-weight:600;margin-bottom:4px">拖拽文件到此处发送到手机</div>
          <div class="muted" style="margin-bottom:10px">或点击下方按钮通过系统文件选择器推送（最大 2 GB 局域网直传）</div>
          <div class="row" style="justify-content:center">
            <button class="btn primary sm" id="btn-pick-files" type="button">系统选择文件…</button>
            <button class="btn sm" id="btn-browser-files" type="button">浏览上传…</button>
            <input type="file" id="browser-file-input" multiple class="hidden">
          </div>
          <div class="muted" id="upload-progress" style="margin-top:8px"></div>
        </div>
        <div class="list" id="transfers-list"></div>
      </div>
    </div>
  </section>

  <section id="panel-settings" class="grid hidden">
    <div class="col">
      <div class="card">
        <h2>通用与网络</h2>
        <div class="field">
          <label for="cfg-name">电脑名称（局域网发现名称）</label>
          <div class="row-nowrap">
            <input type="text" id="cfg-name" maxlength="40" placeholder="My PC">
            <button class="btn primary sm" id="btn-save-name" type="button">保存</button>
          </div>
        </div>
        <div class="field">
          <label for="cfg-port">监听端口（1024–65535，修改后需重启）</label>
          <div class="row-nowrap">
            <input type="number" id="cfg-port" min="1024" max="65535">
            <button class="btn sm" id="btn-save-port" type="button">保存</button>
          </div>
        </div>
        <div class="field">
          <label for="cfg-dir">文件保存目录</label>
          <div class="row-nowrap">
            <input type="text" id="cfg-dir" placeholder="留空使用系统默认下载目录">
            <button class="btn sm" id="btn-pick-dir" type="button">选择</button>
            <button class="btn sm" id="btn-save-dir" type="button">保存</button>
          </div>
        </div>
        <div class="switch-row">
          <div>
            <div style="font-weight:600">双向剪贴板同步</div>
            <div class="muted">允许已配对手机读取与写入电脑剪贴板</div>
          </div>
          <input type="checkbox" class="toggle" id="cfg-clip">
        </div>
      </div>

      <div class="card" id="sys-integration-card">
        <h2>系统集成</h2>
        <div class="switch-row">
          <div>
            <div style="font-weight:600">开机自动启动</div>
            <div class="muted" id="autostart-desc">登录系统后后台静默启动 Palm</div>
          </div>
          <input type="checkbox" class="toggle" id="cfg-autostart">
        </div>
        <div class="switch-row">
          <div>
            <div style="font-weight:600">文件管理器右键「发送到手机 (Palm)」</div>
            <div class="muted" id="share-desc">右键任意文件直接推送给已连接手机</div>
          </div>
          <input type="checkbox" class="toggle" id="cfg-share">
        </div>
      </div>
    </div>

    <div class="col">
      <div class="card">
        <h2>触控与三指手势</h2>
        <div class="switch-row" style="margin-bottom:12px">
          <div>
            <div style="font-weight:600">自然滚动</div>
            <div class="muted">内容跟随手指方向移动（与触控板一致）</div>
          </div>
          <input type="checkbox" class="toggle" id="cfg-natural">
        </div>
        <div class="g3-grid">
          <div class="field"><label for="cfg-g3-up">三指上滑</label><select id="cfg-g3-up"></select></div>
          <div class="field"><label for="cfg-g3-down">三指下滑</label><select id="cfg-g3-down"></select></div>
          <div class="field"><label for="cfg-g3-left">三指左滑</label><select id="cfg-g3-left"></select></div>
          <div class="field"><label for="cfg-g3-right">三指右滑</label><select id="cfg-g3-right"></select></div>
        </div>
      </div>

      <div class="card" id="update-card">
        <h2>软件更新</h2>
        <div class="field">
          <label for="cfg-channel">更新渠道</label>
          <select id="cfg-channel">
            <option value="stable">稳定版 (Stable)</option>
            <option value="beta">预览版 (Beta / Prerelease)</option>
          </select>
        </div>
        <div class="switch-row" style="margin-bottom:10px">
          <div>
            <div style="font-weight:600">启动时自动检查更新</div>
            <div class="muted">仅查询版本元数据，不会静默替换</div>
          </div>
          <input type="checkbox" class="toggle" id="cfg-auto-update">
        </div>
        <div class="field">
          <label for="cfg-update-src">自定义更新源 / GitHub 镜像前缀（可选）</label>
          <div class="row-nowrap">
            <input type="text" id="cfg-update-src" placeholder="例如 https://gh-proxy.com/ 或自定义 JSON 清单 URL">
            <button class="btn sm" id="btn-save-src" type="button">保存</button>
          </div>
        </div>
        <div class="row" style="margin-top:8px">
          <button class="btn primary sm" id="btn-check-update" type="button">立即检查更新</button>
          <button class="btn sm hidden" id="btn-apply-update" type="button">一键下载并更新重启</button>
        </div>
        <div id="update-result" class="muted" style="margin-top:10px"></div>
      </div>
    </div>
  </section>
</div>
<div class="toast" id="toast"></div>
<script>
const GESTURE_GROUPS = [
  { label: '窗口与应用', items: [
    ['mission_control', '调度中心'],
    ['app_expose', '应用窗口'],
    ['app_switcher', '交互式切应用'],
    ['app_prev', '上一个应用'],
    ['app_next', '下一个应用'],
  ]},
  { label: '桌面与浏览', items: [
    ['space_left', '左侧桌面'],
    ['space_right', '右侧桌面'],
    ['page_back', '页面后退'],
    ['page_forward', '页面前进'],
  ]},
  { label: '系统与效率', items: [
    ['look_up', '查询与预览'],
    ['show_desktop', '显示桌面'],
    ['screenshot', '区域截屏'],
    ['lock_screen', '锁定屏幕'],
    ['display_sleep', '关闭显示器'],
  ]},
];

const $ = (id) => document.getElementById(id);
const URL_PARAMS = new URLSearchParams(location.search);
const IS_POPOVER = URL_PARAMS.get('popover') === '1';
const INIT_THEME = URL_PARAMS.get('theme');
if (INIT_THEME === 'dark' || INIT_THEME === 'light') {
  document.documentElement.dataset.theme = INIT_THEME;
}
function postHost(msg) {
  try {
    if (window.chrome && window.chrome.webview && typeof window.chrome.webview.postMessage === 'function') {
      window.chrome.webview.postMessage(msg);
      return true;
    }
  } catch {}
  return false;
}
let lastPostedHeight = 0;
let resizeRaf = 0;
function reportPopoverHeight(force = false) {
  if (!IS_POPOVER) return;
  cancelAnimationFrame(resizeRaf);
  resizeRaf = requestAnimationFrame(() => {
    const wrap = document.querySelector('.wrap');
    if (!wrap) return;
    const h = Math.ceil(wrap.getBoundingClientRect().height);
    if (h >= 120 && (force || Math.abs(h - lastPostedHeight) >= 2)) {
      lastPostedHeight = h;
      postHost('resize:' + h);
    }
  });
}
function switchTab(tab) {
  document.querySelectorAll('.tab').forEach((b) => b.classList.toggle('active', b.dataset.tab === tab));
  $('panel-main').classList.toggle('hidden', tab !== 'main');
  $('panel-settings').classList.toggle('hidden', tab !== 'settings');
  reportPopoverHeight(true);
}
let qrExpanded = true;
let qrUserToggled = false;
function applyQrCollapse() {
  if (!IS_POPOVER) return;
  $('qr-body').classList.toggle('hidden', !qrExpanded);
  $('qr-mode-seg').classList.toggle('hidden', !qrExpanded);
  $('qr-card').classList.toggle('qr-collapsed', !qrExpanded);
  $('btn-toggle-qr').textContent = qrExpanded ? '收起' : '展开扫码';
  reportPopoverHeight();
}
if (IS_POPOVER) {
  document.body.classList.add('popover');
  $('btn-popout').classList.remove('hidden');
  $('btn-toggle-qr').classList.remove('hidden');
  $('btn-quit').textContent = '退出';
  $('btn-pick-files').textContent = '选择文件发送…';
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') postHost('close');
  });
  if (typeof ResizeObserver === 'function') {
    const ro = new ResizeObserver(() => reportPopoverHeight());
    ro.observe(document.querySelector('.wrap'));
  }
  if (window.chrome && window.chrome.webview && typeof window.chrome.webview.addEventListener === 'function') {
    window.chrome.webview.addEventListener('message', (ev) => {
      const msg = String(ev.data || '');
      if (msg === 'theme:dark') {
        document.documentElement.dataset.theme = 'dark';
      } else if (msg === 'theme:light') {
        document.documentElement.dataset.theme = 'light';
      } else if (msg === 'focus_pair') {
        switchTab('main');
        window.scrollTo(0, 0);
        reportPopoverHeight(true);
      } else if (msg === 'open_update') {
        switchTab('settings');
        setTimeout(() => {
          const card = $('update-card');
          if (card) card.scrollIntoView({ behavior: 'smooth', block: 'end' });
          $('btn-check-update').click();
        }, 60);
      } else if (msg === 'shown') {
        reportPopoverHeight(true);
      }
    });
  }
}
let snap = null;
let selectedIp = '';
let qrMode = 'app';
let lastQrKey = '';
let armedRevokeId = null;
let armedTimer = null;
let armedQuit = false;
let armedQuitTimer = null;
let armedUpdate = false;
let armedUpdateTimer = null;
let latestUpdateInfo = null;
let toastTimer = null;

function esc(s) {
  return String(s ?? '').replace(/[&<>"']/g, (c) => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
}

function showToast(msg) {
  const el = $('toast');
  el.textContent = msg;
  el.classList.add('show');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove('show'), 2600);
}

function fmtBytes(n) {
  if (!n || n < 1024) return (n || 0) + ' B';
  const units = ['KB','MB','GB'];
  let v = n / 1024, i = 0;
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  return v.toFixed(v >= 100 ? 0 : 1) + ' ' + units[i];
}

function fmtRelTime(sec) {
  if (!sec) return '未知';
  const d = Math.max(0, Math.floor(Date.now() / 1000) - sec);
  if (d < 60) return '刚刚';
  if (d < 3600) return Math.floor(d / 60) + ' 分钟前';
  if (d < 86400) return Math.floor(d / 3600) + ' 小时前';
  return Math.floor(d / 86400) + ' 天前';
}

function fmtCode(code) {
  return code && code.length === 6 ? code.slice(0, 3) + ' ' + code.slice(3) : (code || '');
}

async function api(path, opts = {}) {
  const res = await fetch(path, {
    credentials: 'same-origin',
    headers: opts.body && !(opts.body instanceof Blob) ? { 'Content-Type': 'application/json', ...(opts.headers || {}) } : (opts.headers || {}),
    ...opts,
  });
  const text = await res.text();
  let json = null;
  try { json = JSON.parse(text); } catch {}
  if (!res.ok) {
    throw new Error((json && json.error) || text || ('HTTP ' + res.status));
  }
  return json;
}

function populateGestureSelects() {
  for (const id of ['cfg-g3-up', 'cfg-g3-down', 'cfg-g3-left', 'cfg-g3-right']) {
    const sel = $(id);
    sel.innerHTML = '';
    for (const grp of GESTURE_GROUPS) {
      const og = document.createElement('optgroup');
      og.label = grp.label;
      for (const [val, label] of grp.items) {
        const opt = document.createElement('option');
        opt.value = val;
        opt.textContent = label;
        og.appendChild(opt);
      }
      sel.appendChild(og);
    }
    const noneOpt = document.createElement('option');
    noneOpt.value = 'none';
    noneOpt.textContent = '无动作';
    sel.appendChild(noneOpt);
  }
}

function currentQrUrl() {
  if (!snap) return '';
  if (qrMode === 'web') return snap.web_url || '';
  return snap.pair_uri || '';
}

async function refreshQrSvg(force = false) {
  if (!snap) return;
  const ip = selectedIp || (snap.lan_ips[0] ? snap.lan_ips[0].ip : '');
  const key = qrMode + '|' + ip + '|' + snap.pair_uri + '|' + snap.web_url;
  if (!force && key === lastQrKey) return;
  lastQrKey = key;
  $('qr-url-text').textContent = currentQrUrl();
  $('qr-desc').textContent = qrMode === 'web'
    ? (snap.has_web_pwa
        ? '手机浏览器直接扫码打开零安装 Web PWA 触控板（无需装 App，一次性令牌安全隔离在 # 片段中）。'
        : '当前二进制未内嵌 Web PWA 静态资源，请先构建 web/dist 后重新编译，或使用 App 扫码。')
    : '在同局域网打开 Palm App 自动发现本机，或用 App 扫描下方二维码配对。';
  try {
    const q = new URLSearchParams({ mode: qrMode });
    if (ip) q.set('ip', ip);
    const res = await fetch('/admin/qr.svg?' + q.toString(), { credentials: 'same-origin' });
    if (res.ok) {
      $('qr-box').innerHTML = await res.text();
    }
  } catch {}
}

function setInputIfIdle(id, val) {
  const el = $(id);
  if (document.activeElement !== el) el.value = val ?? '';
}

function render(s) {
  snap = s;
  $('host-name').textContent = s.server_name || 'Palm';
  $('ver-badge').textContent = 'v' + s.version;
  $('os-badge').textContent = s.os === 'windows' ? 'Windows' : s.os === 'linux' ? 'Linux' : 'macOS';

  const status = $('status-badge');
  if (!s.trusted) {
    status.className = 'badge err';
    status.innerHTML = '<span class="dot"></span>缺少输入权限';
  } else if (s.paused) {
    status.className = 'badge warn';
    status.innerHTML = '<span class="dot"></span>已暂停接收';
  } else if (s.pending_pairs && s.pending_pairs.length > 0) {
    status.className = 'badge accent';
    status.innerHTML = '<span class="dot"></span>等待审批配对';
  } else if (s.active) {
    status.className = 'badge ok';
    status.innerHTML = '<span class="dot"></span>已连接 · ' + esc(s.active.device_name) + (s.active.rtt_ms ? ' (' + s.active.rtt_ms + 'ms)' : '');
  } else {
    status.className = 'badge';
    status.innerHTML = '<span class="dot"></span>等待手机连接';
  }

  const primaryIp = selectedIp || (s.lan_ips[0] ? s.lan_ips[0].ip : '127.0.0.1');
  $('addr-badge').textContent = primaryIp + ':' + s.port;
  $('btn-pause').textContent = s.paused ? '恢复接收' : '暂停接收';

  const tb = $('trust-banner');
  if (!s.trusted) {
    tb.classList.remove('hidden');
    $('trust-msg').textContent = s.os === 'linux'
      ? 'Wayland 请执行 `sudo usermod -aG input $USER` 并重新登录以开放 /dev/uinput；X11 请确认 DISPLAY 环境变量可用。'
      : '请在系统设置中授予 Palm 辅助功能 / 输入控制权限。';
  } else {
    tb.classList.add('hidden');
  }

  // Pending pair approval cards
  const pb = $('pending-box');
  if (s.pending_pairs && s.pending_pairs.length > 0) {
    pb.innerHTML = s.pending_pairs.map((p) => `
      <div class="banner pair">
        <div>
          <div style="font-weight:650">新设备请求配对：「${esc(p.device_name)}」(${esc(p.platform || 'mobile')})</div>
          <div class="muted">请核对手机端显示的 6 位验证码（剩余 ${p.expires_in_secs}s）</div>
        </div>
        <div class="row-nowrap">
          <span class="pair-code mono">${esc(fmtCode(p.code))}</span>
          <button class="btn sm" data-reject="${esc(p.request_id)}" type="button">拒绝</button>
          <button class="btn primary sm" data-approve="${esc(p.request_id)}" type="button">允许连接</button>
        </div>
      </div>
    `).join('');
  } else {
    pb.innerHTML = '';
  }

  // Active session card
  if (s.active) {
    $('active-card').classList.remove('hidden');
    $('active-name').textContent = s.active.device_name;
    $('active-meta').textContent = (s.active.platform || 'mobile') + ' · 局域网实时连接';
    $('active-rtt').textContent = s.active.rtt_ms ? (s.active.rtt_ms + ' ms') : '在线';
  } else {
    $('active-card').classList.add('hidden');
  }

  // LAN IP picker
  const ipSel = $('ip-select');
  const ips = s.lan_ips || [];
  if (!selectedIp || !ips.some((x) => x.ip === selectedIp)) {
    selectedIp = ips[0] ? ips[0].ip : '';
  }
  const ipSig = ips.map((x) => x.ip + ':' + x.name).join(',');
  if (ipSel.dataset.sig !== ipSig) {
    ipSel.dataset.sig = ipSig;
    ipSel.innerHTML = ips.length
      ? ips.map((x) => `<option value="${esc(x.ip)}">${esc(x.ip)} (${esc(x.kind === 'vpn' ? 'VPN' : x.name)})</option>`).join('')
      : '<option value="127.0.0.1">127.0.0.1</option>';
  }
  if (selectedIp) ipSel.value = selectedIp;
  refreshQrSvg(false);

  // Paired devices
  const devs = s.devices || [];
  if (IS_POPOVER && !qrUserToggled) {
    qrExpanded = devs.length === 0;
    applyQrCollapse();
  }
  $('dev-count').textContent = String(devs.length);
  $('devices-list').innerHTML = devs.length ? devs.map((d) => {
    const armed = armedRevokeId === d.device_id;
    return `
      <div class="item">
        <div class="item-main">
          <div class="item-title">${esc(d.name)} ${d.connected ? '<span class="badge ok">已连接</span>' : ''}</div>
          <div class="item-sub">${esc(d.platform || 'mobile')} · 最近活跃 ${esc(fmtRelTime(d.last_seen_at))}</div>
        </div>
        <button class="btn danger sm ${armed ? 'solid' : ''}" data-revoke="${esc(d.device_id)}" type="button">
          ${armed ? '确认吊销' : '吊销'}
        </button>
      </div>`;
  }).join('') : '<div class="muted" style="padding:6px 2px">暂无已配对设备，使用手机扫码或局域网发现配对。</div>';

  // Transfers
  const tfs = s.transfers || [];
  const statusMap = { received: '已接收', pending: '待手机接收', downloading: '手机下载中', downloaded: '手机已接收', dismissed: '手机已忽略' };
  $('transfers-list').innerHTML = tfs.length ? tfs.map((t) => `
    <div class="item">
      <div class="item-main">
        <div class="item-title">${t.direction === 'incoming' ? '⬇' : '⬆'} ${esc(t.name)}</div>
        <div class="item-sub">${fmtBytes(t.size)} · ${esc(statusMap[t.status] || t.status)} · ${esc(t.device_name || '手机')}</div>
      </div>
      <div class="row-nowrap">
        <button class="btn sm" data-open-file="${esc(t.id)}" type="button">打开</button>
        <button class="btn sm" data-reveal-file="${esc(t.id)}" type="button">位置</button>
        <button class="btn danger sm" data-rm-file="${esc(t.id)}" type="button">×</button>
      </div>
    </div>
  `).join('') : '<div class="muted" style="padding:6px 2px">暂无文件传输记录。</div>';

  // Settings
  setInputIfIdle('cfg-name', s.server_name);
  setInputIfIdle('cfg-port', s.port);
  setInputIfIdle('cfg-dir', s.download_dir);
  setInputIfIdle('cfg-update-src', s.update_source);
  $('cfg-clip').checked = !!s.clipboard_enabled;
  $('cfg-natural').checked = !!(s.prefs && s.prefs.natural_scroll);
  if (s.prefs) {
    $('cfg-g3-up').value = s.prefs.g3_up || 'mission_control';
    $('cfg-g3-down').value = s.prefs.g3_down || 'app_expose';
    $('cfg-g3-left').value = s.prefs.g3_left || 'app_prev';
    $('cfg-g3-right').value = s.prefs.g3_right || 'app_next';
  }
  $('cfg-channel').value = s.update_channel || 'stable';
  $('cfg-auto-update').checked = !!s.auto_check_updates;
  $('cfg-autostart').checked = !!s.autostart;
  $('cfg-share').checked = !!s.share_installed;
  $('sys-integration-card').classList.toggle('hidden', s.os === 'macos');
  reportPopoverHeight();
}

async function patchConfig(patch, msg = '已保存设置') {
  try {
    const res = await api('/admin/config', { method: 'POST', body: JSON.stringify(patch) });
    showToast(res && res.restart_needed ? '端口已保存，重启 Palm 后生效' : msg);
  } catch (e) { showToast('保存失败: ' + e.message); }
}

async function uploadLocalFiles(fileList) {
  const files = Array.from(fileList || []);
  if (!files.length) return;
  const prog = $('upload-progress');
  let ok = 0;
  for (let i = 0; i < files.length; i++) {
    const f = files[i];
    prog.textContent = `正在准备发送 (${i + 1}/${files.length}): ${f.name} (${fmtBytes(f.size)})…`;
    try {
      await fetch('/admin/files/upload-local', {
        method: 'POST',
        credentials: 'same-origin',
        headers: {
          'X-Palm-Filename': encodeURIComponent(f.name),
          'X-Palm-Mime': f.type || 'application/octet-stream',
        },
        body: f,
      }).then(async (r) => { if (!r.ok) throw new Error(await r.text()); });
      ok++;
    } catch (e) {
      showToast(`发送 ${f.name} 失败: ${e.message}`);
    }
  }
  prog.textContent = '';
  if (ok > 0) showToast(`已推送 ${ok} 个文件到手机`);
}

// Tabs
document.querySelectorAll('.tab').forEach((btn) => {
  btn.addEventListener('click', () => switchTab(btn.dataset.tab));
});
$('btn-toggle-qr').addEventListener('click', () => {
  qrUserToggled = true;
  qrExpanded = !qrExpanded;
  applyQrCollapse();
  if (qrExpanded) refreshQrSvg(false);
});

// Top actions
$('btn-pause').addEventListener('click', async () => {
  if (!snap) return;
  await api('/admin/pause', { method: 'POST', body: JSON.stringify({ paused: !snap.paused }) });
});
$('btn-popout').addEventListener('click', () => {
  if (!postHost('open_browser')) {
    window.open('/', '_blank');
  }
});
$('btn-quit').addEventListener('click', async () => {
  if (IS_POPOVER) {
    if (!armedQuit) {
      armedQuit = true;
      $('btn-quit').textContent = '确认退出';
      $('btn-quit').classList.add('solid');
      clearTimeout(armedQuitTimer);
      armedQuitTimer = setTimeout(() => {
        armedQuit = false;
        $('btn-quit').textContent = '退出';
        $('btn-quit').classList.remove('solid');
      }, 3000);
      return;
    }
    armedQuit = false;
    clearTimeout(armedQuitTimer);
  } else if (!confirm('确定退出 Palm 服务端？手机触控连接将断开。')) {
    return;
  }
  try { await api('/admin/shutdown', { method: 'POST' }); showToast('Palm 正在退出…'); } catch {}
});
$('btn-disconnect').addEventListener('click', () => api('/admin/disconnect', { method: 'POST' }).catch((e) => showToast(e.message)));

// QR actions
$('qr-mode-app').addEventListener('click', () => {
  qrMode = 'app';
  $('qr-mode-app').classList.add('active');
  $('qr-mode-web').classList.remove('active');
  refreshQrSvg(true);
});
$('qr-mode-web').addEventListener('click', () => {
  qrMode = 'web';
  $('qr-mode-web').classList.add('active');
  $('qr-mode-app').classList.remove('active');
  refreshQrSvg(true);
});
$('ip-select').addEventListener('change', async (e) => {
  selectedIp = e.target.value;
  try {
    const s = await api('/admin/status?ip=' + encodeURIComponent(selectedIp));
    render(s);
    refreshQrSvg(true);
  } catch {}
});
$('btn-copy-uri').addEventListener('click', async () => {
  const txt = currentQrUrl();
  if (!txt) return;
  try {
    await navigator.clipboard.writeText(txt);
    showToast(qrMode === 'web' ? '已复制网页应急链接' : '已复制 App 配对链接');
  } catch {
    prompt('请复制下方链接：', txt);
  }
});
$('btn-rotate-qr').addEventListener('click', async () => {
  const q = selectedIp ? ('?ip=' + encodeURIComponent(selectedIp)) : '';
  await api('/admin/pair/rotate' + q, { method: 'POST' });
  const s = await api('/admin/status' + q);
  render(s);
  refreshQrSvg(true);
  showToast('已刷新一次性配对码');
});

// Delegated pair approval / revoke / file actions
document.body.addEventListener('click', async (e) => {
  const t = e.target.closest('button');
  if (!t) return;
  if (t.dataset.approve) {
    try { await api('/admin/pair/approve', { method: 'POST', body: JSON.stringify({ request_id: t.dataset.approve }) }); showToast('已允许设备配对'); } catch (err) { showToast(err.message); }
  } else if (t.dataset.reject) {
    try { await api('/admin/pair/reject', { method: 'POST', body: JSON.stringify({ request_id: t.dataset.reject }) }); showToast('已拒绝配对请求'); } catch (err) { showToast(err.message); }
  } else if (t.dataset.revoke) {
    const id = t.dataset.revoke;
    if (armedRevokeId !== id) {
      armedRevokeId = id;
      clearTimeout(armedTimer);
      armedTimer = setTimeout(() => { armedRevokeId = null; if (snap) render(snap); }, 3000);
      if (snap) render(snap);
      return;
    }
    armedRevokeId = null;
    try { await api('/admin/devices/' + encodeURIComponent(id) + '/revoke', { method: 'POST' }); showToast('已吊销该设备并断开会话'); } catch (err) { showToast(err.message); }
  } else if (t.dataset.openFile) {
    api('/admin/files/' + encodeURIComponent(t.dataset.openFile) + '/open', { method: 'POST' }).catch((err) => showToast(err.message));
  } else if (t.dataset.revealFile) {
    api('/admin/files/' + encodeURIComponent(t.dataset.revealFile) + '/reveal', { method: 'POST' }).catch((err) => showToast(err.message));
  } else if (t.dataset.rmFile) {
    api('/admin/files/' + encodeURIComponent(t.dataset.rmFile) + '/remove', { method: 'POST' }).catch((err) => showToast(err.message));
  }
});

// File picker + drag/drop
$('btn-open-dir').addEventListener('click', () => api('/admin/files/open-dir', { method: 'POST' }).catch((e) => showToast(e.message)));
$('btn-clear-files').addEventListener('click', () => api('/admin/files/clear', { method: 'POST' }).then(() => showToast('已清理完成记录')).catch((e) => showToast(e.message)));
$('btn-pick-files').addEventListener('click', async () => {
  try {
    const res = await api('/admin/files/pick', { method: 'POST' });
    if (res && res.count > 0) showToast(`已推送 ${res.count} 个文件到手机`);
  } catch (e) { showToast(e.message); }
});
let browserFileDialogOpen = false;
function endBrowserFileDialog() {
  if (!browserFileDialogOpen) return;
  browserFileDialogOpen = false;
  if (IS_POPOVER) postHost('dialog_end');
}
$('btn-browser-files').addEventListener('click', () => {
  if (IS_POPOVER && !browserFileDialogOpen) {
    browserFileDialogOpen = true;
    postHost('dialog_start');
    window.addEventListener('focus', () => setTimeout(endBrowserFileDialog, 250), { once: true });
  }
  $('browser-file-input').click();
});
$('browser-file-input').addEventListener('change', (e) => {
  endBrowserFileDialog();
  uploadLocalFiles(e.target.files);
  e.target.value = '';
});
$('browser-file-input').addEventListener('cancel', endBrowserFileDialog);
const dz = $('dropzone');
['dragenter', 'dragover'].forEach((ev) => dz.addEventListener(ev, (e) => { e.preventDefault(); dz.classList.add('over'); }));
['dragleave', 'drop'].forEach((ev) => dz.addEventListener(ev, (e) => { e.preventDefault(); dz.classList.remove('over'); }));
dz.addEventListener('drop', (e) => uploadLocalFiles(e.dataTransfer && e.dataTransfer.files));

// Settings actions
$('btn-save-name').addEventListener('click', () => patchConfig({ server_name: $('cfg-name').value }));
$('btn-save-port').addEventListener('click', () => {
  const p = Number($('cfg-port').value);
  if (!Number.isInteger(p) || p < 1024 || p > 65535) return showToast('端口需在 1024–65535 之间');
  patchConfig({ port: p });
});
$('btn-save-dir').addEventListener('click', () => patchConfig({ download_dir: $('cfg-dir').value }));
$('btn-pick-dir').addEventListener('click', async () => {
  try {
    const res = await api('/admin/config/pick-dir', { method: 'POST' });
    if (res && res.download_dir) showToast('已更新保存目录');
  } catch (e) { showToast(e.message); }
});
$('cfg-clip').addEventListener('change', (e) => patchConfig({ clipboard_enabled: e.target.checked }));
$('cfg-natural').addEventListener('change', (e) => patchConfig({ natural_scroll: e.target.checked }));
for (const [id, key] of [['cfg-g3-up','g3_up'],['cfg-g3-down','g3_down'],['cfg-g3-left','g3_left'],['cfg-g3-right','g3_right']]) {
  $(id).addEventListener('change', (e) => patchConfig({ [key]: e.target.value }));
}
$('cfg-channel').addEventListener('change', (e) => patchConfig({ update_channel: e.target.value }, '已切换更新渠道'));
$('cfg-auto-update').addEventListener('change', (e) => patchConfig({ auto_check_updates: e.target.checked }));
$('btn-save-src').addEventListener('click', () => patchConfig({ update_source: $('cfg-update-src').value }));
$('cfg-autostart').addEventListener('change', async (e) => {
  try {
    await api('/admin/system/autostart', { method: 'POST', body: JSON.stringify({ enabled: e.target.checked }) });
    showToast(e.target.checked ? '已开启开机自启动' : '已关闭开机自启动');
  } catch (err) {
    e.target.checked = !e.target.checked;
    showToast(err.message);
  }
});
$('cfg-share').addEventListener('change', async (e) => {
  try {
    const res = await api('/admin/system/share-entry', { method: 'POST', body: JSON.stringify({ enabled: e.target.checked }) });
    showToast((res && res.message) || (e.target.checked ? '已注册右键共享入口' : '已移除右键共享入口'));
  } catch (err) {
    e.target.checked = !e.target.checked;
    showToast(err.message);
  }
});

$('btn-check-update').addEventListener('click', async () => {
  const out = $('update-result');
  const applyBtn = $('btn-apply-update');
  out.textContent = '正在检查更新…';
  applyBtn.classList.add('hidden');
  latestUpdateInfo = null;
  try {
    const res = await api('/admin/update/check');
    if (res.status === 'update_available' && res.info) {
      latestUpdateInfo = res.info;
      out.innerHTML = `<div><strong>发现新版本 v${esc(res.info.version)}</strong>（当前 v${esc(res.current)}） · <a href="${esc(res.info.html_url)}" target="_blank" rel="noreferrer" style="color:var(--accent)">查看发布页</a></div>`
        + (res.info.notes ? `<div class="notes">${esc(res.info.notes)}</div>` : '');
      if (res.info.download_url && snap && snap.os !== 'macos') {
        applyBtn.classList.remove('hidden');
      }
    } else {
      out.textContent = `✅ 已是最新版本 v${res.current}（渠道最新 v${res.latest}）`;
    }
  } catch (e) {
    out.textContent = '❌ 检查更新失败: ' + e.message;
  }
});

$('btn-apply-update').addEventListener('click', async () => {
  const btn = $('btn-apply-update');
  if (IS_POPOVER) {
    if (!armedUpdate) {
      armedUpdate = true;
      btn.textContent = '再次点击确认更新重启';
      clearTimeout(armedUpdateTimer);
      armedUpdateTimer = setTimeout(() => {
        armedUpdate = false;
        btn.textContent = '一键下载并更新重启';
      }, 3500);
      return;
    }
    armedUpdate = false;
    clearTimeout(armedUpdateTimer);
  } else if (!confirm('将自动下载新版本、校验并替换当前程序后重启 Palm，确认继续？')) {
    return;
  }
  btn.disabled = true;
  btn.textContent = '正在下载并校验…';
  try {
    const res = await api('/admin/update/apply', { method: 'POST', body: JSON.stringify({}) });
    showToast((res && res.message) || '正在自动更新并重启…');
    $('update-result').textContent = (res && res.message) || '正在重启…';
  } catch (e) {
    showToast('更新失败: ' + e.message);
    btn.disabled = false;
    btn.textContent = '一键下载并更新重启';
  }
});

populateGestureSelects();

function connectSse() {
  const es = new EventSource('/admin/events');
  es.addEventListener('status', (ev) => {
    try { render(JSON.parse(ev.data)); } catch {}
  });
  es.onerror = () => {
    es.close();
    setTimeout(connectSse, 1500);
  };
}
api('/admin/status').then(render).catch(() => {});
connectSse();
</script>
</body>
</html>
"##;
