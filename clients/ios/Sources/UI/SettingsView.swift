import SwiftUI

struct SettingsView: View {
    @ObservedObject var prefsStore: PrefsStore
    @ObservedObject var connection: PalmConnection
    let onDismiss: () -> Void

    @Environment(\.palmPalette) private var palette
    @State private var activeGestureDir: GestureDir?
    @State private var confirmUnpair = false

    private var prefs: AppPrefs { prefsStore.prefs }
    private var hostPrefs: HostPrefs { connection.hostPrefs }
    private var isConnected: Bool { connection.state.isConnected }

    private var connectedHostName: String? {
        if case .connected(_, let hostName, _) = connection.state {
            return hostName
        }
        return nil
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 16) {
                    // 1. Touchpad Feel
                    settingsCard(title: "触控手感") {
                        sliderRow(
                            title: "指针灵敏度",
                            valueLabel: String(format: "%.1f×", prefs.sensitivity),
                            value: Binding(
                                get: { Double(prefs.sensitivity) },
                                set: { v in
                                    let snapped = Float((v * 10.0).rounded() / 10.0)
                                    prefsStore.updatePrefs { $0.sensitivity = snapped }
                                }
                            ),
                            range: 0.3...3.0,
                            step: 0.1
                        )

                        cardDivider

                        toggleRow(
                            title: "指针加速曲线",
                            subtitle: "慢滑精细瞄准，快甩轻松跨越整屏（对齐 MacBook）",
                            isOn: Binding(
                                get: { prefs.accelerated },
                                set: { v in prefsStore.updatePrefs { $0.accelerated = v } }
                            )
                        )

                        cardDivider

                        sliderRow(
                            title: "双指滚动速度",
                            valueLabel: String(format: "%.1f×", prefs.scrollSpeed),
                            value: Binding(
                                get: { Double(prefs.scrollSpeed) },
                                set: { v in
                                    let snapped = Float((v * 10.0).rounded() / 10.0)
                                    prefsStore.updatePrefs { $0.scrollSpeed = snapped }
                                }
                            ),
                            range: 0.3...3.0,
                            step: 0.1
                        )

                        cardDivider

                        toggleRow(
                            title: "自然滚动",
                            subtitle: isConnected ? "内容跟随手指方向滚动（同步至电脑）" : "连接电脑后可同步此设置",
                            isOn: Binding(
                                get: { hostPrefs.naturalScroll },
                                set: { v in connection.updateHostPrefs(naturalScroll: v) }
                            ),
                            enabled: isConnected
                        )
                    }

                    // 2. Gestures & Buttons
                    settingsCard(title: "手势与按键") {
                        toggleRow(
                            title: "轻点点击",
                            subtitle: "单指轻点左键，双指轻点右键，快速连点支持双击/三击",
                            isOn: Binding(
                                get: { prefs.tapToClick },
                                set: { v in prefsStore.updatePrefs { $0.tapToClick = v } }
                            )
                        )

                        cardDivider

                        toggleRow(
                            title: "轻点两下拖移",
                            subtitle: "快速轻点第二下并按住滑动即可拖拽（MacBook 同款）",
                            isOn: Binding(
                                get: { prefs.tapAndDrag },
                                set: { v in prefsStore.updatePrefs { $0.tapAndDrag = v } }
                            )
                        )

                        cardDivider

                        toggleRow(
                            title: "长按拖拽",
                            subtitle: "单指按住片刻后拖动窗口或选区",
                            isOn: Binding(
                                get: { prefs.longPressDrag },
                                set: { v in prefsStore.updatePrefs { $0.longPressDrag = v } }
                            )
                        )

                        if prefs.longPressDrag {
                            cardDivider
                            sliderRow(
                                title: "长按触发时间",
                                valueLabel: "\(prefs.longPressMs) ms",
                                value: Binding(
                                    get: { Double(prefs.longPressMs) },
                                    set: { v in
                                        let snapped = min(max(Int((v / 25.0).rounded()) * 25, 250), 750)
                                        prefsStore.updatePrefs { $0.longPressMs = snapped }
                                    }
                                ),
                                range: 250...750,
                                step: 25
                            )
                        }

                        cardDivider

                        toggleRow(
                            title: "横屏底栏手势轨",
                            subtitle: "仅横屏生效：在底栏左右键之间显示单指四向手势轨（轻点打开交互式应用切换）",
                            isOn: Binding(
                                get: { prefs.showGestureBar },
                                set: { v in prefsStore.updatePrefs { $0.showGestureBar = v } }
                            )
                        )

                        cardDivider

                        threeFingerTapSelector

                        cardDivider

                        toggleRow(
                            title: "双指捏合缩放",
                            subtitle: "双指相向捏合或张开时缩放页面（关闭后双指仅用于滚动）",
                            isOn: Binding(
                                get: { prefs.pinchToZoom },
                                set: { v in prefsStore.updatePrefs { $0.pinchToZoom = v } }
                            )
                        )

                        cardDivider

                        toggleRow(
                            title: "显示底部左右键条",
                            subtitle: "在触控板下方显示紧凑的左/右键按压条（支持按住拖拽；中键可在三指轻点中设置）",
                            isOn: Binding(
                                get: { prefs.showClickBar },
                                set: { v in prefsStore.updatePrefs { $0.showClickBar = v } }
                            )
                        )
                    }

                    // 3. Three-Finger Swipes (Synced to Host)
                    settingsCard(title: "三指手势（同步至电脑）") {
                        gestureRow(title: "三指上滑", actionId: hostPrefs.g3Up, dir: .up)
                        cardDivider
                        gestureRow(title: "三指下滑", actionId: hostPrefs.g3Down, dir: .down)
                        cardDivider
                        gestureRow(title: "三指左滑", actionId: hostPrefs.g3Left, dir: .left)
                        cardDivider
                        gestureRow(title: "三指右滑", actionId: hostPrefs.g3Right, dir: .right)
                    }

                    // 4. Experience & Appearance
                    settingsCard(title: "体验与外观") {
                        orientationSelector
                        cardDivider
                        themeSelector
                        cardDivider
                        toggleRow(
                            title: "震动触觉反馈",
                            subtitle: "点击、拖拽激活与三指手势时给出细腻轻震",
                            isOn: Binding(
                                get: { prefs.hapticsEnabled },
                                set: { v in prefsStore.updatePrefs { $0.hapticsEnabled = v } }
                            )
                        )
                        cardDivider
                        toggleRow(
                            title: "连接时保持屏幕常亮",
                            subtitle: "防止作为触控板使用时手机自动锁屏断连",
                            isOn: Binding(
                                get: { prefs.keepScreenOn },
                                set: { v in prefsStore.updatePrefs { $0.keepScreenOn = v } }
                            )
                        )
                    }

                    // 5. Connection Controls
                    if isConnected || connection.targetServerId != nil {
                        settingsCard(title: "当前连接") {
                            if isConnected {
                                Button {
                                    connection.disconnect()
                                    onDismiss()
                                } label: {
                                    HStack {
                                        Label("断开当前连接", systemImage: "bolt.slash")
                                            .font(.system(size: 15, weight: .medium))
                                            .foregroundColor(palette.textPrimary)
                                        Spacer()
                                        if let name = connectedHostName {
                                            Text(name)
                                                .font(.system(size: 13))
                                                .foregroundColor(palette.textSecondary)
                                                .lineLimit(1)
                                        }
                                    }
                                    .padding(.vertical, 12)
                                }
                                .buttonStyle(.plain)
                            }

                            if let sid = connection.state.connectedServerId ?? connection.targetServerId,
                               prefsStore.findHost(serverId: sid) != nil {
                                if isConnected {
                                    cardDivider
                                }
                                Button {
                                    confirmUnpair = true
                                } label: {
                                    HStack {
                                        Label("取消配对并移除此电脑", systemImage: "trash")
                                            .font(.system(size: 15, weight: .medium))
                                            .foregroundColor(palette.danger)
                                        Spacer()
                                    }
                                    .padding(.vertical, 12)
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }

                    Text("Palm v\(ProtocolV2.appVersion) · Protocol v\(ProtocolV2.version)")
                        .font(.system(size: 12))
                        .foregroundColor(palette.textMuted)
                        .padding(.vertical, 10)
                }
                .frame(maxWidth: 680)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
            }
            .background(palette.canvas.ignoresSafeArea())
            .navigationTitle("设置")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("完成") { onDismiss() }
                        .fontWeight(.semibold)
                }
            }
        }
        .sheet(item: $activeGestureDir) { dir in
            GestureActionPickerSheet(
                title: gestureTitle(for: dir),
                selectedId: hostPrefs.action(for: dir),
                onSelect: { actionId in
                    activeGestureDir = nil
                    switch dir {
                    case .up: connection.updateHostPrefs(g3Up: actionId)
                    case .down: connection.updateHostPrefs(g3Down: actionId)
                    case .left: connection.updateHostPrefs(g3Left: actionId)
                    case .right: connection.updateHostPrefs(g3Right: actionId)
                    }
                },
                onDismiss: { activeGestureDir = nil }
            )
            .presentationDetents([.medium, .large])
            .presentationDragIndicator(.visible)
        }
        .confirmationDialog(
            "取消配对并移除当前电脑？",
            isPresented: $confirmUnpair,
            titleVisibility: .visible
        ) {
            Button("取消配对并移除", role: .destructive) {
                let sid = connection.state.connectedServerId ?? connection.targetServerId
                connection.disconnect()
                if let sid {
                    prefsStore.removeHost(serverId: sid)
                }
                onDismiss()
            }
            Button("取消", role: .cancel) {}
        } message: {
            Text("移除后再次连接该电脑需要重新扫码或核对验证码。")
        }
    }

    // MARK: - Selectors

    private var threeFingerTapSelector: some View {
        let items: [ThreeFingerTapAction] = [.lookUp, .middleClick, .appSwitcher, .off]
        let columns = [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)]

        return VStack(alignment: .leading, spacing: 9) {
            VStack(alignment: .leading, spacing: 2) {
                Text("三指轻点")
                    .font(.system(size: 15, weight: .medium))
                    .foregroundColor(palette.textPrimary)
                Text("三指同时轻点触控板触发的快捷操作")
                    .font(.system(size: 12))
                    .foregroundColor(palette.textSecondary)
            }

            LazyVGrid(columns: columns, spacing: 8) {
                ForEach(items, id: \.self) { action in
                    let selected = prefs.threeFingerTap == action
                    Button {
                        prefsStore.updatePrefs { $0.threeFingerTap = action }
                    } label: {
                        Text(action.label)
                            .font(.system(size: 13, weight: selected ? .semibold : .medium))
                            .foregroundColor(selected ? palette.accent : palette.textPrimary)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 9)
                            .background(selected ? palette.accentSoft : palette.surfaceElevated)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 10, style: .continuous)
                                    .strokeBorder(selected ? palette.accent.opacity(0.6) : Color.clear, lineWidth: 1)
                            )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(.vertical, 10)
    }

    private var orientationSelector: some View {
        segmentedPillRow(
            title: "屏幕方向",
            subtitle: "支持横屏变身大面积 Magic Trackpad",
            items: OrientationMode.allCases,
            selected: prefs.orientationMode,
            label: { $0.label },
            onSelect: { mode in
                prefsStore.updatePrefs { $0.orientationMode = mode }
            }
        )
    }

    private var themeSelector: some View {
        segmentedPillRow(
            title: "外观主题",
            subtitle: nil,
            items: ThemeMode.allCases,
            selected: prefs.themeMode,
            label: { $0.label },
            onSelect: { mode in
                prefsStore.updatePrefs { $0.themeMode = mode }
            }
        )
    }

    private func segmentedPillRow<T: Hashable>(
        title: String,
        subtitle: String?,
        items: [T],
        selected: T,
        label: @escaping (T) -> String,
        onSelect: @escaping (T) -> Void
    ) -> some View {
        VStack(alignment: .leading, spacing: 9) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 15, weight: .medium))
                    .foregroundColor(palette.textPrimary)
                if let subtitle {
                    Text(subtitle)
                        .font(.system(size: 12))
                        .foregroundColor(palette.textSecondary)
                }
            }

            HStack(spacing: 6) {
                ForEach(items, id: \.self) { item in
                    let isSelected = item == selected
                    Button {
                        onSelect(item)
                    } label: {
                        Text(label(item))
                            .font(.system(size: 13, weight: isSelected ? .semibold : .medium))
                            .foregroundColor(isSelected ? palette.accent : palette.textSecondary)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 8)
                            .background(isSelected ? palette.accentSoft : palette.surfaceElevated)
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 10, style: .continuous)
                                    .strokeBorder(isSelected ? palette.accent.opacity(0.6) : Color.clear, lineWidth: 1)
                            )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
        .padding(.vertical, 10)
    }

    // MARK: - Card Primitives

    private func settingsCard<Content: View>(
        title: String,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .font(.system(size: 12.5, weight: .semibold))
                .foregroundColor(palette.textSecondary)
                .padding(.leading, 4)

            VStack(spacing: 0) {
                content()
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 4)
            .background(palette.surface)
            .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 18, style: .continuous)
                    .strokeBorder(palette.hairline, lineWidth: 1)
            )
        }
    }

    private var cardDivider: some View {
        Rectangle()
            .fill(palette.hairline)
            .frame(height: 1)
    }

    private func toggleRow(
        title: String,
        subtitle: String? = nil,
        isOn: Binding<Bool>,
        enabled: Bool = true
    ) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                    .font(.system(size: 15, weight: .medium))
                    .foregroundColor(enabled ? palette.textPrimary : palette.textMuted)
                if let subtitle {
                    Text(subtitle)
                        .font(.system(size: 12))
                        .foregroundColor(palette.textSecondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            Spacer(minLength: 8)
            Toggle("", isOn: isOn)
                .labelsHidden()
                .tint(palette.accent)
                .disabled(!enabled)
        }
        .padding(.vertical, 10)
    }

    private func sliderRow(
        title: String,
        valueLabel: String,
        value: Binding<Double>,
        range: ClosedRange<Double>,
        step: Double
    ) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(title)
                    .font(.system(size: 15, weight: .medium))
                    .foregroundColor(palette.textPrimary)
                Spacer()
                Text(valueLabel)
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundColor(palette.accent)
            }
            Slider(value: value, in: range, step: step)
                .tint(palette.accent)
        }
        .padding(.top, 10)
        .padding(.bottom, 6)
    }

    private func gestureRow(title: String, actionId: String, dir: GestureDir) -> some View {
        Button {
            activeGestureDir = dir
        } label: {
            HStack {
                Text(title)
                    .font(.system(size: 15, weight: .medium))
                    .foregroundColor(isConnected ? palette.textPrimary : palette.textMuted)
                Spacer()
                HStack(spacing: 4) {
                    Text(GestureActionCatalog.label(for: actionId))
                        .font(.system(size: 13.5))
                        .foregroundColor(isConnected ? palette.accent : palette.textMuted)
                    Image(systemName: "chevron.right")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundColor(isConnected ? palette.textMuted : palette.hairline)
                }
            }
            .padding(.vertical, 13)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .disabled(!isConnected)
    }

    private func gestureTitle(for dir: GestureDir) -> String {
        switch dir {
        case .up: return "三指上滑"
        case .down: return "三指下滑"
        case .left: return "三指左滑"
        case .right: return "三指右滑"
        }
    }
}

