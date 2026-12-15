import Foundation
import Security

// MARK: - Keychain Credential Storage

public final class KeychainStore {
    public static let defaultService = "io.palm.client.cred"

    private let service: String
    private let lock = NSLock()
    /// In-memory session fallback when running in an unsigned simulator/test host without Keychain entitlements (`errSecMissingEntitlement`).
    private var sessionFallback: [String: String] = [:]

    public init(service: String = KeychainStore.defaultService) {
        self.service = service
    }

    public func read(account: String) -> String? {
        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: account,
            kSecReturnData: true,
            kSecMatchLimit: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        if status == errSecSuccess, let data = item as? Data, let value = String(data: data, encoding: .utf8) {
            return value
        }
        if status == errSecMissingEntitlement {
            lock.lock()
            defer { lock.unlock() }
            return sessionFallback[account]
        }
        return nil
    }

    @discardableResult
    public func save(_ value: String, account: String) -> Bool {
        guard let data = value.data(using: .utf8) else { return false }
        let baseQuery: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: account,
        ]
        let attributes: [CFString: Any] = [
            kSecValueData: data,
            kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]

        let updateStatus = SecItemUpdate(baseQuery as CFDictionary, attributes as CFDictionary)
        if updateStatus == errSecSuccess {
            return true
        }
        if updateStatus == errSecItemNotFound {
            var addQuery = baseQuery
            addQuery[kSecValueData] = data
            addQuery[kSecAttrAccessible] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
            let addStatus = SecItemAdd(addQuery as CFDictionary, nil)
            if addStatus == errSecSuccess {
                return true
            }
            if addStatus == errSecMissingEntitlement {
                lock.lock()
                sessionFallback[account] = value
                lock.unlock()
                return true
            }
            return false
        }
        if updateStatus == errSecMissingEntitlement {
            lock.lock()
            sessionFallback[account] = value
            lock.unlock()
            return true
        }
        return false
    }

    public func delete(account: String) {
        lock.lock()
        sessionFallback.removeValue(forKey: account)
        lock.unlock()

        let query: [CFString: Any] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service,
            kSecAttrAccount: account,
        ]
        SecItemDelete(query as CFDictionary)
    }
}

// MARK: - Preference Enums & Models

public enum ThemeMode: String, CaseIterable, Codable, Equatable, Sendable {
    case system
    case dark
    case light

    public var label: String {
        switch self {
        case .system: return "跟随系统"
        case .dark: return "深色"
        case .light: return "浅色"
        }
    }
}

public enum OrientationMode: String, CaseIterable, Codable, Equatable, Sendable {
    case auto
    case landscape
    case portrait

    public var label: String {
        switch self {
        case .auto: return "自动旋转"
        case .landscape: return "锁定横屏"
        case .portrait: return "锁定竖屏"
        }
    }
}

public struct AppPrefs: Equatable, Sendable {
    public var sensitivity: Float = 1.0
    public var accelerated: Bool = true
    public var scrollSpeed: Float = 1.0
    public var tapToClick: Bool = true
    public var tapAndDrag: Bool = true
    public var longPressDrag: Bool = true
    public var longPressMs: Int = 420
    public var pinchToZoom: Bool = true
    public var threeFingerTap: ThreeFingerTapAction = .lookUp
    public var showClickBar: Bool = false
    public var showGestureBar: Bool = true
    public var hapticsEnabled: Bool = true
    public var keepScreenOn: Bool = true
    public var themeMode: ThemeMode = .system
    public var orientationMode: OrientationMode = .auto
    public var imeLiveMode: Bool = true
    public var onboardingDismissed: Bool = false

    public init() {}

    public func toEngineOptions() -> GestureEngine.Options {
        GestureEngine.Options(
            sensitivity: sensitivity,
            scrollSpeed: scrollSpeed,
            acceleration: accelerated,
            tapToClick: tapToClick,
            tapAndDrag: tapAndDrag,
            longPressDrag: longPressDrag,
            longPressMs: longPressMs,
            threeFingerTapAction: threeFingerTap,
            pinchToZoom: pinchToZoom
        )
    }
}

