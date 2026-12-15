# Palm iOS 客户端 (v2.2.3)

原生 SwiftUI + UIKit iOS 客户端（零第三方依赖，最低支持 iOS 16.0），完整对接 **Palm Protocol v2**（Binary Q4 指针帧 + UDP Fast-Path + JSON 控制帧 + HTTP 流式双向文件互传）。

## 已实现功能

- **低延迟触控板与手势引擎**：
  - 逻辑点 (`pt`) 归一化 + Smoothstep 加速曲线（`35..1100 pt/s` -> `0.90x..4.20x`）+ 1/16 px Q4 子像素累加
  - 死区点击防漂移、零延迟单击/双击/三击、MacBook 同款轻点两下拖移（Tap-and-Drag）、可调长按拖拽
  - 双指滚动（完整 `ScrollPhase 0..7`、软主轴防漂移、120Hz 惯性滚动、触屏立即取消惯性）、双指轻点右键、双指捏合缩放
  - 三指轻点（查询与预览 / 中键点击 / 交互式切应用 / 关闭）与三指四向手势（与电脑端同步配置）
  - 交互式应用切换（三指左右横划瞬时切换，以及常驻内联单指滑动切换 / 单指轻点确认 / 双指轻点取消）
  - CoreHaptics 精细触觉反馈（无硬件时自动降级为 `UIImpactFeedbackGenerator`）
- **连接、发现与安全配对**：
  - 原生 Bonjour (`_palm._tcp.`) 局域网自动发现（DHCP 变更自动刷新已保存主机 IP）
  - Keychain 安全存储配对凭证 (`io.palm.client.cred`)，明文配置仅存 `UserDefaults`
  - 支持扫描电脑端配对二维码、`palm://pair?...` Deep Link、局域网 6 位验证码确认与手动地址输入
  - 经过 `UDP_PING`/`UDP_PONG` 校验的 `Network.framework` UDP 零队头阻塞指针快通道（不可达时无缝回退 WebSocket TCP）
- **输入法、遥控与文件互传**：
  - 贴合系统键盘的原生 IME 输入栏（`Esc`/`Tab`/粘贴/`⌘ ⌥ ⌃ ⇧` 三态修饰键/方向键/长按连发退格 + `直出`/`草稿` 双模式）
  - 竖屏与横屏自适应布局（横屏提供 52pt 侧边快捷栏 + 底部左键/单指手势轨/右键栏 + 浮动修饰键抽屉）
  - 遥控与快捷面板（OS 自适应 2×4 快捷键、媒体播放状态与音量/亮度/息屏/唤醒、剪贴板文本/图片/网页链接互通、可折叠 F1–F12 与导航键）
  - 局域网双向 HTTP 流式文件互传（支持文件 App 与相册多选上传；下载保存至 `Documents/Palm`，已在 `Info.plist` 开启「文件」App 可见与共享）

> 说明：iOS 客户端不包含系统级实体音量键劫持或 Share Extension；音量控制可通过遥控面板操作，文件与剪贴板传输均在 App 内完成。

## 生成工程与构建

需要安装 [XcodeGen](https://github.com/yonaskolb/XcodeGen)（`brew install xcodegen`）和 Xcode：

```bash
cd clients/ios
xcodegen generate
open Palm.xcodeproj
```

- **真机调试**：在 Xcode 中选中 `Palm` Target → Signing & Capabilities → 勾选 *Automatically manage signing*，选择你的 Apple ID Team 即可真机运行。
- **命令行无签名模拟器编译验证**：

```bash
cd clients/ios
xcodegen generate
xcodebuild -project Palm.xcodeproj -scheme Palm -sdk iphonesimulator \
  -destination 'generic/platform=iOS Simulator' CODE_SIGNING_ALLOWED=NO build
```

## 运行核心单元测试

核心协议编码与手势状态机 (`Sources/Core/ProtocolV2.swift`、`Sources/Core/GestureEngine.swift`) 不依赖 UIKit：

- 在安装了 iOS Simulator Runtime 的机器上，可直接在 Xcode 中运行 `PalmTests`（`Cmd+U`）或执行 `xcodebuild test`。
- 若本机未下载 iOS Simulator Runtime，也可以直接用 macOS `swiftc` 链接 `ProtocolV2.swift` 与 `GestureEngine.swift` 验证全部 `spec/gesture-vectors.json` 黄金测试向量。
