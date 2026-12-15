import SwiftUI
import UIKit

struct RemoteSheet: View {
    let hostOs: String
    let clipboardEnabled: Bool
    let media: MediaState
    let pendingFileCount: Int
    let onCombo: ([String]) -> Void
    let onStartAppSwitcher: () -> Void
    let onKeyTap: (String) -> Void
    let onMedia: (MediaAction) -> Void
    let onPushClipboard: () -> Void
    let onPushAndPasteClipboard: () -> Void
    let onPullClipboard: () -> Void
    let onPushClipboardImage: (_ paste: Bool) -> Void
    let onOpenClipboardUrl: () -> Void
    let onOpenFileTransfer: () -> Void
    let onToggleOrientation: () -> Void
    let onDismiss: () -> Void

    @Environment(\.palmPalette) private var palette
    @State private var showFnKeys = false
    @State private var hasClipboardImage = false
    @State private var hasClipboardUrl = false

    private struct ShortcutItem: Identifiable {
        let id: String
        let title: String
        let badge: String
        let icon: String
        let keys: [String]
        let isAppSwitcher: Bool
    }

    private var isMac: Bool { hostOs.lowercased() == "macos" }

    private var shortcuts: [ShortcutItem] {
        let primaryMod = isMac ? "cmd" : "ctrl"
        let modSym = isMac ? "⌘" : "Ctrl"
        return [
            ShortcutItem(id: "copy", title: "复制", badge: "\(modSym)C", icon: "doc.on.doc", keys: [primaryMod, "c"], isAppSwitcher: false),
            ShortcutItem(id: "paste", title: "粘贴", badge: "\(modSym)V", icon: "doc.on.clipboard", keys: [primaryMod, "v"], isAppSwitcher: false),
            ShortcutItem(id: "undo", title: "撤销", badge: "\(modSym)Z", icon: "arrow.uturn.backward", keys: [primaryMod, "z"], isAppSwitcher: false),
            ShortcutItem(id: "all", title: "全选", badge: "\(modSym)A", icon: "selection.pin.in.out", keys: [primaryMod, "a"], isAppSwitcher: false),
            ShortcutItem(
                id: "search",
                title: "聚焦搜索",
                badge: isMac ? "⌘Space" : "Win",
                icon: "magnifyingglass",
                keys: isMac ? ["cmd", "space"] : ["cmd"],
                isAppSwitcher: false
            ),
            ShortcutItem(
                id: "switcher",
                title: "切换应用",
                badge: isMac ? "⌘Tab" : "Alt+Tab",
                icon: "square.grid.2x2",
                keys: isMac ? ["cmd", "tab"] : ["alt", "tab"],
                isAppSwitcher: true
            ),
            ShortcutItem(
                id: "screenshot",
                title: "截屏",
                badge: isMac ? "⇧⌘4" : "Win+⇧S",
                icon: "crop",
                keys: isMac ? ["cmd", "shift", "4"] : ["cmd", "shift", "s"],
                isAppSwitcher: false
            ),
            ShortcutItem(
                id: "lock",
                title: "锁屏",
                badge: isMac ? "⌃⌘Q" : "Win+L",
                icon: "lock",
                keys: isMac ? ["ctrl", "cmd", "q"] : ["cmd", "l"],
                isAppSwitcher: false
            ),
        ]
    }

    var body: some View {
        GeometryReader { geo in
            let isLandscape = geo.size.width > geo.size.height && geo.size.height < 520
            ScrollView {
                if isLandscape {
                    landscapeContent
                } else {
                    portraitContent
                }
            }
            .background(palette.surface.ignoresSafeArea())
        }
        .onAppear {
            refreshPasteboardHints()
        }
    }

    // MARK: - Portrait Layout