// MARK: - Gesture Action Catalog (exact parity with Android v2.2.3)

public struct GestureActionItem: Identifiable, Equatable, Sendable {
    public let id: String
    public let label: String

    public init(id: String, label: String) {
        self.id = id
        self.label = label
    }
}

public struct GestureActionGroup: Identifiable, Equatable, Sendable {
    public var id: String { title }
    public let title: String
    public let items: [GestureActionItem]

    public init(title: String, items: [GestureActionItem]) {
        self.title = title
        self.items = items
    }
}

public enum GestureActionCatalog {
    public static let noneItem = GestureActionItem(id: "none", label: "无动作")

    public static let groups: [GestureActionGroup] = [
        GestureActionGroup(
            title: "窗口与应用",
            items: [
                GestureActionItem(id: "mission_control", label: "调度中心"),
                GestureActionItem(id: "app_expose", label: "应用窗口"),
                GestureActionItem(id: "app_switcher", label: "交互式切应用"),
                GestureActionItem(id: "app_prev", label: "上一个应用"),
                GestureActionItem(id: "app_next", label: "下一个应用"),
            ]
        ),
        GestureActionGroup(
            title: "桌面与浏览",
            items: [
                GestureActionItem(id: "space_left", label: "左侧桌面"),
                GestureActionItem(id: "space_right", label: "右侧桌面"),
                GestureActionItem(id: "page_back", label: "页面后退"),
                GestureActionItem(id: "page_forward", label: "页面前进"),
            ]
        ),
        GestureActionGroup(
            title: "系统与效率",
            items: [
                GestureActionItem(id: "look_up", label: "查询与预览"),
                GestureActionItem(id: "show_desktop", label: "显示桌面"),
                GestureActionItem(id: "screenshot", label: "区域截屏"),
                GestureActionItem(id: "lock_screen", label: "锁定屏幕"),
                GestureActionItem(id: "display_sleep", label: "关闭显示器"),
            ]
        ),
    ]

    private static let labelsById: [String: String] = {
        var map: [String: String] = [noneItem.id: noneItem.label]
        for group in groups {
            for item in group.items {
                map[item.id] = item.label
            }
        }
        return map
    }()

    public static func label(for actionId: String) -> String {
        labelsById[actionId] ?? noneItem.label
    }

    public static func hudLabel(for actionId: String) -> String {
        if actionId == "none" { return "桌面手势" }
        return labelsById[actionId] ?? "桌面手势"
    }
}

// MARK: - PrefsStore

@MainActor
public final class PrefsStore: ObservableObject {
    private enum Key {
        static let prefix = "palm_v2."
        static let deviceId = prefix + "device_id"
        static let lastServerId = prefix + "last_server_id"
        static let hostsMetadata = prefix + "hosts_meta"
        static let sensitivity = prefix + "sensitivity"
        static let accelerated = prefix + "accelerated"
        static let scrollSpeed = prefix + "scroll_speed"
        static let tapToClick = prefix + "tap_to_click"
        static let tapAndDrag = prefix + "tap_and_drag"
        static let longPressDrag = prefix + "long_press_drag"
        static let longPressMs = prefix + "long_press_ms"
        static let pinchToZoom = prefix + "pinch_to_zoom"
        static let threeFingerTap = prefix + "three_finger_tap"
        static let showClickBar = prefix + "show_click_bar"
        static let showGestureBar = prefix + "show_gesture_bar"
        static let hapticsEnabled = prefix + "haptics_enabled"
        static let keepScreenOn = prefix + "keep_screen_on"
        static let themeMode = prefix + "theme_mode"
        static let orientationMode = prefix + "orientation_mode"
        static let imeLiveMode = prefix + "ime_live_mode"
        static let onboardingDismissed = prefix + "onboarding_dismissed"
    }

    /// Stored in UserDefaults WITHOUT the credential (credential lives exclusively in Keychain).
    private struct StoredHostMeta: Codable {
        let serverId: String
        var name: String
        var address: String
        var os: String
        var lastUsedMs: Int64
    }

