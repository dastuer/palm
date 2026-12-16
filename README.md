# Palm v2

> **P**hone-**A**s-**L**aptop-**M**ouse —— 把手机变成接近 Magic Trackpad 手感的无线触控板与桌面快捷遥控器。

Palm v2 从底层协议、安全模型、输入注入引擎到桌面/移动端交互全面重写，现已打通 **macOS / Windows / Linux 桌面服务端** 与 **Android / iOS / Web PWA v2** 全端协议 v2 闭环。

## 核心特性

### 触控板手感（对齐 MacBook）
- **Q4 亚像素定点协议（1/16 px 精度）+ 认证 UDP 零队头阻塞快通道**：局域网指针移动自动走认证 UDP 累积坐标通道（Wi-Fi 偶发丢包自动无损恢复、彻底告别 TCP HoL 微卡顿，UDP 不通时自动无感回落 WS），配合服务端 `MovePacer` 丝滑跟手
- **完整多点手势**：
  - 单指轻点左键、原生双击/三击（服务端维护 `clickState`）
  - 可选长按拖拽 + 可选紧凑底部左右键条（多指同时按住拖拽）
  - 双指平滑滚动（携带原生 `CGScrollPhase` / `CGMomentumScrollPhase`、主轴防抖、**触屏瞬间刹停惯性**）、双指轻点右键、双指捏合缩放
  - 三指上下左右手势（调度中心 / App Exposé / 切换桌面 / 截屏 / 锁屏可配）
- **修饰键与鼠标联动**：点亮 `⌘ ⌥ ⌃ ⇧` 后直接触控点击/滚动，支持 `⌘+点击`、`⇧+点击`、`⌥+拖拽`
- **沉浸体验**：85%+ 哑光触控画布、深浅双色主题、分层震动触觉、连接常亮防息屏、支持横屏宽幅模式

### 输入法与桌面遥控
- **拥抱手机原生输入法**：完整支持中文拼音/双拼/语音听写/滑行输入；系统键盘上方贴合专业辅助栏（`Esc / Tab / ⌘⌥⌃⇧ / 方向键 / 退格连发`）+ 可见输入条（支持 **直出** 与 **草稿整发** 双模式，告别盲打）
- **快捷遥控与实时媒体同步**：常用快捷键 2×4 大卡片、原生 macOS 媒体与亮度控制（真正触发系统音量/亮度/播放控制）、**实时同步电脑播放/暂停态、系统音量/静音与当前曲目**（CoreAudio HAL + MusicFreeDesktop 桥接）、F1–F12、**手机 ↔ 电脑双向剪贴板同步**

### 零配置发现与默认安全
- **局域网自动发现（mDNS `_palm._tcp`）**：打开手机 App 即见附近 Mac，IP 变化自动跟随；点击电脑后在 Mac 菜单栏弹出 **AirDrop 风格 6 位码审批卡片**，点「允许」即配对
- **扫码配对**：支持 `palm://pair?...` 一次性 Token 二维码
- **安全边界隔离**：移除默认开放裸连；凭证落盘仅存 SHA-256 哈希；所有管理接口（换码、审批、吊销、改配置）仅绑定本机 `0600` Unix Domain Socket，局域网端口零管理面暴露；吊销设备立即断流并释放全部按键；同一设备闪断重连自动无缝接管（不再自锁 `busy`）

### 原生 macOS 伴侣与 Windows / Linux 本地控制台
- **macOS**：纯原生 SwiftUI `MenuBarExtra` 毛玻璃下拉卡片、自适应菜单栏图标、实时 SSE 状态刷新、App / 网页应急双二维码切换、访达共享扩展、开机自启与一键更新重启
- **Windows / Linux**：内置 **仅监听 `127.0.0.1` + 256-bit 随机令牌** 的本地图形控制面板（SSE 实时状态、App / 网页应急双二维码、6 位码审批、设备吊销、拖拽/原生选择器文件互传、分组三指手势设置、开机自启、文件管理器右键共享与一键自动更新重启）；Windows 额外内置 **纯 Win32 系统托盘 + 原生 Edge WebView2 圆角浮窗**（无黑框、双击即开、自适应高度与系统深浅色、虚拟/VPN 网卡自动过滤、原生 Explorer 文件/目录选择器、气泡通知与托盘一键以管理员身份重启），Linux 支持 `notify-send` 桌面通知

### Web PWA v2（零安装应急版）
- 直接内嵌打包进各平台 `palm-server` 二进制，无需额外安装 App，手机浏览器扫描桌面端「网页应急」二维码即可打开接近原生手感的触控板、可视 IME、快捷遥控、剪贴板与双向文件互传（一次性配对令牌安全隔离在 `#t=` URL 片段中，打开即从地址栏清除）

---

## 项目结构