    private var portraitContent: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("快捷与遥控")
                    .font(.system(size: 17.5, weight: .semibold))
                    .foregroundColor(palette.textPrimary)
                Spacer()
                headerChip(icon: "rectangle.portrait.rotate", label: "横屏触控") {
                    onDismiss()
                    onToggleOrientation()
                }
            }

            // 2 x 4 Shortcuts
            shortcutGrid(compact: false)

            // Media & Display Deck
            mediaDeck(compact: false)

            // Bidirectional File Transfer quick card
            Button {
                onDismiss()
                onOpenFileTransfer()
            } label: {
                HStack(spacing: 12) {
                    Image(systemName: "arrow.up.arrow.down.circle.fill")
                        .font(.system(size: 20))
                        .foregroundColor(palette.accent)
                    VStack(alignment: .leading, spacing: 2) {
                        Text("文件互传")
                            .font(.system(size: 14.5, weight: .semibold))
                            .foregroundColor(palette.textPrimary)
                        Text(pendingFileCount > 0 ? "有 \(pendingFileCount) 个待接收文件" : "手机与电脑局域网高速互传")
                            .font(.system(size: 12))
                            .foregroundColor(pendingFileCount > 0 ? palette.accent : palette.textSecondary)
                    }
                    Spacer()
                    Image(systemName: "chevron.right")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundColor(palette.textMuted)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
                .background(palette.surfaceElevated)
                .clipShape(RoundedRectangle(cornerRadius: 15, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 15, style: .continuous)
                        .strokeBorder(palette.hairline, lineWidth: 1)
                )
            }
            .buttonStyle(.plain)

            // Clipboard Deck
            if clipboardEnabled {
                clipboardDeck(compact: false)
            }

            // Collapsible F1-F12 & Navigation Keys
            fnKeysDisclosure
        }
        .padding(.horizontal, 16)
        .padding(.top, 16)
        .padding(.bottom, 22)
    }

    // MARK: - Landscape Layout

    private var landscapeContent: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("快捷与遥控")
                    .font(.system(size: 15.5, weight: .semibold))
                    .foregroundColor(palette.textPrimary)
                Spacer()
                HStack(spacing: 8) {
                    headerChip(icon: "rectangle.portrait.rotate", label: "切竖屏") {
                        onDismiss()
                        onToggleOrientation()
                    }
                    headerChip(icon: nil, label: showFnKeys ? "收起 F 键" : "F1–F12", active: showFnKeys) {
                        withAnimation(.easeInOut(duration: 0.18)) {
                            showFnKeys.toggle()
                        }
                    }
                }
            }

            HStack(alignment: .top, spacing: 10) {
                shortcutGrid(compact: true)
                    .frame(maxWidth: .infinity)

                VStack(spacing: 8) {
                    mediaDeck(compact: true)
                    if clipboardEnabled {
                        clipboardDeck(compact: true)
                    }
                }
                .frame(maxWidth: .infinity)
            }

            if showFnKeys {
                fnKeysGrid
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 12)
        .padding(.bottom, 16)
    }

    // MARK: - Components

    private func shortcutGrid(compact: Bool) -> some View {
        let cols = Array(repeating: GridItem(.flexible(), spacing: compact ? 7 : 8), count: 4)
        return LazyVGrid(columns: cols, spacing: compact ? 7 : 8) {
            ForEach(shortcuts) { item in
                Button {
                    if item.isAppSwitcher {
                        onDismiss()
                        onStartAppSwitcher()
                    } else {
                        onCombo(item.keys)
                    }
                } label: {
                    VStack(spacing: compact ? 3 : 4) {
                        Image(systemName: item.icon)
                            .font(.system(size: compact ? 16 : 18, weight: .medium))
                            .foregroundColor(palette.textPrimary)
                        Text(item.title)
                            .font(.system(size: compact ? 11.5 : 12, weight: .medium))
                            .foregroundColor(palette.textPrimary)
                            .lineLimit(1)
                        if !compact {
                            Text(item.badge)
                                .font(.system(size: 10))
                                .foregroundColor(palette.textMuted)
                                .lineLimit(1)
                        }
                    }
                    .frame(maxWidth: .infinity)
                    .frame(height: compact ? 56 : 70)
                    .background(palette.surfaceElevated)
                    .clipShape(RoundedRectangle(cornerRadius: compact ? 12 : 14, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: compact ? 12 : 14, style: .continuous)
                            .strokeBorder(palette.hairline, lineWidth: 1)
                    )
                }
                .buttonStyle(.plain)
            }
        }
    }

    private func mediaDeck(compact: Bool) -> some View {
        let statusLine: String = {
            var parts: [String] = []
            if let title = media.title, !title.isEmpty {
                if let artist = media.artist, !artist.isEmpty, !compact {
                    parts.append("\(title) - \(artist)")
                } else {
                    parts.append(title)
                }
            } else if media.isPlaying {
                parts.append(media.appName ?? "正在播放")
            } else {
                parts.append("媒体与显示")
            }
            if media.muted {
                parts.append("静音")
            } else if let vol = media.volume {
                parts.append("\(vol)%")
            }
            return parts.joined(separator: " · ")
        }()

        let rowH: CGFloat = compact ? 34 : 40

        return VStack(alignment: .leading, spacing: compact ? 7 : 9) {
            HStack(spacing: 6) {
                Circle()
                    .fill(media.isPlaying ? palette.success : palette.textMuted)
                    .frame(width: 7, height: 7)
                Text(statusLine)
                    .font(.system(size: compact ? 11.5 : 12.5, weight: .medium))
                    .foregroundColor(media.isPlaying ? palette.textPrimary : palette.textSecondary)
                    .lineLimit(1)
                Spacer()
            }

            HStack(spacing: 6) {
                mediaPill(icon: "backward.fill", label: nil, height: rowH) { onMedia(.prev) }
                mediaPill(
                    icon: media.isPlaying ? "pause.fill" : "play.fill",
                    label: media.isPlaying ? "暂停" : "播放",
                    height: rowH,
                    emphasized: true,
                    active: media.isPlaying
                ) { onMedia(.playPause) }
                mediaPill(icon: "forward.fill", label: nil, height: rowH) { onMedia(.next) }
            }

            HStack(spacing: 5) {
                mediaPill(icon: "speaker.wave.1.fill", label: nil, height: rowH) { onMedia(.volDown) }
                mediaPill(
                    icon: media.muted ? "speaker.slash.fill" : "speaker.slash",
                    label: nil,
                    height: rowH,
                    active: media.muted,
                    activeColor: palette.warning
                ) { onMedia(.mute) }
                mediaPill(icon: "speaker.wave.3.fill", label: nil, height: rowH) { onMedia(.volUp) }
                mediaPill(icon: "sun.min.fill", label: nil, height: rowH) { onMedia(.brightDown) }
                mediaPill(icon: "sun.max.fill", label: nil, height: rowH) { onMedia(.brightUp) }
            }

            HStack(spacing: 6) {
                mediaPill(icon: "moon.zzz.fill", label: "关闭显示器", height: rowH) { onMedia(.displaySleep) }
                mediaPill(icon: "sun.max", label: "唤醒屏幕", height: rowH) { onMedia(.displayWake) }
            }
        }
        .padding(compact ? 10 : 12)
        .background(palette.surfaceElevated)
        .clipShape(RoundedRectangle(cornerRadius: 15, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 15, style: .continuous)
                .strokeBorder(palette.hairline, lineWidth: 1)
        )
    }

    private func clipboardDeck(compact: Bool) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            if !compact {
                Text("剪贴板同步")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(palette.textSecondary)
            }

            HStack(spacing: 7) {
                clipboardPill(icon: "doc.on.clipboard.fill", label: "发送并粘贴", emphasized: true, height: compact ? 36 : 40) {
                    onPushAndPasteClipboard()
                }
                if !compact {
                    clipboardPill(icon: "arrow.up.doc", label: "仅发送", emphasized: false, height: 40) {
                        onPushClipboard()
                    }
                }
                clipboardPill(icon: "arrow.down.doc", label: "获取", emphasized: false, height: compact ? 36 : 40) {
                    onPullClipboard()
                }
            }

            if hasClipboardImage || hasClipboardUrl {
                HStack(spacing: 7) {
                    if hasClipboardImage {
                        clipboardPill(icon: "photo", label: "发送剪贴板图片", emphasized: false, height: compact ? 34 : 38) {
                            onPushClipboardImage(true)
                        }
                    }
                    if hasClipboardUrl {
                        clipboardPill(icon: "safari", label: "打开剪贴板链接", emphasized: false, height: compact ? 34 : 38) {
                            onOpenClipboardUrl()
                        }
                    }
                }
            }
        }
        .padding(compact ? 10 : 12)
        .background(palette.surfaceElevated)
        .clipShape(RoundedRectangle(cornerRadius: 15, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 15, style: .continuous)
                .strokeBorder(palette.hairline, lineWidth: 1)
        )
    }

    private var fnKeysDisclosure: some View {
        VStack(spacing: 8) {
            Button {
                withAnimation(.easeInOut(duration: 0.18)) {
                    showFnKeys.toggle()
                }
            } label: {
                HStack {
                    Text("功能键与导航键（F1–F12 / Home / Del）")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundColor(palette.textSecondary)
                    Spacer()
                    Image(systemName: showFnKeys ? "chevron.up" : "chevron.down")
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundColor(palette.textMuted)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 11)
                .background(palette.surfaceElevated)
                .clipShape(RoundedRectangle(cornerRadius: 13, style: .continuous))
            }
            .buttonStyle(.plain)

            if showFnKeys {
                fnKeysGrid
            }
        }
    }

    private var fnKeysGrid: some View {
        let navKeys: [(String, String)] = [
            ("home", "Home"), ("end", "End"), ("pgup", "PgUp"), ("pgdn", "PgDn"), ("del", "Del"),
        ]
        return VStack(spacing: 6) {
            HStack(spacing: 5) {
                ForEach(navKeys, id: \.0) { item in
                    fnKeyPill(item.1) { onKeyTap(item.0) }
                }
            }
            HStack(spacing: 5) {
                ForEach(1...6, id: \.self) { n in
                    fnKeyPill("F\(n)") { onKeyTap("f\(n)") }
                }
            }
            HStack(spacing: 5) {
                ForEach(7...12, id: \.self) { n in
                    fnKeyPill("F\(n)") { onKeyTap("f\(n)") }
                }
            }
        }
        .padding(10)
        .background(palette.surfaceElevated)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(palette.hairline, lineWidth: 1)
        )
    }

    private func fnKeyPill(_ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label)
                .font(.system(size: 12, weight: .medium))
                .foregroundColor(palette.textPrimary)
                .frame(maxWidth: .infinity)
                .frame(height: 34)
                .background(palette.surface)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(palette.hairline, lineWidth: 1)
                )
        }
        .buttonStyle(.plain)
    }

    private func mediaPill(
        icon: String,
        label: String?,
        height: CGFloat,
        emphasized: Bool = false,
        active: Bool = false,
        activeColor: Color? = nil,
        action: @escaping () -> Void
    ) -> some View {
        let bg: Color = {
            if let activeColor, active { return activeColor.opacity(0.22) }
            if emphasized { return palette.accent }
            if active { return palette.accentSoft }
            return palette.surface
        }()
        let fg: Color = {
            if let activeColor, active { return activeColor }
            if emphasized { return .white }
            if active { return palette.accent }
            return palette.textPrimary
        }()

        return Button(action: action) {
            HStack(spacing: 5) {
                Image(systemName: icon)
                    .font(.system(size: 13.5, weight: .semibold))
                if let label {
                    Text(label)
                        .font(.system(size: 12.5, weight: .medium))
                        .lineLimit(1)
                }
            }
            .foregroundColor(fg)
            .frame(maxWidth: .infinity)
            .frame(height: height)
            .background(bg)
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    private func clipboardPill(
        icon: String,
        label: String,
        emphasized: Bool,
        height: CGFloat,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Image(systemName: icon)
                    .font(.system(size: 13, weight: .semibold))
                Text(label)
                    .font(.system(size: 12.5, weight: .semibold))
                    .lineLimit(1)
            }
            .foregroundColor(emphasized ? .white : palette.textPrimary)
            .frame(maxWidth: .infinity)
            .frame(height: height)
            .background(emphasized ? palette.accent : palette.surface)
            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    private func headerChip(
        icon: String?,
        label: String,
        active: Bool = false,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                if let icon {
                    Image(systemName: icon)
                        .font(.system(size: 12, weight: .semibold))
                }
                Text(label)
                    .font(.system(size: 12, weight: .semibold))
            }
            .foregroundColor(active ? palette.accent : palette.textPrimary)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(active ? palette.accentSoft : palette.surfaceElevated)
            .clipShape(Capsule())
        }
        .buttonStyle(.plain)
    }

    private func refreshPasteboardHints() {
        let pb = UIPasteboard.general
        hasClipboardImage = pb.hasImages
        if pb.hasURLs {
            hasClipboardUrl = true
            return
        }
        pb.detectPatterns(for: [\.probableWebURL]) { result in
            DispatchQueue.main.async {
                if case .success(let patterns) = result {
                    hasClipboardUrl = patterns.contains(\.probableWebURL)
                }
            }
        }
    }
}

