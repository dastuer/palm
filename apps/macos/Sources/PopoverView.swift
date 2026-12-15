import SwiftUI
import UniformTypeIdentifiers

private struct HeaderHeightKey: PreferenceKey {
    static var defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

private struct MiddleHeightKey: PreferenceKey {
    static var defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

private struct FooterHeightKey: PreferenceKey {
    static var defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

private struct HeightReader<Key: PreferenceKey>: View where Key.Value == CGFloat {
    var body: some View {
        GeometryReader { geo in
            Color.clear.preference(key: Key.self, value: geo.size.height)
        }
    }
}

private struct PalmActionButtonStyle: ButtonStyle {
    enum Variant {
        case prominent
        case secondary
        case destructive
    }

    var variant: Variant = .secondary
    var tint: Color = .accentColor
    var height: CGFloat = 28
    var horizontalPadding: CGFloat = 10
    var expand: Bool = false

    func makeBody(configuration: Configuration) -> some View {
        PalmActionButtonBody(
            configuration: configuration,
            variant: variant,
            tint: tint,
            height: height,
            horizontalPadding: horizontalPadding,
            expand: expand
        )
    }

    private struct PalmActionButtonBody: View {
        let configuration: Configuration
        let variant: Variant
        let tint: Color
        let height: CGFloat
        let horizontalPadding: CGFloat
        let expand: Bool
        @State private var hovered = false

        var body: some View {
            let fg: Color = {
                switch variant {
                case .prominent, .destructive: return .white
                case .secondary: return .primary
                }
            }()
            let bg: Color = {
                let base: Color
                switch variant {
                case .prominent: base = tint
                case .destructive: base = .red
                case .secondary: base = Color.primary.opacity(hovered ? 0.13 : 0.085)
                }
                if variant == .secondary { return base }
                return base.opacity(configuration.isPressed ? 0.78 : (hovered ? 0.92 : 1.0))
            }()

            configuration.label
                .font(.system(size: 12, weight: .medium))
                .foregroundStyle(fg)
                .padding(.horizontal, horizontalPadding)
                .frame(maxWidth: expand ? .infinity : nil)
                .frame(height: height)
                .background(bg, in: RoundedRectangle(cornerRadius: 7.5, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 7.5, style: .continuous)
                        .strokeBorder(
                            variant == .secondary ? Color.primary.opacity(0.11) : Color.white.opacity(0.14),
                            lineWidth: 0.75
                        )
                )
                .opacity(configuration.isPressed && variant == .secondary ? 0.72 : 1.0)
                .contentShape(RoundedRectangle(cornerRadius: 7.5, style: .continuous))
                .onHover { hovered = $0 }
        }
    }
}

private struct PalmIconButtonStyle: ButtonStyle {
    var size: CGFloat = 28
    var tint: Color = .secondary
    var filled: Bool = true

    func makeBody(configuration: Configuration) -> some View {
        PalmIconButtonBody(
            configuration: configuration,
            size: size,
            tint: tint,
            filled: filled
        )
    }

    private struct PalmIconButtonBody: View {
        let configuration: Configuration
        let size: CGFloat
        let tint: Color
        let filled: Bool
        @State private var hovered = false

        var body: some View {
            let bgOpacity: Double = {
                if configuration.isPressed { return 0.17 }
                if hovered { return filled ? 0.14 : 0.10 }
                return filled ? 0.085 : 0.0
            }()

            configuration.label
                .foregroundStyle(hovered && tint == .secondary ? Color.primary : tint)
                .frame(width: size, height: size)
                .background(
                    Color.primary.opacity(bgOpacity),
                    in: RoundedRectangle(cornerRadius: 7.5, style: .continuous)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: 7.5, style: .continuous)
                        .strokeBorder(Color.primary.opacity(filled ? 0.11 : 0.0), lineWidth: 0.75)
                )
                .contentShape(RoundedRectangle(cornerRadius: 7.5, style: .continuous))
                .onHover { hovered = $0 }
        }
    }
}

struct PopoverView: View {
    static let width: CGFloat = 344

