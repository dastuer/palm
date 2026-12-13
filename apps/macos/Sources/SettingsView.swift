import SwiftUI

struct SettingsView: View {
    @ObservedObject var model: ServerModel

    @State private var serverName: String = ""
    @State private var portText: String = "8787"
    @State private var clipboardEnabled: Bool = true
    @State private var naturalScroll: Bool = true
    @State private var g3Up: String = "mission_control"
    @State private var g3Down: String = "app_expose"
    @State private var g3Left: String = "space_left"
    @State private var g3Right: String = "space_right"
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
            }

            Section("触控与三指手势") {
                Toggle("自然滚动（内容跟随手指方向）", isOn: $naturalScroll)
                gesturePicker("三指上滑", selection: $g3Up)
                gesturePicker("三指下滑", selection: $g3Down)
                gesturePicker("三指左滑", selection: $g3Left)
                gesturePicker("三指右滑", selection: $g3Right)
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

                Toggle("启动时自动检查更新", isOn: $autoCheckUpdates)
                    .onChange(of: autoCheckUpdates) { next in
                        if loaded {
                            model.updateChannelSettings(
                                channel: updateChannel,
                                autoCheck: next,
                                source: updateSource
                            )
                        }
                    }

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
                releaseDetailCard(info: info, progress: nil, downloadedURL: nil)
            case .downloading(let info, let progress):
                releaseDetailCard(info: info, progress: progress, downloadedURL: nil)
            case .downloaded(let info, let fileURL):
                releaseDetailCard(info: info, progress: nil, downloadedURL: fileURL)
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
            return "正在下载 v\(info.version)（\(Int(progress * 100))%）"
        case .downloaded(let info, _):
            return "v\(info.version) 安装包已下载至「下载」目录"
        case .failed(let msg):
            return msg
        }
    }

    private var updateSummaryColor: Color {
        switch model.updater.state {
        case .available, .downloading: return .blue
        case .downloaded, .upToDate: return .green
        case .failed: return .red
        default: return .secondary
        }
    }

    private func releaseDetailCard(info: ReleaseInfo, progress: Double?, downloadedURL: URL?) -> some View {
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

            if let progress {
                HStack(spacing: 8) {
                    ProgressView(value: progress)
                    Button("取消") {
                        model.updater.cancelDownload()
                    }
                    .controlSize(.small)
                }
            } else if let downloadedURL {
                HStack(spacing: 8) {
                    Button("打开安装包") {
                        model.updater.openDownloadedFile(downloadedURL)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)

                    Button("在访达中显示") {
                        model.updater.revealDownloadedFile(downloadedURL)
                    }
                    .controlSize(.small)

                    Spacer()

                    Button("发布页") {
                        model.updater.openReleasePage(info)
                    }
                    .buttonStyle(.link)
                    .controlSize(.small)
                }
            } else {
                HStack(spacing: 8) {
                    if info.downloadURL != nil {
                        Button("下载安装包") {
                            model.updater.downloadUpdate(info)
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

    private func syncFromSnapshot() {
        updateChannel = model.updater.channel
        autoCheckUpdates = model.updater.autoCheckEnabled
        updateSource = model.updater.customSource
        guard let snap = model.snapshot else { return }
        loaded = true
        serverName = snap.server_name
        portText = String(snap.port)
        clipboardEnabled = snap.clipboard_enabled
        naturalScroll = snap.prefs.natural_scroll
        g3Up = snap.prefs.g3_up
        g3Down = snap.prefs.g3_down
        g3Left = snap.prefs.g3_left
        g3Right = snap.prefs.g3_right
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
            "update_channel": updateChannel.rawValue,
            "auto_check_updates": autoCheckUpdates,
            "update_source": trimmedSource,
            "natural_scroll": naturalScroll,
            "g3_up": g3Up,
            "g3_down": g3Down,
            "g3_left": g3Left,
            "g3_right": g3Right,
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
