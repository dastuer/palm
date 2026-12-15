import SwiftUI

struct TouchpadScreen: View {
    @ObservedObject var coordinator: PalmCoordinator
    @ObservedObject var prefsStore: PrefsStore
    @ObservedObject var connection: PalmConnection
    @ObservedObject var discovery: BonjourDiscovery
    @ObservedObject var fileTransfer: FileTransferManager

    @Environment(\.palmPalette) private var palette

    @State private var dockCollapsed: Bool = false
    @State private var modDrawerOpen: Bool = false
    @State private var imeOpen: Bool = false
    @State private var showRemote: Bool = false
    @State private var showFileTransfer: Bool = false
    @State private var showSettings: Bool = false

    private var prefs: AppPrefs { prefsStore.prefs }
    private var isMacHost: Bool { connection.hostOs.lowercased() == "macos" }

    var body: some View {
        GeometryReader { geo in
            let isLandscape = geo.size.width > geo.size.height && geo.size.height < 600
            ZStack(alignment: .bottom) {
                palette.canvas.ignoresSafeArea()

                VStack(spacing: 0) {
                    if isLandscape {
                        landscapeLayout
                    } else {
                        portraitLayout
                    }

                    if imeOpen {
                        ImeInputOverlay(
                            liveMode: prefs.imeLiveMode,
                            clipboardEnabled: connection.clipboardEnabled,
                            modifiers: connection.modifiers,
                            isCompactLandscape: isLandscape,
                            onToggleLiveMode: { live in
                                prefsStore.updatePrefs { $0.imeLiveMode = live }
                            },
                            onTapModifier: { key, lock in
                                coordinator.cancelAppSwitcherIfActive()
                                coordinator.haptics.play(.tap)
                                connection.tapModifier(key, lock: lock)
                            },
                            onKeyTap: { key in
                                coordinator.haptics.play(.tap)
                                connection.sendKeyTap(key)
                            },
                            onSendText: { text in
                                connection.sendText(text)
                            },
                            onBackspace: {
                                coordinator.haptics.play(.tap)
                                connection.sendBackspace(count: 1)
                            },
                            onPastePhoneClipboard: {
                                coordinator.haptics.play(.tap)
                                coordinator.pushPhoneClipboard(paste: true)
                            },
                            onClose: {
                                imeOpen = false
                            }
                        )
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                    }
                }

                // Ephemeral Toast Overlay
                if let toast = coordinator.toastMessage {
                    toastBanner(text: toast)
                        .padding(.bottom, imeOpen ? 10 : (isLandscape ? 58 : 74))
                        .transition(.opacity.combined(with: .move(edge: .bottom)))
                        .allowsHitTesting(false)
                }
            }
            .animation(.easeOut(duration: 0.18), value: imeOpen)
            .animation(.easeOut(duration: 0.18), value: coordinator.toastMessage)
            .animation(.easeOut(duration: 0.18), value: modDrawerOpen)
        }
        .sheet(isPresented: $coordinator.showConnectSheet) {
            ConnectSheet(
                connection: connection,
                discovery: discovery,
                prefsStore: prefsStore,
                onDismiss: { coordinator.showConnectSheet = false }
            )
            .presentationDetents([.large])
            .presentationDragIndicator(.visible)
            .palmThemed()
        }
        .sheet(isPresented: $showRemote) {
            RemoteSheet(
                hostOs: connection.hostOs,
                clipboardEnabled: connection.clipboardEnabled,
                media: connection.media,
                pendingFileCount: fileTransfer.pendingOfferCount,
                onCombo: { keys in
                    coordinator.haptics.play(.tap)
                    connection.sendCombo(keys)
                },
                onStartAppSwitcher: {
                    showRemote = false
                    coordinator.haptics.play(.threeFinger)
                    connection.startAppSwitcher(forward: true, persistent: true)
                },
                onKeyTap: { key in
                    coordinator.haptics.play(.tap)
                    connection.sendKeyTap(key)
                },
                onMedia: { action in
                    coordinator.haptics.play(.tap)
                    connection.sendMedia(action)
                },
                onPushClipboard: {
                    coordinator.haptics.play(.tap)
                    coordinator.pushPhoneClipboard(paste: false)
                },
                onPushAndPasteClipboard: {
                    coordinator.haptics.play(.tap)
                    coordinator.pushPhoneClipboard(paste: true)
                },
                onPullClipboard: {
                    coordinator.haptics.play(.tap)
                    coordinator.pullHostClipboard()
                },
                onPushClipboardImage: { paste in
                    coordinator.haptics.play(.tap)
                    coordinator.pushClipboardImage(paste: paste)
                },
                onOpenClipboardUrl: {
                    coordinator.haptics.play(.tap)
                    coordinator.openClipboardUrl()
                },
                onOpenFileTransfer: {
                    showRemote = false
                    openFileTransfer()
                },
                onToggleOrientation: {
                    showRemote = false
                    coordinator.toggleQuickOrientation()
                },
                onDismiss: { showRemote = false }
            )
            .presentationDetents([.medium, .large])
            .presentationDragIndicator(.visible)
            .palmThemed()
        }
        .sheet(isPresented: $showFileTransfer) {
            FileTransferSheet(
                manager: fileTransfer,
                connection: connection,
                onChooseComputer: {
                    showFileTransfer = false
                    openConnect()
                },
                onDismiss: { showFileTransfer = false }
            )
            .presentationDetents([.large])
            .presentationDragIndicator(.visible)
            .palmThemed()
        }
        .sheet(isPresented: $showSettings) {
            SettingsView(
                prefsStore: prefsStore,
                connection: connection,
                onDismiss: { showSettings = false }
            )
            .presentationDetents([.large])
            .presentationDragIndicator(.visible)
            .palmThemed()
        }
        .onChange(of: connection.state) { newState in
            if case .pendingApproval = newState {
                coordinator.showConnectSheet = true
            }
        }
    }