    @ObservedObject var model: ServerModel
    @ObservedObject var layoutState: PopoverLayoutState
    var onOpenSettings: () -> Void
    var onOpenUpdatePrompt: () -> Void
    var onPickFilesToSend: () -> Void
    var onHeightChange: (CGFloat) -> Void

    @State private var showQR: Bool = false
    @State private var qrModeWeb: Bool = false
    @State private var isDroppingFiles: Bool = false
    @State private var armedRevokeId: String?
    @State private var headerHeight: CGFloat = 0
    @State private var middleHeight: CGFloat = 0
    @State private var footerHeight: CGFloat = 0

    private var availableMiddleHeight: CGFloat {
        max(120, layoutState.maxHeight - headerHeight - footerHeight)
    }

    private var needsScroll: Bool {
        middleHeight > availableMiddleHeight + 0.5
    }

    var body: some View {
        VStack(spacing: 0) {
            VStack(spacing: 0) {
                headerSection
                    .padding(.horizontal, 16)
                    .padding(.top, 14)
                    .padding(.bottom, 12)

                Divider().opacity(0.6)
            }
            .background(HeightReader<HeaderHeightKey>())

            // Measure middleSection inside a ScrollView so it always receives an
            // unconstrained vertical proposal (exact natural height, zero clipping).
            // Scrolling stays disabled unless natural height exceeds screen maxHeight.
            ScrollView(.vertical, showsIndicators: needsScroll) {
                middleSection
                    .frame(maxWidth: .infinity, alignment: .top)
                    .background(HeightReader<MiddleHeightKey>())
            }
            .scrollDisabled(!needsScroll)
            .frame(maxHeight: .infinity)

            VStack(spacing: 0) {
                Divider().opacity(0.6)

                footerSection
                    .padding(.horizontal, 14)
                    .padding(.vertical, 10)
            }
            .background(HeightReader<FooterHeightKey>())
        }
        .frame(width: Self.width)
        .onPreferenceChange(HeaderHeightKey.self) { h in
            if abs(h - headerHeight) > 0.5 {
                headerHeight = h
                reportHeightIfReady()
            }
        }
        .onPreferenceChange(MiddleHeightKey.self) { h in
            if abs(h - middleHeight) > 0.5 {
                middleHeight = h
                reportHeightIfReady()
            }
        }
        .onPreferenceChange(FooterHeightKey.self) { h in
            if abs(h - footerHeight) > 0.5 {
                footerHeight = h
                reportHeightIfReady()
            }
        }
        .onChange(of: layoutState.maxHeight) { _ in
            reportHeightIfReady()
        }
        .onAppear {
            if let snap = model.snapshot, snap.devices.isEmpty {
                showQR = true
            }
            reportHeightIfReady()
        }
        .onChange(of: model.snapshot?.devices.isEmpty) { isEmpty in
            if isEmpty == true { showQR = true }
        }
    }

    private func reportHeightIfReady() {
        guard headerHeight > 0, middleHeight > 0, footerHeight > 0 else { return }
        onHeightChange(headerHeight + middleHeight + footerHeight)
    }

    private var middleSection: some View {
        VStack(spacing: 12) {
            if let err = model.lastError {
                errorBanner(err)
            }

            if let snap = model.snapshot {
                if !snap.trusted {
                    accessibilityBanner
                }

                if let release = model.updater.visibleBannerRelease {
                    updateAvailableBanner(release)
                }

                ForEach(snap.pending_pairs) { req in
                    pairApprovalCard(req)
                }

                if let active = snap.active {
                    activeSessionCard(active, paused: snap.paused)
                }

                if snap.active != nil || !snap.transfers.isEmpty || !snap.devices.isEmpty {
                    fileTransferCard(snap)
                }

                qrPairingCard(snap)

                pairedDevicesCard(snap.devices)
            } else if model.isStarting {
                HStack(spacing: 8) {
                    ProgressView().controlSize(.small)
                    Text("正在启动 Palm 服务…")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 24)
            }
        }
        .padding(14)
    }

    // MARK: - Header