    private let defaults: UserDefaults
    private let keychain: KeychainStore

    public let deviceId: String

    @Published public private(set) var prefs: AppPrefs
    @Published public private(set) var pairedHosts: [PairedHost]

    public var lastServerId: String? {
        get { defaults.string(forKey: Key.lastServerId) }
        set { defaults.set(newValue, forKey: Key.lastServerId) }
    }

    public init(defaults: UserDefaults = .standard, keychain: KeychainStore = KeychainStore()) {
        self.defaults = defaults
        self.keychain = keychain

        if let existingId = defaults.string(forKey: Key.deviceId), !existingId.isEmpty {
            self.deviceId = existingId
        } else {
            let created = UUID().uuidString
            defaults.set(created, forKey: Key.deviceId)
            self.deviceId = created
        }

        self.prefs = Self.loadPrefs(from: defaults)
        self.pairedHosts = Self.loadHosts(from: defaults, keychain: keychain)
    }

    public func updatePrefs(_ transform: (inout AppPrefs) -> Void) {
        var next = prefs
        transform(&next)
        guard next != prefs else { return }
        prefs = next
        savePrefs(next)
    }

    public func credential(for serverId: String) -> String? {
        if let cred = keychain.read(account: serverId), !cred.isEmpty {
            return cred
        }
        return pairedHosts.first(where: { $0.serverId == serverId })?.cred.nilIfEmpty
    }

    public func findHost(serverId: String) -> PairedHost? {
        pairedHosts.first(where: { $0.serverId == serverId })
    }

    public func upsertHost(_ host: PairedHost) {
        if !host.cred.isEmpty {
            keychain.save(host.cred, account: host.serverId)
        }
        var list = pairedHosts
        if let idx = list.firstIndex(where: { $0.serverId == host.serverId }) {
            list[idx] = host
        } else {
            list.insert(host, at: 0)
        }
        list.sort { $0.lastUsedMs > $1.lastUsedMs }
        pairedHosts = list
        saveHostsMeta(list)
        lastServerId = host.serverId
    }

    public func updateAddress(serverId: String, address: String, name: String? = nil) {
        var list = pairedHosts
        guard let idx = list.firstIndex(where: { $0.serverId == serverId }) else { return }
        let old = list[idx]
        let trimmedName = name?.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedName = (trimmedName?.isEmpty == false) ? trimmedName! : old.name
        guard old.address != address || old.name != resolvedName else { return }
        list[idx].address = address
        list[idx].name = resolvedName
        pairedHosts = list
        saveHostsMeta(list)
    }

    public func removeHost(serverId: String) {
        keychain.delete(account: serverId)
        pairedHosts.removeAll { $0.serverId == serverId }
        saveHostsMeta(pairedHosts)
        if lastServerId == serverId {
            lastServerId = nil
        }
    }

    private func savePrefs(_ p: AppPrefs) {
        defaults.set(p.sensitivity, forKey: Key.sensitivity)
        defaults.set(p.accelerated, forKey: Key.accelerated)
        defaults.set(p.scrollSpeed, forKey: Key.scrollSpeed)
        defaults.set(p.tapToClick, forKey: Key.tapToClick)
        defaults.set(p.tapAndDrag, forKey: Key.tapAndDrag)
        defaults.set(p.longPressDrag, forKey: Key.longPressDrag)
        defaults.set(p.longPressMs, forKey: Key.longPressMs)
        defaults.set(p.pinchToZoom, forKey: Key.pinchToZoom)
        defaults.set(p.threeFingerTap.rawValue, forKey: Key.threeFingerTap)
        defaults.set(p.showClickBar, forKey: Key.showClickBar)
        defaults.set(p.showGestureBar, forKey: Key.showGestureBar)
        defaults.set(p.hapticsEnabled, forKey: Key.hapticsEnabled)
        defaults.set(p.keepScreenOn, forKey: Key.keepScreenOn)
        defaults.set(p.themeMode.rawValue, forKey: Key.themeMode)
        defaults.set(p.orientationMode.rawValue, forKey: Key.orientationMode)
        defaults.set(p.imeLiveMode, forKey: Key.imeLiveMode)
        defaults.set(p.onboardingDismissed, forKey: Key.onboardingDismissed)
    }