```text
palm/
├── crates/
│   ├── palm-protocol/     # 协议 v2：Q4 二进制帧 + 强类型控制消息 + 黄金向量测试
│   ├── palm-input/        # 跨平台原生输入/媒体/亮度/剪贴板后端（macOS CGEvent / Windows SendInput+CoreAudio / Linux Wayland uinput+X11）
│   └── palm-server/       # 核心守护进程：WS v2 / UDP 快通道 / 安全配对 / UDS & 127.0.0.1 本地控制台 / Windows 托盘 / 内嵌 Web PWA
├── apps/
│   ├── macos/             # 原生 SwiftUI macOS 菜单栏伴侣 App + 访达共享扩展
│   └── android/           # 原生 Jetpack Compose Android 客户端
├── clients/
│   └── ios/               # 原生 SwiftUI + UIKit 高频触控 iOS 客户端 v2（XcodeGen）
├── web/                   # 零依赖 TypeScript + Vite Web PWA v2（零安装应急版，自动内嵌至 palm-server）
├── spec/
│   ├── protocol-v2.md     # 协议 v2 规范
│   └── gesture-vectors.json # 跨端手势与编码黄金测试集
└── scripts/
    ├── build-macos.sh     # 自动构建 Web PWA + Rust + SwiftUI + 签名 dist/Palm.app
    └── build-servers.sh   # 自动构建 Web PWA 并交叉编译打包 Windows x86_64 与 Linux x86_64/aarch64 独立服务端
```

---

## 快速构建与运行

### 1. macOS 桌面端

```bash
# 运行 Rust 全量单元测试与 WS v2 端到端集成测试
cargo test --workspace

# 一键构建并签名 dist/Palm.app（内嵌 palm-server）
./scripts/build-macos.sh

# 启动（图标常驻屏幕右上角菜单栏）
open dist/Palm.app
```

首次使用请点击菜单栏 Palm → **「打开辅助功能设置」** 勾选 Palm，授权后自动生效，无需重启。

命令行调试模式：

```bash
cargo run --release -p palm-server
```

### 2. Windows / Linux 桌面端

直接从 [GitHub Releases](https://github.com/dastuer/palm/releases) 下载对应压缩包解压运行，或使用脚本交叉构建：

```bash
# 交叉编译 Windows x86_64 + Linux x86_64/aarch64 静态服务端到 dist/
./scripts/build-servers.sh
```

- **Windows**：解压双击运行 `palm-server.exe`（无控制台黑框、自动弹出原生 WebView2 圆角托盘浮窗，常驻系统托盘；开机自启时静默后台启动；自动过滤虚拟/VPN 网卡、支持右键菜单「发送到手机 (Palm)」、原生 Explorer 文件/目录选择器、Core Audio 音量/播放实时同步、DDC/CI + WMI 亮度调节、一键自更新重启与托盘右键「以管理员身份重启」；调试需要终端交互可加 `--terminal`）。
- **Linux**：解压运行 `./palm-server`（Wayland 会话优先走 `/dev/uinput` 需加入 `input` 组，X11 会话走纯 Rust XTEST；支持本地图形控制面板、`notify-send` 通知、PipeWire/PulseAudio/`playerctl` 媒体同步、`brightnessctl` 亮度控制、XDG 自启动、Dolphin/Nautilus 右键发送与一键自更新重启）。
- 终端支持 `console`（打开图形控制面板）、`y`/`n`（审批配对）、`qr`/`web`（App / 网页应急二维码）、`send <文件路径>`、`status`、`devices`、`revoke`、`pause`/`resume`、`autostart on|off`、`share on|off`、`update`/`upgrade`、`channel stable|beta` 指令；亦支持 `--open-console` / `--send` / `--install-share` / `--autostart on|off` / `--check-update` / `--apply-update` 参数。

### 3. Android 手机端

用 Android Studio 打开 `apps/android`，或命令行构建：

```bash
cd apps/android
./gradlew testDebugUnitTest assembleRelease
# 产物：apps/android/app/build/outputs/apk/release/app-release.apk
```

### 4. iOS 客户端 v2

在 macOS 上使用 Xcode 15+ 与 XcodeGen 生成工程并运行：

```bash
cd clients/ios
xcodegen generate
open Palm.xcodeproj
```

支持协议 v2 Q4 高频触控画布、Bonjour (`_palm._tcp`) 自动发现、认证 UDP 快通道、CoreHaptics、Keychain 凭证保存、可视 IME、快捷遥控/实时媒体同步、剪贴板与双向文件互传（保存至「文件」App 的 `Palm` 目录）。

### 5. Web PWA v2（零安装应急版）

`palm-server` 构建时会自动内嵌 `web/dist/`；手机浏览器直接扫描电脑端「网页应急」二维码即可免安装使用。本地开发调试：

```bash
cd web
npm install
npm test
npm run dev   # 代理 /ws 与 /api 至 127.0.0.1:8787
```

---

## 路线图

- [x] **v2 核心引擎**：协议 v2、跨平台原生输入/媒体/亮度/多屏/剪贴板后端、安全与本地管理面隔离
- [x] **macOS 桌面端**：原生 SwiftUI 菜单栏伴侣、访达共享扩展、App / Web 双二维码与一键更新重启
- [x] **Windows / Linux 桌面端**：本地图形控制面板（SSE）、Windows 原生托盘与气泡通知、Linux 桌面通知、跨平台自启动 / 右键文件发送 / 一键自更新重启
- [x] **Android 客户端**：Jetpack Compose、mDNS 自动发现、UDP 快通道、直操交互式切应用、原生键盘辅助条、遥控与双向文件互传
- [x] **iOS 客户端 v2**：SwiftUI + 高频 UIKit 触控画布、Bonjour 自动发现、UDP 快通道、CoreHaptics 与双向文件互传
- [x] **Web PWA v2**：零安装扫码应急版，完整复用协议 v2 与双色设计体系，内嵌至服务端开箱即用
