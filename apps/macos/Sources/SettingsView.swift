import SwiftUI

struct SettingsView: View {
    @ObservedObject var model: ServerModel

    @State private var serverName: String = ""
    @State private var portText: String = "8787"
    @State private var clipboardEnabled: Bool = true
    @State private var downloadDir: String = ""
    @State private var naturalScroll: Bool = true
    @State private var g3Up: String = "mission_control"
    @State private var g3Down: String = "app_expose"
    @State private var g3Left: String = "space_left"
    @State private var g3Right: String = "space_right"
    @State private var g4Up: String = "mission_control"
    @State private var g4Down: String = "app_expose"
    @State private var g4Left: String = "space_left"
    @State private var g4Right: String = "space_right"
    @State private var updateChannel: UpdateChannel = .stable
    @State private var autoCheckUpdates: Bool = true
    @State private var updateSource: String = ""
    @State private var savedHint: String?
    @State private var loaded = false

    private let gestureOptions: [(id: String, label: String)] = [
        ("mission_control", "调度中心"),
        ("app_expose", "应用窗口 (Exposé)"),
        ("space_left", "切换到左侧桌面"),
        ("space_right", "切换到右侧桌面"),
        ("show_desktop", "显示桌面"),
        ("screenshot", "区域截屏"),
        ("lock_screen", "锁定屏幕"),
        ("display_sleep", "关闭显示器"),
        ("none", "无动作"),
    ]

    var body: some View {
        Form {
            Section("系统权限") {
                HStack(spacing: 10) {
                    let trusted = model.snapshot?.trusted ?? false
                    Image(systemName: trusted ? "checkmark.shield.fill" : "exclamationmark.triangle.fill")
                        .foregroundStyle(trusted ? .green : .orange)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(trusted ? "辅助功能已授权" : "缺少辅助功能权限")
                            .font(.system(size: 13, weight: .medium))
                        Text(trusted ? "Palm 可以正常控制光标、滚动与键盘输入" : "授权后自动生效，无需重启 Palm")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button(trusted ? "查看设置" : "去授权") {
                        model.openAccessibilitySettings()
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(trusted ? .accentColor : .orange)
                    .controlSize(.small)
                }

                HStack {
                    Text("无法在列表中找到 Palm？")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("在访达中定位 Palm.app") {
                        model.revealAppInFinder()
                    }
                    .controlSize(.small)
                }
            }

            Section("电脑与网络") {
                TextField("设备名称", text: $serverName)
                TextField("服务端口", text: $portText)
                Toggle("开机自动启动", isOn: Binding(
                    get: { model.launchAtLogin },
                    set: { model.setLaunchAtLogin($0) }
                ))
                Toggle("允许手机与电脑同步剪贴板", isOn: $clipboardEnabled)

                HStack(spacing: 8) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("文件接收目录")
                            .font(.system(size: 13))
                        Text(displayDownloadDir)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    Spacer()
                    Button("更改…") {
                        model.chooseDownloadDir { chosen in
                            downloadDir = chosen
                        }
                    }
                    .controlSize(.small)
                    if !downloadDir.isEmpty {
                        Button("恢复默认") {
                            downloadDir = ""
                        }
                        .controlSize(.small)
                    }
                }
            }

            Section("触控与多指手势") {
                Toggle("自然滚动（内容跟随手指方向）", isOn: $naturalScroll)
                gesturePicker("三指上滑", selection: $g3Up)
                gesturePicker("三指下滑", selection: $g3Down)
                gesturePicker("三指左滑", selection: $g3Left)
                gesturePicker("三指右滑", selection: $g3Right)
                gesturePicker("四指上滑", selection: $g4Up)
                gesturePicker("四指下滑", selection: $g4Down)
                gesturePicker("四指左滑", selection: $g4Left)
                gesturePicker("四指右滑", selection: $g4Right)
            }

            Section("软件更新") {
                Picker("更新渠道", selection: $updateChannel) {
                    ForEach(UpdateChannel.allCases) { ch in
                        Text(ch.label).tag(ch)
                    }
                }
                .pickerStyle(.segmented)
                .onChange(of: updateChannel) { next in
                    if loaded {
                        model.updateChannelSettings(
                            channel: next,
                            autoCheck: autoCheckUpdates,
                            source: updateSource
                        )
                    }
                }

                Text(updateChannel.description)
                    .font(.caption)
                    .foregroundStyle(.secondary)

                Toggle("自动检查并下载更新", isOn: $autoCheckUpdates)
                    .onChange(of: autoCheckUpdates) { next in
                        if loaded {
                            model.updateChannelSettings(
                                channel: updateChannel,
                                autoCheck: next,
                                source: updateSource
                            )
                        }
                    }

                Text("发现新版本后自动在后台下载并校验，完成后提示安装并重启")
                    .font(.caption)
                    .foregroundStyle(.secondary)

                TextField(
                    "自定义更新源",
                    text: $updateSource,
                    prompt: Text("留空用 GitHub 官方（支持镜像前缀或清单 JSON）")
                )

                updateStatusRow
            }

            Section {
                HStack {
                    if let hint = savedHint {
                        Text(hint)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    } else if let snap = model.snapshot {
                        Text("Palm v\(snap.version) · Protocol v\(snap.protocolVersion)")
                            .font(.caption)
                            .foregroundStyle(.tertiary)
                    }
                    Spacer()
                    Button("保存设置") {
                        save()
                    }
                    .buttonStyle(.borderedProminent)
                }
            }
        }
        .formStyle(.grouped)
        .frame(minWidth: 460, minHeight: 540)
        .onAppear { syncFromSnapshot() }
        .onChange(of: model.snapshot) { _ in
            if !loaded { syncFromSnapshot() }
        }
    }

