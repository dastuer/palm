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
        .frame(width: 460, height: 540)
        .onAppear { syncFromSnapshot() }
        .onChange(of: model.snapshot) { _ in
            if !loaded { syncFromSnapshot() }
        }
    }

    private func gesturePicker(_ title: String, selection: Binding<String>) -> some View {
        Picker(title, selection: selection) {
            ForEach(gestureOptions, id: \.id) { opt in
                Text(opt.label).tag(opt.id)
            }
        }
    }

    private func syncFromSnapshot() {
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
    }

    private func save() {
        var patch: [String: Any] = [
            "server_name": serverName.trimmingCharacters(in: .whitespacesAndNewlines),
            "clipboard_enabled": clipboardEnabled,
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
