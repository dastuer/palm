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
        case clipboard_enabled, prefs, lan_ips, pair_uri, active, pending_pairs, devices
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