// MARK: - Clipboard Image Encoder Helper (PNG <= 1.2 MB, or adaptive JPEG <= 1.8 MB)

enum ClipboardImageEncoder {
    static let maxPngBytes = 1_200_000
    static let maxJpegBytes = 1_800_000

    static func encode(_ image: UIImage) -> (mime: String, dataB64: String)? {
        if let png = image.pngData(), png.count <= maxPngBytes {
            return ("image/png", png.base64EncodedString())
        }
        for q in [CGFloat(0.85), 0.72, 0.58, 0.42] {
            if let jpg = image.jpegData(compressionQuality: q), jpg.count <= maxJpegBytes {
                return ("image/jpeg", jpg.base64EncodedString())
            }
        }
        // Downscale if ultra-high resolution still exceeds 1.8 MB
        var current = image
        for _ in 0..<3 {
            let newSize = CGSize(width: current.size.width * 0.7, height: current.size.height * 0.7)
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1.0
            let renderer = UIGraphicsImageRenderer(size: newSize, format: format)
            current = renderer.image { _ in
                current.draw(in: CGRect(origin: .zero, size: newSize))
            }
            if let jpg = current.jpegData(compressionQuality: 0.72), jpg.count <= maxJpegBytes {
                return ("image/jpeg", jpg.base64EncodedString())
            }
        }
        return nil
    }
}