    // MARK: - Portrait Layout

    private var portraitLayout: some View {
        VStack(spacing: 10) {
            // 1. Minimalist Top Bar
            HStack(spacing: 8) {
                connectionStatusPill
                Spacer(minLength: 4)
                topIconButton(
                    systemName: "arrow.up.arrow.down",
                    label: "文件互传",
                    showBadge: fileTransfer.pendingOfferCount > 0 || fileTransfer.activeTransfer != nil,
                    action: openFileTransfer
                )
                topIconButton(
                    systemName: "square.grid.2x2",
                    label: "快捷与遥控",
                    action: openRemote
                )
                topIconButton(
                    systemName: "slider.horizontal.3",
                    label: "设置",
                    action: openSettings
                )
            }

            // 2. Priority Banners (Active Transfer > Incoming Offer, Host Warning)
            if !imeOpen {
                if let active = fileTransfer.activeTransfer {
                    activeTransferBanner(active)
                } else if let offer = fileTransfer.bannerOffer {
                    incomingFileOfferBanner(offer)
                }
            }

            if connection.state.isConnected && (!connection.hostTrusted || connection.hostPaused) {
                hostWarningBanner(isPause: connection.hostPaused && connection.hostTrusted)
            }

            // 3. Expansive Touchpad Surface
            ZStack {
                TouchpadSurfaceView(
                    engine: coordinator.engine,
                    isHighlighted: coordinator.isDragging || connection.appSwitcherActive,
                    cornerRadius: 22
                )

                // Top-center status pill: App Switcher OR Gesture HUD
                VStack {
                    if connection.appSwitcherActive {
                        appSwitcherStatusPill
                    } else if let hud = coordinator.hudMessage {
                        gestureHudPill(hud)
                    }
                    Spacer()
                }
                .padding(.top, 14)

                // Bottom-center dismissible onboarding pill
                if !prefs.onboardingDismissed && !imeOpen {
                    VStack {
                        Spacer()
                        onboardingPill(compact: false)
                            .padding(16)
                    }
                }

                // Bottom-trailing floating expand pill in Zen mode
                if dockCollapsed && !imeOpen {
                    VStack {
                        Spacer()
                        HStack {
                            Spacer()
                            Button {
                                dockCollapsed = false
                            } label: {
                                Image(systemName: "chevron.up")
                                    .font(.system(size: 14, weight: .semibold))
                                    .foregroundColor(palette.textSecondary)
                                    .frame(width: 36, height: 36)
                                    .background(palette.surface.opacity(0.92))
                                    .clipShape(Circle())
                                    .overlay(Circle().strokeBorder(palette.hairline, lineWidth: 1))
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel("展开工具栏")
                            .padding(12)
                        }
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            // 4. Optional Compact 48pt Click Bar (Left | Right)
            if prefs.showClickBar && !imeOpen {
                CompactClickBarView(
                    onButton: { btn, down in
                        coordinator.handleClickBarButton(btn, down: down)
                    },
                    height: 48
                )
            }

            // 5. Collapsible Bottom Dock
            if !dockCollapsed && !imeOpen {
                HStack(spacing: 6) {
                    ForEach(ModKey.allCases, id: \.self) { key in
                        ModifierChipView(
                            symbol: key.symbol,
                            state: connection.modifiers.state(for: key),
                            expand: true,
                            onAction: { lock in
                                coordinator.cancelAppSwitcherIfActive()
                                coordinator.haptics.play(.tap)
                                connection.tapModifier(key, lock: lock)
                            }
                        )
                    }

                    if connection.clipboardEnabled {
                        clipboardDockButton
                    }

                    Button {
                        openIme()
                    } label: {
                        Image(systemName: "keyboard")
                            .font(.system(size: 16, weight: .semibold))
                            .foregroundColor(.white)
                            .frame(height: 34)
                            .padding(.horizontal, 13)
                            .background(palette.accent)
                            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("输入法")

                    Button {
                        dockCollapsed = true
                    } label: {
                        Image(systemName: "chevron.down")
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundColor(palette.textMuted)
                            .frame(width: 30, height: 34)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("收起工具栏")
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 7)
                .background(palette.surface)
                .clipShape(RoundedRectangle(cornerRadius: 18, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 18, style: .continuous)
                        .strokeBorder(palette.hairline, lineWidth: 1)
                )
            }
        }
        .padding(.horizontal, 12)
        .padding(.top, 6)
        .padding(.bottom, imeOpen ? 6 : 10)
    }

    // MARK: - Landscape Layout

    private var landscapeLayout: some View {
        HStack(spacing: 8) {
            // Left / Main Expansive Touchpad Column
            VStack(spacing: 6) {
                ZStack {
                    TouchpadSurfaceView(
                        engine: coordinator.engine,
                        isHighlighted: coordinator.isDragging || connection.appSwitcherActive,
                        cornerRadius: 16
                    )

                    // Top-center floating overlay stack (never shrinks trackpad)
                    VStack(spacing: 6) {
                        if connection.appSwitcherActive {
                            appSwitcherStatusPill
                        } else if let hud = coordinator.hudMessage {
                            gestureHudPill(hud)
                        }

                        if !imeOpen {
                            if let active = fileTransfer.activeTransfer {
                                activeTransferBanner(active)
                            } else if let offer = fileTransfer.bannerOffer {
                                incomingFileOfferBanner(offer)
                            }
                        }

                        if connection.state.isConnected && (!connection.hostTrusted || connection.hostPaused) {
                            hostWarningBanner(isPause: connection.hostPaused && connection.hostTrusted)
                        }

                        Spacer()
                    }
                    .frame(maxWidth: 460)
                    .padding(.top, 8)
                    .padding(.horizontal, 12)

                    // On-demand floating Modifier + Quick Clipboard capsule beside right rail
                    if modDrawerOpen && !dockCollapsed && !imeOpen {
                        HStack {
                            Spacer()
                            HStack(spacing: 6) {
                                ForEach(ModKey.allCases, id: \.self) { key in
                                    ModifierChipView(
                                        symbol: key.symbol,
                                        state: connection.modifiers.state(for: key),
                                        minWidth: 36,
                                        onAction: { lock in
                                            coordinator.cancelAppSwitcherIfActive()
                                            coordinator.haptics.play(.tap)
                                            connection.tapModifier(key, lock: lock)
                                        }
                                    )
                                }

                                if connection.clipboardEnabled {
                                    clipboardDrawerButton
                                }

                                Button {
                                    modDrawerOpen = false
                                } label: {
                                    Image(systemName: "xmark")
                                        .font(.system(size: 11.5, weight: .semibold))
                                        .foregroundColor(palette.textMuted)
                                        .frame(width: 26, height: 26)
                                }
                                .buttonStyle(.plain)
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 6)
                            .background(palette.surface.opacity(0.96))
                            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 14, style: .continuous)
                                    .strokeBorder(palette.accent.opacity(0.45), lineWidth: 1)
                            )
                            .padding(.trailing, 10)
                        }
                    }

                    // Bottom-center compact onboarding tip
                    if !prefs.onboardingDismissed && !imeOpen {
                        VStack {
                            Spacer()
                            onboardingPill(compact: true)
                                .padding(.horizontal, 12)
                                .padding(.bottom, 10)
                        }
                    }

                    // Top-trailing expand pill when right rail is collapsed
                    if dockCollapsed && !imeOpen {
                        VStack {
                            HStack {
                                Spacer()
                                landscapeExpandPill
                                    .padding(10)
                            }
                            Spacer()
                        }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)

                // Single bottom bar in landscape
                if !dockCollapsed && !imeOpen {
                    if prefs.showGestureBar {
                        LandscapeBottomBarView(
                            onButton: { btn, down in
                                coordinator.handleClickBarButton(btn, down: down)
                            },
                            onGestureSwipe: { dir in
                                coordinator.handleGestureRailSwipe(dir)
                            },
                            onRailTap: {
                                coordinator.haptics.play(.threeFinger)
                                connection.startAppSwitcher(forward: true, persistent: true)
                            }
                        )
                    } else if prefs.showClickBar {
                        CompactClickBarView(
                            onButton: { btn, down in
                                coordinator.handleClickBarButton(btn, down: down)
                            },
                            height: 44
                        )
                    }
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)

            // Right Slim 52pt Core Rail
            if !dockCollapsed && !imeOpen {
                landscapeRightRail
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
    }

    private var landscapeRightRail: some View {
        let summary = landscapeStatusSummary()
        let hasActiveMod = connection.modifiers.anyActive

        return VStack(spacing: 6) {
            // 1. Pinned Top: Connection Status Button
            Button {
                openConnect()
            } label: {
                VStack(spacing: 3) {
                    Circle()
                        .fill(summary.color)
                        .frame(width: 8, height: 8)
                    Text(summary.label)
                        .font(.system(size: 9.5, weight: .medium))
                        .foregroundColor(palette.textSecondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 6)
                .padding(.horizontal, 2)
                .background(palette.surfaceElevated)
                .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
            }
            .buttonStyle(.plain)

            // 2. Centered Scrollable Core Controls
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 6) {
                    landscapeRailIconButton(
                        systemName: "keyboard",
                        label: "输入法",
                        emphasized: true,
                        action: openIme
                    )

                    landscapeRailIconButton(
                        systemName: "square.grid.2x2",
                        label: "快捷与遥控",
                        action: openRemote
                    )

                    Button {
                        modDrawerOpen.toggle()
                    } label: {
                        Text(isMacHost ? "⌘" : "Ctrl")
                            .font(.system(size: isMacHost ? 16 : 11.5, weight: .semibold))
                            .foregroundColor(
                                hasActiveMod ? .white : (modDrawerOpen ? palette.accent : palette.textPrimary)
                            )
                            .frame(maxWidth: .infinity)
                            .frame(height: 38)
                            .background(
                                hasActiveMod ? palette.accent : (modDrawerOpen ? palette.accentSoft : palette.surfaceElevated)
                            )
                            .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 11, style: .continuous)
                                    .strokeBorder(
                                        modDrawerOpen && !hasActiveMod ? palette.accent.opacity(0.55) : Color.clear,
                                        lineWidth: 1
                                    )
                            )
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("修饰键")

                    landscapeRailIconButton(
                        systemName: "arrow.up.arrow.down",
                        label: "文件互传",
                        showBadge: fileTransfer.pendingOfferCount > 0 || fileTransfer.activeTransfer != nil,
                        action: openFileTransfer
                    )

                    landscapeRailIconButton(
                        systemName: "slider.horizontal.3",
                        label: "设置",
                        action: openSettings
                    )
                }
            }
            .frame(maxHeight: .infinity)

            // 3. Pinned Bottom: Collapse Rail
            Button {
                modDrawerOpen = false
                dockCollapsed = true
            } label: {
                Image(systemName: "chevron.right")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundColor(palette.textMuted)
                    .frame(maxWidth: .infinity)
                    .frame(height: 28)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("收起侧边栏")
        }
        .padding(.horizontal, 5)
        .padding(.vertical, 6)
        .frame(width: 52)
        .frame(maxHeight: .infinity)
        .background(palette.surface)
        .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(palette.hairline, lineWidth: 1)
        )
    }

    private var landscapeExpandPill: some View {
        let summary = landscapeStatusSummary()
        return Button {
            dockCollapsed = false
        } label: {
            HStack(spacing: 6) {
                Circle()
                    .fill(summary.color)
                    .frame(width: 7, height: 7)
                if case .connected(_, _, let rtt) = connection.state, rtt > 0 {
                    Text("\(rtt)ms")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundColor(palette.textSecondary)
                }
                Image(systemName: "chevron.left")
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundColor(palette.textPrimary)
            }
            .padding(.horizontal, 10)
            .frame(height: 34)
            .background(palette.surface.opacity(0.92))
            .clipShape(Capsule())
            .overlay(Capsule().strokeBorder(palette.hairline, lineWidth: 1))
        }
        .buttonStyle(.plain)
    }

    // MARK: - Subcomponents

    private var connectionStatusPill: some View {
        let info = portraitStatusInfo()
        return Button {
            openConnect()
        } label: {
            HStack(spacing: 8) {
                Circle()
                    .fill(info.dotColor)
                    .frame(width: 8, height: 8)
                Text(info.title)
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundColor(palette.textPrimary)
                    .lineLimit(1)
                if let badge = info.badge {
                    Text(badge)
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundColor(info.badgeColor)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(info.badgeColor.opacity(0.14))
                        .clipShape(Capsule())
                }
            }
            .padding(.horizontal, 12)
            .frame(height: 38)
            .background(palette.surface)
            .clipShape(Capsule())
            .overlay(Capsule().strokeBorder(palette.hairline, lineWidth: 1))
        }
        .buttonStyle(.plain)
    }

    private func topIconButton(
        systemName: String,
        label: String,
        showBadge: Bool = false,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            ZStack(alignment: .topTrailing) {
                Image(systemName: systemName)
                    .font(.system(size: 16, weight: .medium))
                    .foregroundColor(palette.textPrimary)
                    .frame(width: 38, height: 38)
                    .background(palette.surface)
                    .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 12, style: .continuous)
                            .strokeBorder(palette.hairline, lineWidth: 1)
                    )

                if showBadge {
                    Circle()
                        .fill(palette.accent)
                        .frame(width: 7, height: 7)
                        .padding(.top, 5)
                        .padding(.trailing, 5)
                }
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }

    private func landscapeRailIconButton(
        systemName: String,
        label: String,
        emphasized: Bool = false,
        showBadge: Bool = false,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            ZStack(alignment: .topTrailing) {
                Image(systemName: systemName)
                    .font(.system(size: 16, weight: .medium))
                    .foregroundColor(emphasized ? .white : palette.textPrimary)
                    .frame(maxWidth: .infinity)
                    .frame(height: emphasized ? 42 : 38)
                    .background(emphasized ? palette.accent : palette.surfaceElevated)
                    .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))

                if showBadge {
                    Circle()
                        .fill(emphasized ? Color.white : palette.accent)
                        .frame(width: 7, height: 7)
                        .padding(.top, 5)
                        .padding(.trailing, 6)
                }
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }

    private var clipboardDockButton: some View {
        Image(systemName: "doc.on.clipboard")
            .font(.system(size: 15, weight: .medium))
            .foregroundColor(palette.textPrimary)
            .frame(width: 40, height: 34)
            .background(palette.surfaceElevated)
            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
            .contentShape(Rectangle())
            .onTapGesture {
                coordinator.cancelAppSwitcherIfActive()
                coordinator.haptics.play(.tap)
                coordinator.pushPhoneClipboard(paste: false)
            }
            .onLongPressGesture(minimumDuration: 0.4) {
                coordinator.cancelAppSwitcherIfActive()
                coordinator.haptics.play(.tap)
                coordinator.pullHostClipboard()
            }
            .accessibilityLabel("剪贴板同步（点按发送，长按获取）")
    }

    private var clipboardDrawerButton: some View {
        Image(systemName: "doc.on.clipboard")
            .font(.system(size: 15, weight: .medium))
            .foregroundColor(palette.textPrimary)
            .frame(width: 38, height: 34)
            .background(palette.surfaceElevated)
            .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
            .contentShape(Rectangle())
            .onTapGesture {
                coordinator.cancelAppSwitcherIfActive()
                coordinator.haptics.play(.tap)
                coordinator.pushPhoneClipboard(paste: false)
                modDrawerOpen = false
            }
            .onLongPressGesture(minimumDuration: 0.4) {
                coordinator.cancelAppSwitcherIfActive()
                coordinator.haptics.play(.tap)
                coordinator.pullHostClipboard()
                modDrawerOpen = false
            }
    }

    private var appSwitcherStatusPill: some View {
        HStack(spacing: 6) {
            Text(isMacHost ? "⌘" : "Alt")
                .font(.system(size: 12, weight: .semibold))
                .foregroundColor(palette.accent)
            Text("左右滑切换 · 轻点确认")
                .font(.system(size: 12, weight: .medium))
                .foregroundColor(palette.textPrimary)
                .lineLimit(1)
            Button {
                connection.cancelAppSwitcher()
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 10.5, weight: .bold))
                    .foregroundColor(palette.textSecondary)
                    .frame(width: 22, height: 22)
                    .background(palette.surfaceElevated)
                    .clipShape(Circle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel("取消切换")
        }
        .padding(.leading, 12)
        .padding(.trailing, 6)
        .padding(.vertical, 5)
        .background(palette.surface.opacity(0.94))
        .clipShape(Capsule())
        .overlay(Capsule().strokeBorder(palette.accent.opacity(0.55), lineWidth: 1))
    }

    private func gestureHudPill(_ message: String) -> some View {
        Text(message)
            .font(.system(size: 12.5, weight: .medium))
            .foregroundColor(palette.textPrimary)
            .padding(.horizontal, 14)
            .padding(.vertical, 6)
            .background(palette.surface.opacity(0.94))
            .clipShape(Capsule())
            .overlay(Capsule().strokeBorder(palette.hairline, lineWidth: 1))
            .transition(.opacity)
    }

    private func onboardingPill(compact: Bool) -> some View {
        Button {
            prefsStore.updatePrefs { $0.onboardingDismissed = true }
        } label: {
            if compact {
                Text("轻点左键 · 双指滚动 / 右键 · 三指手势（轻触隐藏）")
                    .font(.system(size: 11.5))
                    .foregroundColor(palette.textSecondary)
                    .lineLimit(1)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 7)
                    .background(palette.surface.opacity(0.88))
                    .clipShape(Capsule())
                    .overlay(Capsule().strokeBorder(palette.hairline, lineWidth: 1))
            } else {
                VStack(spacing: 4) {
                    Text("轻点左键 · 双指滚动 / 右键 · 三指轻点与上下左右手势")
                        .font(.system(size: 12))
                        .foregroundColor(palette.textSecondary)
                        .multilineTextAlignment(.center)
                    Text("轻触即可隐藏提示")
                        .font(.system(size: 11))
                        .foregroundColor(palette.textMuted)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 11)
                .background(palette.surface.opacity(0.88))
                .clipShape(RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(palette.hairline, lineWidth: 1)
                )
            }
        }
        .buttonStyle(.plain)
    }

    private func activeTransferBanner(_ transfer: ActiveTransferProgress) -> some View {
        let dirLabel = transfer.direction == .upload ? "正在发送到电脑" : "正在保存到手机"
        let speed = ProtocolV2.formatSpeed(transfer.bytesPerSec)
        let pct = transfer.fraction.map { "\(Int($0 * 100))%" } ?? ""
        let rightLabel = [pct, speed].filter { !$0.isEmpty }.joined(separator: " · ")

        return Button {
            openFileTransfer()
        } label: {
            VStack(spacing: 5) {
                HStack(spacing: 8) {
                    Text("\(dirLabel) · \(transfer.fileName)")
                        .font(.system(size: 12, weight: .medium))
                        .foregroundColor(palette.textPrimary)
                        .lineLimit(1)
                    Spacer()
                    if !rightLabel.isEmpty {
                        Text(rightLabel)
                            .font(.system(size: 11.5, weight: .semibold))
                            .foregroundColor(palette.accent)
                    }
                }
                if let fraction = transfer.fraction {
                    ProgressView(value: fraction)
                        .tint(palette.accent)
                } else {
                    ProgressView()
                        .tint(palette.accent)
                }
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(palette.accentSoft)
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(palette.accent.opacity(0.35), lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
    }

    private func incomingFileOfferBanner(_ offer: HostFileOfferItem) -> some View {
        HStack(spacing: 10) {
            Image(systemName: "arrow.down.doc")
                .font(.system(size: 15, weight: .semibold))
                .foregroundColor(palette.accent)
                .frame(width: 30, height: 30)
                .background(palette.accentSoft)
                .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))

            VStack(alignment: .leading, spacing: 2) {
                Text("电脑发来文件")
                    .font(.system(size: 11, weight: .semibold))
                    .foregroundColor(palette.accent)
                Text("\(offer.name) (\(ProtocolV2.formatBytes(offer.size)))")
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundColor(palette.textPrimary)
                    .lineLimit(1)
            }
            .contentShape(Rectangle())
            .onTapGesture { openFileTransfer() }

            Spacer(minLength: 4)

            Button {
                coordinator.haptics.play(.tap)
                fileTransfer.downloadOffer(id: offer.id)
            } label: {
                Text("保存")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(.white)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 6)
                    .background(palette.accent)
                    .clipShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
            }
            .buttonStyle(.plain)

            Button {
                fileTransfer.dismissBanner()
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundColor(palette.textMuted)
                    .frame(width: 24, height: 24)
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(palette.surface.opacity(0.96))
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(palette.accent.opacity(0.45), lineWidth: 1)
        )
    }

    private func hostWarningBanner(isPause: Bool) -> some View {
        HStack(spacing: 8) {
            Image(systemName: isPause ? "pause.circle" : "exclamationmark.triangle")
                .font(.system(size: 15, weight: .semibold))
                .foregroundColor(palette.warning)
            Text(isPause ? "电脑端已暂停接收触控输入" : "电脑端尚未授予辅助功能权限，触控暂不可用")
                .font(.system(size: 12, weight: .medium))
                .foregroundColor(palette.textPrimary)
                .lineLimit(2)
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(palette.warning.opacity(0.14))
        .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .strokeBorder(palette.warning.opacity(0.35), lineWidth: 1)
        )
    }

    private func toastBanner(text: String) -> some View {
        Text(text)
            .font(.system(size: 13, weight: .medium))
            .foregroundColor(palette.textPrimary)
            .multilineTextAlignment(.center)
            .padding(.horizontal, 16)
            .padding(.vertical, 10)
            .background(palette.surface.opacity(0.96))
            .clipShape(Capsule())
            .overlay(Capsule().strokeBorder(palette.hairline, lineWidth: 1))
            .shadow(color: Color.black.opacity(0.22), radius: 8, y: 3)
            .padding(.horizontal, 24)
    }

    // MARK: - Navigation & Status Helpers

    private func openConnect() {
        coordinator.cancelAppSwitcherIfActive()
        imeOpen = false
        coordinator.showConnectSheet = true
    }

    private func openFileTransfer() {
        coordinator.cancelAppSwitcherIfActive()
        imeOpen = false
        showFileTransfer = true
        fileTransfer.refreshOffers()
    }

    private func openRemote() {
        coordinator.cancelAppSwitcherIfActive()
        imeOpen = false
        showRemote = true
    }

    private func openSettings() {
        coordinator.cancelAppSwitcherIfActive()
        imeOpen = false
        showSettings = true
    }

    private func openIme() {
        coordinator.cancelAppSwitcherIfActive()
        modDrawerOpen = false
        imeOpen = true
    }

    private func portraitStatusInfo() -> (dotColor: Color, title: String, badge: String?, badgeColor: Color) {
        switch connection.state {
        case .connected(_, let hostName, let rtt):
            if !connection.hostTrusted {
                return (palette.warning, hostName, "需权限", palette.warning)
            }
            if connection.hostPaused {
                return (palette.warning, hostName, "已暂停", palette.warning)
            }
            let badge = rtt > 0 ? "\(rtt)ms" : "已连接"
            return (palette.success, hostName, badge, palette.success)
        case .connecting(let label):
            return (palette.accent, "连接 \(label)…", nil, palette.accent)
        case .pendingApproval(let hostName, _, _, _):
            return (palette.accent, "等待 \(hostName) 确认", nil, palette.accent)
        case .busy:
            return (palette.danger, "电脑被占用", nil, palette.danger)
        case .offline:
            return (palette.danger, "连接已断开", "重连", palette.danger)
        case .idle:
            return (palette.textMuted, "连接电脑", nil, palette.textMuted)
        }
    }

    private func landscapeStatusSummary() -> (color: Color, label: String) {
        switch connection.state {
        case .connected(_, _, let rtt):
            if !connection.hostTrusted {
                return (palette.warning, "权限")
            }
            if connection.hostPaused {
                return (palette.warning, "暂停")
            }
            return (palette.success, rtt > 0 ? "\(rtt)ms" : "已连")
        case .connecting:
            return (palette.accent, "连接")
        case .pendingApproval:
            return (palette.accent, "配对")
        case .busy:
            return (palette.danger, "占用")
        case .offline:
            return (palette.danger, "离线")
        case .idle:
            return (palette.textMuted, "未连")
        }
    }
}
