import Combine
import SwiftUI
import UIKit

// MARK: - AppDelegate (iOS 16+ Orientation Mask Control)

final class PalmAppDelegate: NSObject, UIApplicationDelegate {
    static var orientationLock: UIInterfaceOrientationMask = .allButUpsideDown

    func application(
        _ application: UIApplication,
        supportedInterfaceOrientationsFor window: UIWindow?
    ) -> UIInterfaceOrientationMask {
        Self.orientationLock
    }

    @MainActor
    static func applyOrientationMode(_ mode: OrientationMode) {
        let isPad = UIDevice.current.userInterfaceIdiom == .pad
        let mask: UIInterfaceOrientationMask
        switch mode {
        case .auto:
            mask = isPad ? .all : .allButUpsideDown
        case .landscape:
            mask = .landscape
        case .portrait:
            mask = .portrait
        }

        orientationLock = mask

        for scene in UIApplication.shared.connectedScenes {
            guard let windowScene = scene as? UIWindowScene else { continue }
            for window in windowScene.windows {
                window.rootViewController?.setNeedsUpdateOfSupportedInterfaceOrientations()
            }
            let prefs = UIWindowScene.GeometryPreferences.iOS(interfaceOrientations: mask)
            windowScene.requestGeometryUpdate(prefs) { _ in }
        }
    }
}

// MARK: - PalmCoordinator

@MainActor
final class PalmCoordinator: ObservableObject {
    let prefsStore: PrefsStore
    let connection: PalmConnection
    let discovery: BonjourDiscovery
    let fileTransfer: FileTransferManager
    let haptics: HapticsManager
    let engine: GestureEngine

    @Published var isDragging: Bool = false
    @Published var hudMessage: String?
    @Published var toastMessage: String?
    @Published var showConnectSheet: Bool = false
    @Published var themeMode: ThemeMode = .system

    private var cancellables = Set<AnyCancellable>()
    private var hudTask: Task<Void, Never>?
    private var toastTask: Task<Void, Never>?
    private var consumedSwitcherButtons: Set<MouseBtn> = []
    private var currentScenePhase: ScenePhase = .active

    init() {
        let store = PrefsStore()
        let conn = PalmConnection(prefsStore: store)
        let disc = BonjourDiscovery()
        let ft = FileTransferManager(connection: conn)
        let hap = HapticsManager()

        self.prefsStore = store
        self.connection = conn
        self.discovery = disc
        self.fileTransfer = ft
        self.haptics = hap

        // Create engine with initial no-op closures, then bind self cleanly.
        self.engine = GestureEngine(sendBinary: { _ in })

        self.engine.sendBinary = { [weak conn] data in
            conn?.sendBinary(data)
        }
        self.engine.sendMoveQ4 = { [weak conn] dxQ4, dyQ4 in
            conn?.sendMoveQ4(dxQ4: dxQ4, dyQ4: dyQ4)
        }
        self.engine.onMoveStop = { [weak conn] in
            conn?.sendMoveStop()
        }
        self.engine.onHaptic = { [weak hap] cue in
            hap?.play(cue)
        }
        self.engine.onDragChanged = { [weak self] dragging in
            self?.isDragging = dragging
        }
        self.engine.onGestureHud = { [weak self] text in
            self?.showHud(text)
        }
        self.engine.onFirstTouch = { [weak store] in
            guard let store, !store.prefs.onboardingDismissed else { return }
            store.updatePrefs { $0.onboardingDismissed = true }
        }
        self.engine.onSingleClickCompleted = { [weak conn] in
            conn?.clearStickyModifiers()
        }
        self.engine.onThreeFingerLookUp = { [weak self] in
            guard let self else { return }
            if self.connection.hostOs.lowercased() == "macos" {
                self.connection.sendCombo(["ctrl", "cmd", "d"])
            } else {
                self.connection.sendKeyTap("space")
            }
            self.showHud("查询与预览")
        }
        self.engine.onThreeFingerOpenSwitcher = { [weak self] in
            guard let self else { return }
            self.connection.startAppSwitcher(forward: true, persistent: true)
        }
        self.engine.onThreeFingerSwipe = { [weak self] dir in
            guard let self else { return }
            let action = self.connection.hostPrefs.action(for: dir)
            self.showHud(GestureActionCatalog.hudLabel(for: action))
        }
        self.engine.shouldThreeFingerOpenSwitcher = { [weak conn] dir in
            guard let conn else { return false }
            return conn.hostPrefs.action(for: dir) == "app_switcher"
        }
        self.engine.shouldThreeFingerAppSwitch = { [weak conn] dir in
            guard let conn else { return nil }
            switch conn.hostPrefs.action(for: dir) {
            case "app_next": return true
            case "app_prev": return false
            default: return nil
            }
        }
        self.engine.onThreeFingerAppSwitchStart = { [weak conn] forward in
            conn?.startAppSwitcher(forward: forward, persistent: false)
        }
        self.engine.onThreeFingerAppSwitchStep = { [weak conn] forward in
            conn?.stepAppSwitcher(forward: forward)
        }
        self.engine.onThreeFingerAppSwitchEnd = { [weak conn] cancel in
            conn?.endAppSwitcher(cancel: cancel)
        }
        self.engine.isAppSwitcherActive = { [weak conn] in
            conn?.appSwitcherActive ?? false
        }
        self.engine.onAppSwitcherStep = { [weak conn] forward in
            conn?.stepAppSwitcher(forward: forward)
        }
        self.engine.onAppSwitcherEnd = { [weak conn] cancel in
            conn?.endAppSwitcher(cancel: cancel)
        }

        // Apply initial prefs
        applyPrefs(store.prefs)

        // Update saved host address automatically when Bonjour resolves a known serverId
        disc.onHostResolved = { [weak store] host in
            store?.updateAddress(serverId: host.serverId, address: host.address, name: host.displayName)
        }

        bindStreams()

        // Auto-connect last host or open ConnectSheet on first launch
        if store.pairedHosts.isEmpty {
            showConnectSheet = true
        } else {
            conn.autoConnectLastHost()
        }
    }