    private var headerSection: some View {
        HStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(statusColor.opacity(0.15))
                    .frame(width: 34, height: 34)
                Image(systemName: "hand.tap.fill")
                    .font(.system(size: 16, weight: .semibold))
                    .foregroundStyle(statusColor)
            }

            VStack(alignment: .leading, spacing: 2) {
                Text(model.snapshot?.server_name ?? "Palm")
                    .font(.system(size: 14, weight: .semibold))
                    .lineLimit(1)
                if let snap = model.snapshot, !snap.trusted {
                    Button {
                        model.openAccessibilitySettings()
                    } label: {
                        HStack(spacing: 4) {
                            Circle()
                                .fill(statusColor)
                                .frame(width: 6, height: 6)
                            Text("缺少辅助功能权限 · 去授权")
                                .font(.system(size: 11.5, weight: .medium))
                                .foregroundStyle(.orange)
                            Image(systemName: "chevron.right")
                                .font(.system(size: 9, weight: .semibold))
                                .foregroundStyle(.orange.opacity(0.85))
                        }
                    }
                    .buttonStyle(.plain)
                    .help("一键打开系统「辅助功能」设置")
                } else {
                    HStack(spacing: 5) {
                        Circle()
                            .fill(statusColor)
                            .frame(width: 6, height: 6)
                        Text(statusSubtitle)
                            .font(.system(size: 11.5))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
            }

            Spacer()

            if let snap = model.snapshot {
                Button {
                    model.togglePause()
                } label: {
                    Image(systemName: snap.paused ? "play.fill" : "pause.fill")
                        .font(.system(size: 13, weight: .semibold))
                }
                .buttonStyle(PalmIconButtonStyle(size: 30, tint: .primary, filled: true))
                .help(snap.paused ? "恢复接收手机控制" : "暂时停止接收控制")
            }
        }
    }

    private var statusColor: Color {
        guard let snap = model.snapshot else { return .secondary }
        if !snap.trusted { return .orange }
        if !snap.pending_pairs.isEmpty { return .blue }
        if snap.paused { return .yellow }
        if snap.active != nil { return .green }
        return .blue
    }

    private var statusSubtitle: String {
        guard let snap = model.snapshot else { return "启动中…" }
        if !snap.trusted { return "缺少辅助功能权限" }
        if !snap.pending_pairs.isEmpty { return "有新设备请求配对" }
        if snap.paused { return "已暂停接收控制" }
        if let active = snap.active {
            let rtt = active.rtt_ms > 0 ? " · \(active.rtt_ms)ms" : ""
            return "已连接 \(active.device_name)\(rtt)"
        }
        return "等待手机接入 · 端口 \(snap.port)"
    }

    // MARK: - Banners & Cards

    private func errorBanner(_ message: String) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "exclamationmark.circle.fill")
                .foregroundStyle(.red)
            Text(message)
                .font(.caption)
                .foregroundStyle(.primary)
            Spacer()
        }
        .padding(10)
        .background(Color.red.opacity(0.12), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
    }