extension GestureDir: Identifiable {
    public var id: UInt8 { rawValue }
}

// MARK: - Grouped Gesture Action Picker Sheet (3 Groups + 14 Actions + Standalone None)

struct GestureActionPickerSheet: View {
    let title: String
    let selectedId: String
    let onSelect: (String) -> Void
    let onDismiss: () -> Void

    @Environment(\.palmPalette) private var palette

    private let columns = [
        GridItem(.flexible(), spacing: 8),
        GridItem(.flexible(), spacing: 8),
    ]

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    ForEach(GestureActionCatalog.groups) { group in
                        VStack(alignment: .leading, spacing: 8) {
                            Text(group.title)
                                .font(.system(size: 12.5, weight: .semibold))
                                .foregroundColor(palette.textSecondary)
                                .padding(.leading, 4)

                            LazyVGrid(columns: columns, spacing: 8) {
                                ForEach(group.items) { item in
                                    optionButton(item: item)
                                }
                            }
                        }
                    }

                    // Standalone "无动作" item
                    VStack(alignment: .leading, spacing: 8) {
                        optionButton(item: GestureActionCatalog.noneItem)
                    }
                    .padding(.top, 2)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 12)
            }
            .background(palette.canvas.ignoresSafeArea())
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Button("关闭") { onDismiss() }
                }
            }
        }
    }

    private func optionButton(item: GestureActionItem) -> some View {
        let isSelected = item.id == selectedId
        return Button {
            onSelect(item.id)
        } label: {
            HStack(spacing: 6) {
                Text(item.label)
                    .font(.system(size: 14, weight: isSelected ? .semibold : .medium))
                    .foregroundColor(isSelected ? palette.accent : palette.textPrimary)
                    .lineLimit(1)
                Spacer(minLength: 0)
                if isSelected {
                    Image(systemName: "checkmark")
                        .font(.system(size: 12.5, weight: .bold))
                        .foregroundColor(palette.accent)
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 11)
            .background(isSelected ? palette.accentSoft : palette.surface)
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(isSelected ? palette.accent.opacity(0.6) : palette.hairline, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
    }
}