    // MARK: - Bindings

    private func bindStreams() {
        prefsStore.$prefs
            .sink { [weak self] prefs in
                self?.applyPrefs(prefs)
            }
            .store(in: &cancellables)

        connection.$state
            .sink { [weak self] _ in
                self?.updateIdleTimer()
            }
            .store(in: &cancellables)

        connection.toastPublisher
            .sink { [weak self] msg in
                self?.showToast(msg)
            }
            .store(in: &cancellables)

        connection.actionAckPublisher
            .sink { [weak self] msg in
                self?.showToast(msg)
            }
            .store(in: &cancellables)

        connection.clipboardPublisher
            .sink { [weak self] text in
                guard let self else { return }
                if text.isEmpty {
                    self.showToast("电脑剪贴板为空")
                } else {
                    UIPasteboard.general.string = text
                    self.showToast("已复制到手机剪贴板")
                }
            }
            .store(in: &cancellables)

        fileTransfer.eventsPublisher
            .sink { [weak self] msg in
                self?.showToast(msg)
            }
            .store(in: &cancellables)
    }

    private func applyPrefs(_ prefs: AppPrefs) {
        engine.options = prefs.toEngineOptions()
        haptics.enabled = prefs.hapticsEnabled
        if themeMode != prefs.themeMode {
            themeMode = prefs.themeMode
        }
        PalmAppDelegate.applyOrientationMode(prefs.orientationMode)
        updateIdleTimer()
    }

    // MARK: - Scene Phase & Deep Links

    func handleScenePhase(_ phase: ScenePhase) {
        currentScenePhase = phase
        switch phase {
        case .active:
            haptics.prepare()
            connection.onForeground()
            if showConnectSheet {
                discovery.start()
            }
            updateIdleTimer()
        case .background:
            consumedSwitcherButtons.removeAll()
            engine.releaseAll()
            connection.onBackground()
            discovery.stop()
            UIApplication.shared.isIdleTimerDisabled = false
        case .inactive:
            consumedSwitcherButtons.removeAll()
            engine.releaseAll()
        @unknown default:
            break
        }
    }

    func handleOpenURL(_ url: URL) {
        guard let target = PairUriParser.parse(url.absoluteString) else {
            showToast("配对链接格式无效")
            return
        }
        cancelAppSwitcherIfActive()
        connection.connectWithTarget(target)
        showToast("正在连接 \(target.serverName ?? target.address)…")
    }

    func updateIdleTimer() {
        let shouldKeepOn = connection.state.isConnected
            && prefsStore.prefs.keepScreenOn
            && currentScenePhase == .active
        UIApplication.shared.isIdleTimerDisabled = shouldKeepOn
    }

    // MARK: - Interaction Helpers

    func cancelAppSwitcherIfActive() {
        if connection.appSwitcherActive {
            connection.cancelAppSwitcher()
        }
    }

    func handleClickBarButton(_ btn: MouseBtn, down: Bool) {
        if connection.appSwitcherActive {
            if down {
                consumedSwitcherButtons.insert(btn)
                haptics.play(.tap)
                if btn == .left {
                    connection.confirmAppSwitcher()
                } else {
                    connection.cancelAppSwitcher()
                }
            } else {
                consumedSwitcherButtons.remove(btn)
            }
            return
        }

        if !down && consumedSwitcherButtons.remove(btn) != nil {
            return
        }

        if down {
            haptics.play(btn == .right ? .rightClick : .tap)
            connection.sendBinary(ProtocolV2.buttonFrame(btn: btn, action: .down, count: 0))
        } else {
            connection.sendBinary(ProtocolV2.buttonFrame(btn: btn, action: .up, count: 0))
            connection.clearStickyModifiers()
        }
    }

