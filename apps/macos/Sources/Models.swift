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
    var g4_up: String
    var g4_down: String
    var g4_left: String
    var g4_right: String

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        natural_scroll = try c.decodeIfPresent(Bool.self, forKey: .natural_scroll) ?? true
        g3_up = try c.decodeIfPresent(String.self, forKey: .g3_up) ?? "mission_control"
        g3_down = try c.decodeIfPresent(String.self, forKey: .g3_down) ?? "app_expose"
        g3_left = try c.decodeIfPresent(String.self, forKey: .g3_left) ?? "space_left"
        g3_right = try c.decodeIfPresent(String.self, forKey: .g3_right) ?? "space_right"
        g4_up = try c.decodeIfPresent(String.self, forKey: .g4_up) ?? "mission_control"
        g4_down = try c.decodeIfPresent(String.self, forKey: .g4_down) ?? "app_expose"
        g4_left = try c.decodeIfPresent(String.self, forKey: .g4_left) ?? "space_left"
        g4_right = try c.decodeIfPresent(String.self, forKey: .g4_right) ?? "space_right"
    }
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

struct TransferRecordView: Codable, Identifiable, Equatable {
    let id: String
    let direction: String
    let name: String
    let size: UInt64
    let mime: String
    let path: String
    let status: String
    let created_at: UInt64
    let device_name: String

    var isIncoming: Bool { direction == "incoming" }

    var formattedSize: String {
        ByteCountFormatter.string(fromByteCount: Int64(min(size, UInt64(Int64.max))), countStyle: .file)
    }

    var statusLabel: String {
        switch status {
        case "received": return "已接收"
        case "pending": return "待手机接收"
        case "downloading": return "手机下载中"
        case "downloaded": return "手机已接收"
        case "dismissed": return "手机已忽略"
        default: return status
        }
    }

    var fileSymbol: String {
        let lower = mime.lowercased()
        if lower.hasPrefix("image/") { return "photo" }
        if lower.hasPrefix("video/") { return "film" }
        if lower.hasPrefix("audio/") { return "music.note" }
        if lower == "application/pdf" { return "doc.richtext" }
        if lower.contains("zip") || lower.contains("tar") || lower.contains("gzip") || lower.contains("rar") || lower.contains("7z") {
            return "doc.zipper"
        }
        if lower.hasPrefix("text/") { return "doc.text" }
        return "doc"
    }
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
    let download_dir: String
    let update_channel: String
    let auto_check_updates: Bool
    let update_source: String
    let prefs: HostPrefs
    let lan_ips: [LanInterface]
    let pair_uri: String
    let active: ActiveSessionView?
    let pending_pairs: [PendingPairView]
    let devices: [PairedDeviceView]
    let transfers: [TransferRecordView]

    enum CodingKeys: String, CodingKey {
        case version
        case protocolVersion = "protocol"
        case os, server_id, server_name, port, trusted, paused
        case clipboard_enabled, download_dir, update_channel, auto_check_updates, update_source
        case prefs, lan_ips, pair_uri, active, pending_pairs, devices, transfers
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
        download_dir = try c.decodeIfPresent(String.self, forKey: .download_dir) ?? ""
        update_channel = try c.decodeIfPresent(String.self, forKey: .update_channel) ?? "stable"
        auto_check_updates = try c.decodeIfPresent(Bool.self, forKey: .auto_check_updates) ?? true
        update_source = try c.decodeIfPresent(String.self, forKey: .update_source) ?? ""
        prefs = try c.decode(HostPrefs.self, forKey: .prefs)
        lan_ips = try c.decode([LanInterface].self, forKey: .lan_ips)
        pair_uri = try c.decode(String.self, forKey: .pair_uri)
        active = try c.decodeIfPresent(ActiveSessionView.self, forKey: .active)
        pending_pairs = try c.decode([PendingPairView].self, forKey: .pending_pairs)
        devices = try c.decode([PairedDeviceView].self, forKey: .devices)
        transfers = try c.decodeIfPresent([TransferRecordView].self, forKey: .transfers) ?? []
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