    private var accessibilityBanner: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 7) {
                Image(systemName: "exclamationmark.triangle.fill")
                    .foregroundStyle(.orange)
                Text("需要辅助功能权限")
                    .font(.system(size: 12.5, weight: .semibold))
            }
            Text("系统要求授予「辅助功能」权限后，Palm 才能移动光标与输入键盘。授权后自动生效，无需重启。")
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Button {
                    model.openAccessibilitySettings()
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: "gearshape.2")
                            .font(.system(size: 12, weight: .semibold))
                        Text("打开辅助功能设置")
                    }
                }
                .buttonStyle(PalmActionButtonStyle(variant: .prominent, tint: .orange, height: 30, expand: true))

                Button {
                    model.revealAppInFinder()
                } label: {
                    Image(systemName: "folder")
                        .font(.system(size: 13, weight: .medium))
                }
                .buttonStyle(PalmIconButtonStyle(size: 30, tint: .primary, filled: true))
                .help("在访达中定位 Palm.app（便于拖入辅助功能列表）")
            }
        }
        .padding(12)
        .background(Color.orange.opacity(0.11), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.orange.opacity(0.28), lineWidth: 1)
        )
    }

    private func updateAvailableBanner(_ release: ReleaseInfo) -> some View {
        let state = model.updater.state
        let isReady: Bool
        let accent: Color
        let iconName: String
        let titleText: String
        let subtitleText: String

        switch state {
        case .downloading(_, let progress):
            isReady = false
            accent = .blue
            iconName = "arrow.down.circle.fill"
            titleText = "正在下载 v\(release.version)（\(Int(progress * 100))%）"
            subtitleText = "下载完成后将提示安装并重启"
        case .preparing:
            isReady = false
            accent = .blue
            iconName = "checkmark.shield.fill"
            titleText = "正在校验 v\(release.version)…"
            subtitleText = "即将准备就绪"
        case .readyToInstall(_, _, _, let canSelfInstall, _):
            isReady = true
            accent = .green
            iconName = "arrow.down.circle.fill"
            titleText = "新版本 v\(release.version) 已下载完成"
            subtitleText = canSelfInstall ? "点击安装并重启 Palm" : "点击查看安装方式"
        case .installing:
            isReady = false
            accent = .green
            iconName = "arrow.triangle.2.circlepath.circle.fill"
            titleText = "正在安装 v\(release.version)…"
            subtitleText = "即将自动重启 Palm"
        default:
            isReady = false
            accent = .blue
            iconName = "arrow.down.circle.fill"
            titleText = "发现新版本 v\(release.version)"
            subtitleText = "当前 v\(model.currentVersion) · \(model.updater.channel.label)渠道"
        }

        return VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 8) {
                Image(systemName: iconName)
                    .font(.system(size: 15))
                    .foregroundStyle(accent)
                VStack(alignment: .leading, spacing: 1) {
                    HStack(spacing: 5) {
                        Text(titleText)
                            .font(.system(size: 12.5, weight: .semibold))
                        if release.prerelease {
                            Text("预览版")
                                .font(.system(size: 9.5, weight: .semibold))
                                .foregroundStyle(.blue)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 1)
                                .background(Color.blue.opacity(0.14), in: Capsule())
                        }
                    }
                    Text(subtitleText)
                        .font(.system(size: 10.5))
                        .foregroundStyle(.secondary)
                }
                Spacer()

                if isReady {
                    Button("安装") {
                        onOpenUpdatePrompt()
                    }
                    .buttonStyle(PalmActionButtonStyle(variant: .prominent, tint: .green, height: 26, horizontalPadding: 10))
                } else if case .downloading = state {
                    Button("查看") {
                        onOpenSettings()
                    }
                    .buttonStyle(PalmActionButtonStyle(variant: .secondary, height: 26, horizontalPadding: 10))
                } else if case .preparing = state {
                    ProgressView().controlSize(.small)
                } else if case .installing = state {
                    ProgressView().controlSize(.small)
                } else {
                    Button("下载") {
                        model.downloadUpdate(release)
                    }
                    .buttonStyle(PalmActionButtonStyle(variant: .prominent, tint: .accentColor, height: 26, horizontalPadding: 10))
                }

                if case .installing = state {
                    EmptyView()
                } else {
                    Button {
                        model.updater.ignoreVersion(release.version)
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 11, weight: .semibold))
                    }
                    .buttonStyle(PalmIconButtonStyle(size: 24, tint: .secondary, filled: false))
                    .help("忽略此版本提示")
                }
            }

            if case .downloading(_, let progress) = state {
                ProgressView(value: progress)
                    .progressViewStyle(.linear)
            }
        }
        .padding(10)
        .background(accent.opacity(0.09), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(accent.opacity(0.24), lineWidth: 1)
        )
    }

    private func pairApprovalCard(_ req: PendingPairView) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 8) {
                Image(systemName: "iphone.radiowaves.left.and.right")
                    .font(.system(size: 16))
                    .foregroundStyle(.blue)
                VStack(alignment: .leading, spacing: 1) {
                    Text("\(req.device_name) 请求配对")
                        .font(.system(size: 13, weight: .semibold))
                    Text("请核对手机上显示的配对码一致")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
            }

            Text(req.formattedCode)
                .font(.system(size: 24, weight: .bold, design: .monospaced))
                .tracking(3)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 8)
                .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 8, style: .continuous))

            HStack(spacing: 8) {
                Button("拒绝", role: .destructive) {
                    model.rejectPair(requestId: req.request_id)
                }
                .buttonStyle(PalmActionButtonStyle(variant: .secondary, height: 30, expand: true))

                Button("允许连接") {
                    model.approvePair(requestId: req.request_id)
                }
                .buttonStyle(PalmActionButtonStyle(variant: .prominent, tint: .accentColor, height: 30, expand: true))
            }
        }
        .padding(12)
        .background(Color.accentColor.opacity(0.12), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(Color.accentColor.opacity(0.35), lineWidth: 1)
        )
    }

    private func activeSessionCard(_ active: ActiveSessionView, paused: Bool) -> some View {
        HStack(spacing: 10) {
            Image(systemName: platformSymbol(active.platform))
                .font(.system(size: 18))
                .foregroundStyle(paused ? .yellow : .green)
                .frame(width: 28)

            VStack(alignment: .leading, spacing: 2) {
                Text(active.device_name)
                    .font(.system(size: 13, weight: .semibold))
                Text(paused ? "已暂停控制" : (active.rtt_ms > 0 ? "延迟 \(active.rtt_ms) ms" : "实时控制中"))
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            Spacer()

            Button("断开") {
                model.disconnectActive()
            }
            .buttonStyle(PalmActionButtonStyle(variant: .secondary, height: 28, horizontalPadding: 12))
        }
        .padding(11)
        .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func fileTransferCard(_ snap: AdminSnapshot) -> some View {
        let hasCompleted = snap.transfers.contains { $0.isIncoming || $0.status == "downloaded" }

        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 7) {
                HStack(spacing: 6) {
                    Image(systemName: "arrow.up.arrow.down.circle.fill")
                        .font(.system(size: 14, weight: .semibold))
                        .foregroundStyle(.secondary)
                    Text("文件互传")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(.primary)
                }

                Spacer()

                if hasCompleted {
                    Button("清理") {
                        model.clearCompletedTransfers()
                    }
                    .buttonStyle(PalmActionButtonStyle(variant: .secondary, height: 28, horizontalPadding: 9))
                    .help("清理已完成的传输记录")
                }

                Button {
                    model.openDownloadDir()
                } label: {
                    Image(systemName: "folder")
                        .font(.system(size: 13.5, weight: .medium))
                }
                .buttonStyle(PalmIconButtonStyle(size: 28, tint: .primary, filled: true))
                .help("在访达中打开文件接收目录")

                Button {
                    onPickFilesToSend()
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "paperplane.fill")
                            .font(.system(size: 11, weight: .semibold))
                        Text("发送")
                            .font(.system(size: 12, weight: .semibold))
                    }
                }
                .buttonStyle(PalmActionButtonStyle(variant: .prominent, tint: .accentColor, height: 28, horizontalPadding: 10))
                .help("选择文件发送到手机")
            }

            HStack(spacing: 7) {
                Image(systemName: isDroppingFiles ? "tray.and.arrow.up.fill" : "square.and.arrow.up.on.square")
                    .font(.system(size: 13.5))
                    .foregroundStyle(isDroppingFiles ? Color.accentColor : Color.secondary)
                Text(isDroppingFiles ? "松开立即发送给手机" : "拖文件到此 / 顶栏图标，或访达右键「共享」发送")
                    .font(.system(size: 11.5))
                    .foregroundStyle(isDroppingFiles ? Color.accentColor : Color.secondary)
                    .lineLimit(1)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 10)
            .padding(.horizontal, 10)
            .background(
                (isDroppingFiles ? Color.accentColor.opacity(0.14) : Color.primary.opacity(0.03)),
                in: RoundedRectangle(cornerRadius: 9, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .strokeBorder(
                        isDroppingFiles ? Color.accentColor : Color.primary.opacity(0.13),
                        style: StrokeStyle(lineWidth: 1, dash: [4, 3])
                    )
            )
            .onDrop(of: [UTType.fileURL], isTargeted: $isDroppingFiles) { providers in
                handleFileDrop(providers)
            }

            if let toast = model.fileToast {
                Text(toast)
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(.blue)
                    .fixedSize(horizontal: false, vertical: true)
            }

            if !snap.transfers.isEmpty {
                if snap.transfers.count > 4 {
                    ScrollView(.vertical, showsIndicators: true) {
                        VStack(spacing: 6) {
                            ForEach(snap.transfers) { item in
                                transferRow(item)
                            }
                        }
                    }
                    .frame(height: 168)
                } else {
                    VStack(spacing: 6) {
                        ForEach(snap.transfers) { item in
                            transferRow(item)
                        }
                    }
                }
            }
        }
        .padding(12)
        .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func transferRow(_ item: TransferRecordView) -> some View {
        HStack(spacing: 8) {
            ZStack {
                Circle()
                    .fill((item.isIncoming ? Color.green : (item.status == "downloaded" ? Color.green : Color.blue)).opacity(0.14))
                    .frame(width: 24, height: 24)
                Image(systemName: item.isIncoming ? "arrow.down" : "arrow.up")
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(item.isIncoming ? .green : (item.status == "downloaded" ? .green : .blue))
            }

            VStack(alignment: .leading, spacing: 1.5) {
                Text(item.name)
                    .font(.system(size: 12, weight: .medium))
                    .lineLimit(1)
                    .truncationMode(.middle)
                Text("\(item.formattedSize) · \(item.isIncoming ? "来自 \(item.device_name)" : item.statusLabel)")
                    .font(.system(size: 10.5))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }

            Spacer(minLength: 4)

            if item.isIncoming {
                Button {
                    model.revealTransferFile(path: item.path)
                } label: {
                    Image(systemName: "folder")
                        .font(.system(size: 12, weight: .medium))
                }
                .buttonStyle(PalmIconButtonStyle(size: 24, tint: .secondary, filled: false))
                .help("在访达中显示")

                Button {
                    model.openTransferFile(path: item.path)
                } label: {
                    Image(systemName: "arrow.up.forward.square")
                        .font(.system(size: 12.5, weight: .medium))
                }
                .buttonStyle(PalmIconButtonStyle(size: 24, tint: .blue, filled: false))
                .help("打开文件")
            }

            Button {
                model.removeTransfer(id: item.id)
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 10.5, weight: .semibold))
            }
            .buttonStyle(PalmIconButtonStyle(size: 24, tint: .secondary, filled: false))
            .help(item.isIncoming ? "移除记录" : "取消/移除发送")
        }
        .padding(.vertical, 3)
    }

    private func handleFileDrop(_ providers: [NSItemProvider]) -> Bool {
        let matching = providers.filter { $0.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) }
        guard !matching.isEmpty else { return false }

        let group = DispatchGroup()
        let lock = NSLock()
        var urls: [URL] = []

        for provider in matching {
            group.enter()
            provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier, options: nil) { item, _ in
                defer { group.leave() }
                if let data = item as? Data, let url = URL(dataRepresentation: data, relativeTo: nil) {
                    lock.lock()
                    urls.append(url)
                    lock.unlock()
                } else if let url = item as? URL {
                    lock.lock()
                    urls.append(url)
                    lock.unlock()
                }
            }
        }

        group.notify(queue: .main) {
            if !urls.isEmpty {
                model.sendFiles(urls: urls)
            }
        }
        return true
    }

    private func qrPairingCard(_ snap: AdminSnapshot) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Button {
                showQR.toggle()
            } label: {
                HStack {
                    Label("连接新手机", systemImage: "qrcode")
                        .font(.system(size: 12.5, weight: .semibold))
                    Spacer()
                    Text(showQR ? "收起" : "展开二维码")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Image(systemName: "chevron.down")
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                        .rotationEffect(.degrees(showQR ? 180 : 0))
                        .animation(.easeInOut(duration: 0.18), value: showQR)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)

            if showQR {
                VStack(spacing: 10) {
                    if snap.has_web_pwa && !model.effectiveWebUrl.isEmpty {
                        Picker("配对方式", selection: $qrModeWeb) {
                            Text("App 扫码").tag(false)
                            Text("网页应急").tag(true)
                        }
                        .pickerStyle(.segmented)
                        .labelsHidden()
                        .controlSize(.small)
                    }

                    let activeQrContent = (qrModeWeb && !model.effectiveWebUrl.isEmpty)
                        ? model.effectiveWebUrl
                        : model.effectivePairUri

                    Text(qrModeWeb
                        ? "手机浏览器直接扫码打开零安装 Web PWA 触控板（无需装 App）。"
                        : "在同局域网打开 Palm App 即可自动发现本机；或用 App 扫描下方二维码配对。")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                        .frame(maxWidth: .infinity, alignment: .leading)

                    if let qr = ServerModel.generateQRImage(from: activeQrContent) {
                        Image(nsImage: qr)
                            .interpolation(.none)
                            .resizable()
                            .scaledToFit()
                            .frame(width: 152, height: 152)
                            .padding(9)
                            .background(Color.white, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                            .shadow(color: .black.opacity(0.08), radius: 4, y: 1)
                    }

                    if snap.lan_ips.count > 1 {
                        Picker("网卡", selection: Binding(
                            get: { model.selectedIp },
                            set: { model.selectIp($0) }
                        )) {
                            ForEach(snap.lan_ips) { iface in
                                Text(iface.displayLabel).tag(iface.ip)
                            }
                        }
                        .pickerStyle(.menu)
                        .controlSize(.small)
                    } else if let first = snap.lan_ips.first {
                        Text("\(first.ip):\(snap.port)")
                            .font(.system(size: 11.5, design: .monospaced))
                            .foregroundStyle(.secondary)
                    }

                    HStack(spacing: 8) {
                        Button {
                            model.copyPairUri(activeQrContent)
                        } label: {
                            HStack(spacing: 5) {
                                Image(systemName: model.copiedToast ? "checkmark" : "doc.on.doc")
                                    .font(.system(size: 11.5, weight: .medium))
                                Text(model.copiedToast ? "已复制" : (qrModeWeb ? "复制网页链接" : "复制配对码"))
                            }
                        }
                        .buttonStyle(PalmActionButtonStyle(variant: .secondary, height: 28, expand: true))

                        Button {
                            model.rotateQr()
                        } label: {
                            HStack(spacing: 5) {
                                Image(systemName: "arrow.clockwise")
                                    .font(.system(size: 11.5, weight: .medium))
                                Text("刷新")
                            }
                        }
                        .buttonStyle(PalmActionButtonStyle(variant: .secondary, height: 28, expand: true))
                    }
                }
            }
        }
        .padding(12)
        .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func pairedDevicesCard(_ devices: [PairedDeviceView]) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("已配对设备")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(.secondary)
                Spacer()
                Text("\(devices.count)")
                    .font(.caption)
                    .foregroundStyle(.tertiary)
            }

            if devices.isEmpty {
                Text("暂无已配对手机")
                    .font(.caption)
                    .foregroundStyle(.tertiary)
                    .frame(maxWidth: .infinity, alignment: .center)
                    .padding(.vertical, 8)
            } else if devices.count > 4 {
                ScrollView(.vertical, showsIndicators: true) {
                    VStack(spacing: 6) {
                        ForEach(devices) { dev in
                            pairedDeviceRow(dev)
                        }
                    }
                }
                .frame(height: 176)
            } else {
                ForEach(devices) { dev in
                    pairedDeviceRow(dev)
                }
            }
        }
        .padding(12)
        .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private func pairedDeviceRow(_ dev: PairedDeviceView) -> some View {
        HStack(spacing: 8) {
            Image(systemName: platformSymbol(dev.platform))
                .font(.system(size: 13))
                .foregroundStyle(dev.connected ? .green : .secondary)
                .frame(width: 20)

            VStack(alignment: .leading, spacing: 1) {
                Text(dev.name)
                    .font(.system(size: 12.5, weight: .medium))
                    .lineLimit(1)
                Text(dev.connected ? "当前已连接" : relativeTime(dev.last_seen_at))
                    .font(.system(size: 10.5))
                    .foregroundStyle(dev.connected ? .green : .secondary)
            }

            Spacer()

            if armedRevokeId == dev.device_id {
                Button("确认移除") {
                    armedRevokeId = nil
                    model.revokeDevice(deviceId: dev.device_id)
                }
                .buttonStyle(PalmActionButtonStyle(variant: .destructive, height: 26, horizontalPadding: 10))
            } else {
                Button {
                    armedRevokeId = dev.device_id
                    Task {
                        try? await Task.sleep(nanoseconds: 3_000_000_000)
                        if armedRevokeId == dev.device_id { armedRevokeId = nil }
                    }
                } label: {
                    Image(systemName: "trash")
                        .font(.system(size: 12, weight: .medium))
                }
                .buttonStyle(PalmIconButtonStyle(size: 26, tint: .secondary, filled: false))
                .help("移除此设备配对")
            }
        }
        .padding(.vertical, 3)
    }

    // MARK: - Footer

    private var footerSection: some View {
        HStack(spacing: 12) {
            Button {
                onOpenSettings()
            } label: {
                HStack(spacing: 4) {
                    Label("偏好设置…", systemImage: "gearshape")
                        .font(.system(size: 12.5))
                    if model.updater.hasUnignoredUpdate {
                        Circle()
                            .fill(Color.blue)
                            .frame(width: 6, height: 6)
                    }
                }
            }
            .buttonStyle(.plain)
            .foregroundStyle(.secondary)

            Spacer()

            Button {
                switch model.updater.state {
                case .readyToInstall:
                    onOpenUpdatePrompt()
                case .downloading, .preparing:
                    onOpenSettings()
                default:
                    onOpenSettings()
                    model.checkForUpdates(manual: true)
                }
            } label: {
                switch model.updater.state {
                case .checking:
                    HStack(spacing: 4) {
                        ProgressView().controlSize(.mini)
                        Text("检查中…")
                            .font(.system(size: 12))
                    }
                case .downloading(_, let progress):
                    HStack(spacing: 4) {
                        ProgressView().controlSize(.mini)
                        Text("下载 \(Int(progress * 100))%")
                            .font(.system(size: 12))
                            .foregroundStyle(.blue)
                    }
                case .preparing:
                    HStack(spacing: 4) {
                        ProgressView().controlSize(.mini)
                        Text("校验中…")
                            .font(.system(size: 12))
                            .foregroundStyle(.blue)
                    }
                case .readyToInstall:
                    Text("安装更新")
                        .font(.system(size: 12.5, weight: .medium))
                        .foregroundStyle(.green)
                case .installing:
                    HStack(spacing: 4) {
                        ProgressView().controlSize(.mini)
                        Text("安装中…")
                            .font(.system(size: 12))
                            .foregroundStyle(.green)
                    }
                default:
                    Text(model.updater.hasUnignoredUpdate ? "有新版本" : "检查更新")
                        .font(.system(size: 12.5))
                        .foregroundStyle(model.updater.hasUnignoredUpdate ? Color.blue : Color.secondary)
                }
            }
            .buttonStyle(.plain)

            Button {
                model.shutdownAndQuit()
            } label: {
                Text("退出")
                    .font(.system(size: 12.5))
            }
            .buttonStyle(.plain)
            .foregroundStyle(.secondary)
        }
    }

    private func platformSymbol(_ platform: String) -> String {
        switch platform.lowercased() {
        case "android": return "smartphone"
        case "ios": return "iphone"
        default: return "display"
        }
    }

    private func relativeTime(_ unix: UInt64) -> String {
        guard unix > 0 else { return "已配对" }
        let date = Date(timeIntervalSince1970: TimeInterval(unix))
        let fmt = RelativeDateTimeFormatter()
        fmt.locale = Locale(identifier: "zh_CN")
        fmt.unitsStyle = .short
        return "最近连接 " + fmt.localizedString(for: date, relativeTo: Date())
    }
}