    func handleGestureRailSwipe(_ dir: GestureDir) {
        let action = connection.hostPrefs.action(for: dir)
        if action == "app_switcher" {
            haptics.play(.threeFinger)
            connection.startAppSwitcher(forward: true, persistent: true)
            return
        }
        if action == "app_next" || action == "app_prev" {
            haptics.play(.threeFinger)
            let forward = (action == "app_next")
            if connection.appSwitcherActive {
                connection.stepAppSwitcher(forward: forward)
            } else {
                connection.startAppSwitcher(forward: forward, persistent: true)
            }
            showHud(GestureActionCatalog.hudLabel(for: action))
            return
        }
        cancelAppSwitcherIfActive()
        haptics.play(.threeFinger)
        connection.sendBinary(ProtocolV2.gestureFrame(fingers: 3, dir: dir))
        showHud(GestureActionCatalog.hudLabel(for: action))
    }

    func toggleQuickOrientation() {
        let cur = prefsStore.prefs.orientationMode
        let next: OrientationMode
        switch cur {
        case .landscape:
            next = .portrait
        case .portrait:
            next = .landscape
        case .auto:
            let isCurrentlyLandscape = UIApplication.shared.connectedScenes
                .compactMap { $0 as? UIWindowScene }
                .first?.interfaceOrientation.isLandscape ?? false
            next = isCurrentlyLandscape ? .portrait : .landscape
        }
        prefsStore.updatePrefs { $0.orientationMode = next }
    }

    // MARK: - Clipboard & URL Actions

    func pushPhoneClipboard(paste: Bool) {
        let text = UIPasteboard.general.string ?? ""
        connection.pushClipboard(text, paste: paste)
    }

    func pullHostClipboard() {
        connection.pullClipboard()
    }

    func pushClipboardImage(paste: Bool) {
        guard let image = UIPasteboard.general.image else {
            showToast("手机剪贴板中没有图片")
            return
        }
        Task.detached(priority: .userInitiated) { [weak self] in
            let encoded = ClipboardImageEncoder.encode(image)
            await MainActor.run { [weak self] in
                guard let self else { return }
                guard let encoded else {
                    self.showToast("图片体积过大，超过 2 MB 限制")
                    return
                }
                self.connection.pushImageClipboard(mime: encoded.mime, dataB64: encoded.dataB64, paste: paste)
                self.showHud(paste ? "正在发送并粘贴图片…" : "正在发送图片到剪贴板…")
            }
        }
    }

    func openClipboardUrl() {
        if let url = UIPasteboard.general.url,
           let extracted = ProtocolV2.extractFirstHttpUrl(url.absoluteString) {
            connection.openUrl(extracted)
            showHud("正在电脑端打开链接…")
            return
        }
        if let text = UIPasteboard.general.string,
           let extracted = ProtocolV2.extractFirstHttpUrl(text) {
            connection.openUrl(extracted)
            showHud("正在电脑端打开链接…")
            return
        }
        showToast("剪贴板中未检测到有效网页链接")
    }

    // MARK: - HUD & Toast

    func showHud(_ text: String) {
        hudMessage = text
        hudTask?.cancel()
        hudTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 1_200_000_000)
            guard !Task.isCancelled else { return }
            self?.hudMessage = nil
        }
    }

    func showToast(_ text: String) {
        toastMessage = text
        toastTask?.cancel()
        toastTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 2_200_000_000)
            guard !Task.isCancelled else { return }
            self?.toastMessage = nil
        }
    }
}

// MARK: - SwiftUI App Entrypoint

@main
struct PalmApp: App {
    @UIApplicationDelegateAdaptor(PalmAppDelegate.self) private var appDelegate
    @StateObject private var coordinator = PalmCoordinator()
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            TouchpadScreen(
                coordinator: coordinator,
                prefsStore: coordinator.prefsStore,
                connection: coordinator.connection,
                discovery: coordinator.discovery,
                fileTransfer: coordinator.fileTransfer
            )
            .palmThemed()
            .preferredColorScheme(coordinator.themeMode.preferredColorScheme)
            .onOpenURL { url in
                coordinator.handleOpenURL(url)
            }
            .onChange(of: scenePhase) { newPhase in
                coordinator.handleScenePhase(newPhase)
            }
        }
    }
}
