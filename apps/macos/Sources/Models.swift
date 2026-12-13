import Foundation

// MARK: - Admin API Models (mirror crates/palm-server/src/hub.rs)

struct LanInterface: Codable, Identifiable, Hashable {
    let name: String
    let ip: String
    let kind: String
    var id: String { "\(name)-\(ip)" }

    var displayLabel: String {
        switch kind {
        case "lan": return "\(ip) (\(name))"
        case "vpn": return "\(ip) (VPN)"
        default: return "\(ip) (\(name))"
        }
    }
}

struct HostPrefs: Codable, Equatable {
    var natural_scroll: Bool
    var g3_up: String
    var g3_down: String
    var g3_left: String
    var g3_right: String
}

struct ActiveSessionView: Codable, Equatable {
    let device_id: String
    let device_name: String
    let platform: String
    let connected_at: UInt64
    let rtt_ms: UInt32
}

struct PendingPairView: Codable, Identifiable, Equatable {
    let request_id: String
    let device_id: String
    let device_name: String
    let platform: String
    let code: String
    let expires_in_secs: UInt64

    var id: String { request_id }

    var formattedCode: String {
        guard code.count == 6 else { return code }
        let idx = code.index(code.startIndex, offsetBy: 3)
        return "\(code[..<idx]) \(code[idx...])"
    }
}

struct PairedDeviceView: Codable, Identifiable, Equatable {
    let device_id: String
    let name: String
    let platform: String
    let added_at: UInt64
    let last_seen_at: UInt64
    let connected: Bool

    var id: String { device_id }
}

struct AdminSnapshot: Codable, Equatable {
    let version: String
    let protocolVersion: UInt8
    let os: String
    let server_id: String
    let server_name: String
    let port: UInt16
    let trusted: Bool
    let paused: Bool
    let clipboard_enabled: Bool
    let update_channel: String
    let auto_check_updates: Bool
    let update_source: String
    let prefs: HostPrefs
    let lan_ips: [LanInterface]
    let pair_uri: String
    let active: ActiveSessionView?
    let pending_pairs: [PendingPairView]
    let devices: [PairedDeviceView]

    enum CodingKeys: String, CodingKey {
        case version
        case protocolVersion = "protocol"
        case os, server_id, server_name, port, trusted, paused
        case clipboard_enabled, update_channel, auto_check_updates, update_source
        case prefs, lan_ips, pair_uri, active, pending_pairs, devices
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        version = try c.decode(String.self, forKey: .version)
        protocolVersion = try c.decode(UInt8.self, forKey: .protocolVersion)
        os = try c.decode(String.self, forKey: .os)
        server_id = try c.decode(String.self, forKey: .server_id)
        server_name = try c.decode(String.self, forKey: .server_name)
        port = try c.decode(UInt16.self, forKey: .port)
        trusted = try c.decode(Bool.self, forKey: .trusted)
        paused = try c.decode(Bool.self, forKey: .paused)
        clipboard_enabled = try c.decode(Bool.self, forKey: .clipboard_enabled)
        update_channel = try c.decodeIfPresent(String.self, forKey: .update_channel) ?? "stable"
        auto_check_updates = try c.decodeIfPresent(Bool.self, forKey: .auto_check_updates) ?? true
        update_source = try c.decodeIfPresent(String.self, forKey: .update_source) ?? ""
        prefs = try c.decode(HostPrefs.self, forKey: .prefs)
        lan_ips = try c.decode([LanInterface].self, forKey: .lan_ips)
        pair_uri = try c.decode(String.self, forKey: .pair_uri)
        active = try c.decodeIfPresent(ActiveSessionView.self, forKey: .active)
        pending_pairs = try c.decode([PendingPairView].self, forKey: .pending_pairs)
        devices = try c.decode([PairedDeviceView].self, forKey: .devices)
    }
}

struct RotateResponse: Codable {
    let pair_uri: String
    let qr_svg: String
}

struct ConfigUpdateResponse: Codable {
    let ok: Bool
    let restart_needed: Bool
}
