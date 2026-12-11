// Palm iOS 本地设置（对应 web localStorage + 服务端 cfg 同步）

import Foundation

/// 已配对电脑（多台并存，切换时把对应 cred 载入当前连接）
struct PairedDevice: Codable, Equatable {
    /// "ip:port"
    var address: String
    /// 电脑名称（服务端 welcome 下发；连接前先用地址占位）
    var name: String
    /// 该电脑签发的长期凭证
    var cred: String?
    /// 最近使用时间（排序用）
    var lastUsed: Double
}

final class SettingsStore {
    static let shared = SettingsStore()
    private let d = UserDefaults.standard

    private init() {
        migrateDevicesIfNeeded()
    }

    /// "ip:port"，nil = 当前没有选中电脑
    var serverAddress: String? {
        get { d.string(forKey: "server") }
        set { d.set(newValue, forKey: "server") }
    }

    /// 一次性配对 token
    var token: String? {
        get { d.string(forKey: "token") }
        set { d.set(newValue, forKey: "token") }
    }

    /// 当前电脑的长期设备凭证（pair_ok 后由服务端签发）
    var cred: String? {
        get { d.string(forKey: "cred") }
        set { d.set(newValue, forKey: "cred") }
    }

    /// 稳定设备标识：重复配对时服务端按它去重，一台设备只占一条已配对记录
    var deviceId: String {
        get {
            if let s = d.string(forKey: "deviceId") { return s }
            let s = UUID().uuidString
            d.set(s, forKey: "deviceId")
            return s
        }
    }

    // ---- 已配对设备列表 ----

    /// 按最近使用排序
    var devices: [PairedDevice] {
        get {
            guard let data = d.data(forKey: "devices"),
                  let list = try? JSONDecoder().decode([PairedDevice].self, from: data) else { return [] }
            return list.sorted { $0.lastUsed > $1.lastUsed }
        }
        set {
            if let data = try? JSONEncoder().encode(newValue) {
                d.set(data, forKey: "devices")
            }
        }
    }

    func device(_ address: String) -> PairedDevice? {
        devices.first { $0.address == address }
    }

    /// 记录/更新一台设备并置顶；name/cred 传 nil 表示保留原值
    @discardableResult
    func touchDevice(address: String, name: String? = nil, cred: String? = nil) -> PairedDevice {
        var list = devices
        let now = Date().timeIntervalSince1970
        if let i = list.firstIndex(where: { $0.address == address }) {
            if let name, !name.isEmpty { list[i].name = name }
            if let cred { list[i].cred = cred }
            list[i].lastUsed = now
            devices = list
            return list[i]
        }
        let dev = PairedDevice(address: address, name: name ?? address, cred: cred, lastUsed: now)
        list.insert(dev, at: 0)
        devices = list
        return dev
    }

    func removeDevice(address: String) {
        devices = devices.filter { $0.address != address }
    }

    /// 旧版本只存一台电脑（server + cred）：升级后补成一条设备记录
    private func migrateDevicesIfNeeded() {
        guard d.data(forKey: "devices") == nil, let addr = d.string(forKey: "server"), !addr.isEmpty else { return }
        let dev = PairedDevice(
            address: addr,
            name: addr,
            cred: d.string(forKey: "cred"),
            lastUsed: Date().timeIntervalSince1970
        )
        devices = [dev]
    }

    // ---- 手感触控参数 ----

    var sens: Double {
        get { d.double(forKey: "sens") == 0 ? 1.0 : d.double(forKey: "sens") }
        set { d.set(newValue, forKey: "sens") }
    }
    var scrollSpeed: Double {
        get { d.double(forKey: "scrollSpeed") == 0 ? 1.0 : d.double(forKey: "scrollSpeed") }
        set { d.set(newValue, forKey: "scrollSpeed") }
    }
    var natural: Bool {
        get { d.object(forKey: "natural") as? Bool ?? true }
        set { d.set(newValue, forKey: "natural") }
    }
    var tapEnabled: Bool {
        get { d.object(forKey: "tap") as? Bool ?? true }
        set { d.set(newValue, forKey: "tap") }
    }
    var precise: Bool {
        get { d.bool(forKey: "precise") }
        set { d.set(newValue, forKey: "precise") }
    }
    var longPressMs: Double {
        get { d.double(forKey: "longPressMs") == 0 ? 450 : d.double(forKey: "longPressMs") }
        set { d.set(newValue, forKey: "longPressMs") }
    }
}