    private static func loadPrefs(from d: UserDefaults) -> AppPrefs {
        var p = AppPrefs()
        if d.object(forKey: Key.sensitivity) != nil { p.sensitivity = d.float(forKey: Key.sensitivity) }
        if d.object(forKey: Key.accelerated) != nil { p.accelerated = d.bool(forKey: Key.accelerated) }
        if d.object(forKey: Key.scrollSpeed) != nil { p.scrollSpeed = d.float(forKey: Key.scrollSpeed) }
        if d.object(forKey: Key.tapToClick) != nil { p.tapToClick = d.bool(forKey: Key.tapToClick) }
        if d.object(forKey: Key.tapAndDrag) != nil { p.tapAndDrag = d.bool(forKey: Key.tapAndDrag) }
        if d.object(forKey: Key.longPressDrag) != nil { p.longPressDrag = d.bool(forKey: Key.longPressDrag) }
        if d.object(forKey: Key.longPressMs) != nil {
            p.longPressMs = min(max(d.integer(forKey: Key.longPressMs), 250), 750)
        }
        if d.object(forKey: Key.pinchToZoom) != nil { p.pinchToZoom = d.bool(forKey: Key.pinchToZoom) }
        if let rawTap = d.string(forKey: Key.threeFingerTap) {
            p.threeFingerTap = ThreeFingerTapAction.parse(rawTap)
        }
        if d.object(forKey: Key.showClickBar) != nil { p.showClickBar = d.bool(forKey: Key.showClickBar) }
        if d.object(forKey: Key.showGestureBar) != nil { p.showGestureBar = d.bool(forKey: Key.showGestureBar) }
        if d.object(forKey: Key.hapticsEnabled) != nil { p.hapticsEnabled = d.bool(forKey: Key.hapticsEnabled) }
        if d.object(forKey: Key.keepScreenOn) != nil { p.keepScreenOn = d.bool(forKey: Key.keepScreenOn) }
        if let rawTheme = d.string(forKey: Key.themeMode), let mode = ThemeMode(rawValue: rawTheme) {
            p.themeMode = mode
        }
        if let rawOrient = d.string(forKey: Key.orientationMode), let mode = OrientationMode(rawValue: rawOrient) {
            p.orientationMode = mode
        }
        if d.object(forKey: Key.imeLiveMode) != nil { p.imeLiveMode = d.bool(forKey: Key.imeLiveMode) }
        if d.object(forKey: Key.onboardingDismissed) != nil {
            p.onboardingDismissed = d.bool(forKey: Key.onboardingDismissed)
        }
        return p
    }

    private func saveHostsMeta(_ hosts: [PairedHost]) {
        let metas = hosts.map {
            StoredHostMeta(
                serverId: $0.serverId,
                name: $0.name,
                address: $0.address,
                os: $0.os,
                lastUsedMs: $0.lastUsedMs
            )
        }
        if let data = try? JSONEncoder().encode(metas) {
            defaults.set(data, forKey: Key.hostsMetadata)
        }
    }

    private static func loadHosts(from d: UserDefaults, keychain: KeychainStore) -> [PairedHost] {
        guard let data = d.data(forKey: Key.hostsMetadata),
              let metas = try? JSONDecoder().decode([StoredHostMeta].self, from: data) else {
            return []
        }
        return metas.compactMap { meta in
            let cred = keychain.read(account: meta.serverId) ?? ""
            guard !cred.isEmpty else { return nil }
            return PairedHost(
                serverId: meta.serverId,
                name: meta.name,
                address: meta.address,
                os: meta.os,
                cred: cred,
                lastUsedMs: meta.lastUsedMs
            )
        }.sorted { $0.lastUsedMs > $1.lastUsedMs }
    }
}

private extension String {
    var nilIfEmpty: String? {
        isEmpty ? nil : self
    }
}
