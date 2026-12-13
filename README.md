# Palm v2

> **P**hone-**A**s-**L**aptop-**M**ouse —— 把手机变成接近 Magic Trackpad 手感的无线触控板与桌面快捷遥控器。

Palm v2 从底层协议、安全模型、输入注入引擎到桌面/移动端交互全面重写，当前优先完成 **macOS + Android** 生产级闭环（iOS 与 Web PWA v2 随后按同一协议与设计体系同步）。

## 核心特性

### 触控板手感（对齐 MacBook）
- **Q4 亚像素定点协议（1/16 px 精度）+ 认证 UDP 零队头阻塞快通道**：局域网指针移动自动走认证 UDP 累积坐标通道（Wi-Fi 偶发丢包自动无损恢复、彻底告别 TCP HoL 微卡顿，UDP 不通时自动无感回落 WS），配合服务端 `MovePacer` 丝滑跟手
- **完整多点手势**：
  - 单指轻点左键、原生双击/三击（服务端维护 `clickState`）
  - **轻点两下按住拖拽（Tap-and-Drag）** + 可选长按拖拽 + 可选紧凑底部左右键条（多指同时按住拖拽）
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

### 原生 macOS 菜单栏伴侣
- 纯原生 SwiftUI `MenuBarExtra` 毛玻璃下拉卡片（告别全屏黑框网页）、自适应单色菜单栏图标、实时 SSE 状态刷新、一键权限引导、开机自启

---

## 项目结构

```text
palm/
├── crates/
│   ├── palm-protocol/     # 协议 v2：Q4 二进制帧 + 强类型控制消息 + 黄金向量测试
│   ├── palm-input/        # 跨平台原生输入与剪贴板后端（macOS CGEvent / Windows SendInput / Linux X11+uinput）
│   └── palm-server/       # 核心守护进程：WS v2 / 安全配对 / UDS 0600 管理面 / 真实网卡枚举 / mDNS
├── apps/
│   ├── macos/             # 原生 SwiftUI macOS 菜单栏伴侣 App
│   └── android/           # 原生 Jetpack Compose Android 客户端
├── spec/
│   ├── protocol-v2.md     # 协议 v2 规范
│   └── gesture-vectors.json # 跨端手势与编码黄金测试集
└── scripts/
    ├── build-macos.sh     # 一键构建 Rust + SwiftUI + 签名 dist/Palm.app
    └── build-servers.sh   # 交叉编译打包 Windows x86_64 与 Linux x86_64/aarch64 独立服务端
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

- **Windows**：解压运行 `palm-server.exe`（控制管理员权限窗口时请右键「以管理员身份运行」；首次运行在防火墙弹窗中允许专用网络访问）。
- **Linux**：解压运行 `./palm-server`（X11 桌面自动走 XTEST；Wayland 桌面自动走 `/dev/uinput`，需具备 `input` 组权限；剪贴板同步依赖 `wl-clipboard` / `xclip` / `xsel`）。
- 启动后可直接扫描终端二维码配对，或在手机 App 点击「附近电脑」后在电脑终端按 `y` 回车同意（支持 `y` / `n` / `qr` / `update` / `channel stable|beta` 指令，亦支持 `--check-update` / `--channel` / `--update-source` 参数）。
- **更新渠道与检查更新**：macOS 偏好设置、Android 设置页及 Windows/Linux 服务端均支持切换 **稳定版（Stable）** / **预览版（Beta）** 渠道、自定义镜像/清单源，以及一键检查与下载更新。

### 3. Android 手机端

用 Android Studio 打开 `apps/android`，或命令行构建：

```bash
cd apps/android
./gradlew testDebugUnitTest assembleRelease
# 产物：apps/android/app/build/outputs/apk/release/app-release.apk
```

安装后确保手机与 Mac 在同一 Wi-Fi：
1. 打开手机 Palm App，在「附近电脑」中点击你的 Mac（或点「扫码配对」扫描菜单栏二维码）；
2. 在 Mac 菜单栏弹出的配对确认卡片中核对 6 位码并点击 **「允许连接」**，之后自动秒连。

---

## 路线图

- [x] **v2 核心引擎**：协议 v2、macOS 生产级输入/媒体/多屏/剪贴板后端、安全与 UDS 管理面隔离
- [x] **macOS 桌面端**：原生 SwiftUI 菜单栏伴侣与打包脚本
- [x] **Android 客户端**：Jetpack Compose、mDNS 自动发现、新版触控引擎、原生键盘辅助条、遥控与剪贴板
- [ ] **iOS 客户端 v2**：SwiftUI + Bonjour 自动发现 + CoreHaptics（复用 `spec/protocol-v2.md`）
- [ ] **Web PWA v2**：极简扫码应急版（复用协议 v2 与设计 Token）
- [x] **Windows / Linux 后端适配**：Windows `SendInput` + 原生剪贴板、Linux X11(XTEST) / Wayland(`uinput`)、跨平台虚拟桌面手势与终端交互配对