    @ViewBuilder
    private var updateStatusRow: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 2) {
                    Text("当前版本 v\(model.currentVersion)")
                        .font(.system(size: 13, weight: .medium))
                    Text(updateSummaryText)
                        .font(.caption)
                        .foregroundStyle(updateSummaryColor)
                        .fixedSize(horizontal: false, vertical: true)
                }
                Spacer()
                if case .checking = model.updater.state {
                    ProgressView()
                        .controlSize(.small)
                } else if case .preparing = model.updater.state {
                    ProgressView()
                        .controlSize(.small)
                } else if case .installing = model.updater.state {
                    ProgressView()
                        .controlSize(.small)
                } else {
                    Button("检查更新") {
                        model.updateChannelSettings(
                            channel: updateChannel,
                            autoCheck: autoCheckUpdates,
                            source: updateSource
                        )
                        model.checkForUpdates(manual: true)
                    }
                    .controlSize(.small)
                }
            }

            switch model.updater.state {
            case .available(let info):
                releaseDetailCard(info: info, state: model.updater.state)
            case .downloading(let info, _):
                releaseDetailCard(info: info, state: model.updater.state)
            case .preparing(let info):
                releaseDetailCard(info: info, state: model.updater.state)
            case .readyToInstall(let info, _, _, _, _):
                releaseDetailCard(info: info, state: model.updater.state)
            case .installing(let info):
                releaseDetailCard(info: info, state: model.updater.state)
            default:
                EmptyView()
            }
        }
        .padding(.vertical, 2)
    }

    private var updateSummaryText: String {
        switch model.updater.state {
        case .idle:
            return "渠道：\(updateChannel.label) · 源：\(updateSource.trimmingCharacters(in: .whitespaces).isEmpty ? "GitHub 官方" : "自定义")"
        case .checking:
            return "正在检查 \(updateChannel.label) 渠道更新…"
        case .upToDate(let latest, _):
            if latest == model.currentVersion {
                return "已是最新版本（\(updateChannel.label)渠道）"
            }
            return "已是最新（\(updateChannel.label)渠道最新 v\(latest)）"
        case .available(let info):
            return "发现新版本 v\(info.version)\(info.prerelease ? "（预览版）" : "")"
        case .downloading(let info, let progress):
            return "正在后台下载 v\(info.version)（\(Int(progress * 100))%）"
        case .preparing(let info):
            return "正在解压并校验 v\(info.version) 安装包…"
        case .readyToInstall(let info, _, _, let canSelfInstall, _):
            return canSelfInstall
                ? "v\(info.version) 已下载并校验完成，可立即安装并重启"
                : "v\(info.version) 安装包已下载完成"
        case .installing(let info):
            return "正在安装 v\(info.version) 并重启 Palm…"
        case .failed(let msg):
            return msg
        }
    }

    private var updateSummaryColor: Color {
        switch model.updater.state {
        case .available, .downloading, .preparing: return .blue
        case .readyToInstall, .installing, .upToDate: return .green
        case .failed: return .red
        default: return .secondary
        }
    }

    private func releaseDetailCard(info: ReleaseInfo, state: UpdateState) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text("Palm v\(info.version)")
                    .font(.system(size: 12.5, weight: .semibold))
                if info.prerelease {
                    Text("预览版")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.blue)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1)
                        .background(Color.blue.opacity(0.14), in: Capsule())
                }
                Spacer()
                if let size = info.assetSize, size > 0 {
                    Text(ByteCountFormatter.string(fromByteCount: size, countStyle: .file))
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }

            if !info.notes.isEmpty {
                ScrollView(.vertical) {
                    Text(info.notes)
                        .font(.system(size: 11.5))
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .textSelection(.enabled)
                }
                .frame(maxHeight: 96)
                .padding(8)
                .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }

            switch state {
            case .downloading(_, let progress):
                HStack(spacing: 8) {
                    ProgressView(value: progress)
                    Button("取消") {
                        model.updater.cancelDownload()
                    }
                    .controlSize(.small)
                }

            case .preparing:
                HStack(spacing: 8) {
                    ProgressView()
                        .controlSize(.small)
                    Text("正在解压并验证代码签名…")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }

            case .readyToInstall(_, _, let archiveURL, let canSelfInstall, let hint):
                if !canSelfInstall, let hint, !hint.isEmpty {
                    Text(hint)
                        .font(.caption)
                        .foregroundStyle(.orange)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack(spacing: 8) {
                    if canSelfInstall {
                        Button("立即安装并重启") {
                            model.installReadyUpdate()
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                    } else {
                        Button("打开安装包") {
                            model.updater.openDownloadedFile(archiveURL)
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                    }

                    Button("在访达中显示") {
                        model.updater.revealDownloadedFile(archiveURL)
                    }
                    .controlSize(.small)

                    Spacer()

                    Button("发布页") {
                        model.updater.openReleasePage(info)
                    }
                    .buttonStyle(.link)
                    .controlSize(.small)
                }

            case .installing:
                HStack(spacing: 8) {
                    ProgressView()
                        .controlSize(.small)
                    Text("正在替换应用并重新启动，请稍候…")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }

            default:
                HStack(spacing: 8) {
                    if info.downloadURL != nil {
                        Button("下载更新") {
                            model.downloadUpdate(info)
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                    }
                    Button("打开发布页") {
                        model.updater.openReleasePage(info)
                    }
                    .controlSize(.small)
                }
            }
        }
        .padding(10)
        .background(Color.blue.opacity(0.06), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    private func gesturePicker(_ title: String, selection: Binding<String>) -> some View {
        Picker(title, selection: selection) {
            ForEach(gestureOptions, id: \.id) { opt in
                Text(opt.label).tag(opt.id)
            }
        }
    }

    private var displayDownloadDir: String {
        let raw = downloadDir.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolved = raw.isEmpty ? (model.snapshot?.download_dir ?? "~/Downloads") : raw
        let home = NSHomeDirectory()
        if resolved.hasPrefix(home) {
            return "~" + resolved.dropFirst(home.count)
        }
        return resolved
    }

    private func syncFromSnapshot() {
        updateChannel = model.updater.channel
        autoCheckUpdates = model.updater.autoCheckEnabled
        updateSource = model.updater.customSource
        guard let snap = model.snapshot else { return }
        loaded = true
        serverName = snap.server_name
        portText = String(snap.port)
        clipboardEnabled = snap.clipboard_enabled
        let defaultDl = FileManager.default.urls(for: .downloadsDirectory, in: .userDomainMask).first?.path ?? ""
        downloadDir = (snap.download_dir == defaultDl) ? "" : snap.download_dir
        naturalScroll = snap.prefs.natural_scroll
        g3Up = snap.prefs.g3_up
        g3Down = snap.prefs.g3_down
        g3Left = snap.prefs.g3_left
        g3Right = snap.prefs.g3_right
        g4Up = snap.prefs.g4_up
        g4Down = snap.prefs.g4_down
        g4Left = snap.prefs.g4_left
        g4Right = snap.prefs.g4_right
        updateChannel = UpdateChannel.parse(snap.update_channel)
        autoCheckUpdates = snap.auto_check_updates
        updateSource = snap.update_source
    }

    private func save() {
        let trimmedSource = updateSource.trimmingCharacters(in: .whitespacesAndNewlines)
        model.updater.updatePreferences(
            channel: updateChannel,
            autoCheck: autoCheckUpdates,
            source: trimmedSource
        )
        var patch: [String: Any] = [
            "server_name": serverName.trimmingCharacters(in: .whitespacesAndNewlines),
            "clipboard_enabled": clipboardEnabled,
            "download_dir": downloadDir.trimmingCharacters(in: .whitespacesAndNewlines),
            "update_channel": updateChannel.rawValue,
            "auto_check_updates": autoCheckUpdates,
            "update_source": trimmedSource,
            "natural_scroll": naturalScroll,
            "g3_up": g3Up,
            "g3_down": g3Down,
            "g3_left": g3Left,
            "g3_right": g3Right,
            "g4_up": g4Up,
            "g4_down": g4Down,
            "g4_left": g4Left,
            "g4_right": g4Right,
        ]
        if let port = Int(portText.trimmingCharacters(in: .whitespaces)), (1024...65535).contains(port) {
            patch["port"] = port
        }
        model.updateConfig(patch) { restartNeeded in
            savedHint = restartNeeded ? "已保存（端口变更需重启 Palm 生效）" : "已保存"
            Task {
                try? await Task.sleep(nanoseconds: 2_500_000_000)
                savedHint = nil
            }
        }
    }
}
