import Foundation

// MARK: - Protocol v2 Enums

public enum ScrollPhase: UInt8, CaseIterable, Equatable, Sendable {
    case mayBegin = 0
    case began = 1
    case changed = 2
    case ended = 3
    case momentumBegin = 4
    case momentumChanged = 5
    case momentumEnd = 6
    case cancelled = 7
}

public enum MouseBtn: UInt8, CaseIterable, Equatable, Hashable, Sendable {
    case left = 0
    case right = 1
    case middle = 2
}

public enum ButtonAction: UInt8, CaseIterable, Equatable, Sendable {
    case up = 0
    case down = 1
    case click = 2
}

public enum GestureDir: UInt8, CaseIterable, Equatable, Sendable {
    case up = 0
    case down = 1
    case left = 2
    case right = 3
}

public enum MediaAction: String, CaseIterable, Codable, Equatable, Sendable {
    case playPause = "play_pause"
    case next = "next"
    case prev = "prev"
    case volUp = "vol_up"
    case volDown = "vol_down"
    case mute = "mute"
    case brightUp = "bright_up"
    case brightDown = "bright_down"
    case displaySleep = "display_sleep"
    case displayWake = "display_wake"
}

// MARK: - Domain Models

public struct HostPrefs: Codable, Equatable, Sendable {
    public var naturalScroll: Bool
    public var g3Up: String
    public var g3Down: String
    public var g3Left: String
    public var g3Right: String

    public static let `default` = HostPrefs(
        naturalScroll: true,
        g3Up: "mission_control",
        g3Down: "app_expose",
        g3Left: "app_prev",
        g3Right: "app_next"
    )

    public init(
        naturalScroll: Bool = true,
        g3Up: String = "mission_control",
        g3Down: String = "app_expose",
        g3Left: String = "app_prev",
        g3Right: String = "app_next"
    ) {
        self.naturalScroll = naturalScroll
        self.g3Up = g3Up
        self.g3Down = g3Down
        self.g3Left = g3Left
        self.g3Right = g3Right
    }

    private enum CodingKeys: String, CodingKey {
        case naturalScroll = "natural_scroll"
        case g3Up = "g3_up"
        case g3Down = "g3_down"
        case g3Left = "g3_left"
        case g3Right = "g3_right"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.naturalScroll = try c.decodeIfPresent(Bool.self, forKey: .naturalScroll) ?? true
        self.g3Up = try c.decodeIfPresent(String.self, forKey: .g3Up) ?? "mission_control"
        self.g3Down = try c.decodeIfPresent(String.self, forKey: .g3Down) ?? "app_expose"
        self.g3Left = try c.decodeIfPresent(String.self, forKey: .g3Left) ?? "app_prev"
        self.g3Right = try c.decodeIfPresent(String.self, forKey: .g3Right) ?? "app_next"
    }

    public func action(for dir: GestureDir) -> String {
        switch dir {
        case .up: return g3Up
        case .down: return g3Down
        case .left: return g3Left
        case .right: return g3Right
        }
    }
}

public struct MediaState: Codable, Equatable, Sendable {
    public var isPlaying: Bool
    public var volume: Int?
    public var muted: Bool
    public var appName: String?
    public var title: String?
    public var artist: String?

    public static let empty = MediaState()

    public init(
        isPlaying: Bool = false,
        volume: Int? = nil,
        muted: Bool = false,
        appName: String? = nil,
        title: String? = nil,
        artist: String? = nil
    ) {
        self.isPlaying = isPlaying
        self.volume = volume
        self.muted = muted
        self.appName = appName
        self.title = title
        self.artist = artist
    }

    private enum CodingKeys: String, CodingKey {
        case isPlaying = "is_playing"
        case volume
        case muted
        case appName = "app_name"
        case title
        case artist
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.isPlaying = try c.decodeIfPresent(Bool.self, forKey: .isPlaying) ?? false
        if let rawVol = try c.decodeIfPresent(Int.self, forKey: .volume), (0...100).contains(rawVol) {
            self.volume = rawVol
        } else {
            self.volume = nil
        }
        self.muted = try c.decodeIfPresent(Bool.self, forKey: .muted) ?? false
        let app = try c.decodeIfPresent(String.self, forKey: .appName)?.trimmingCharacters(in: .whitespacesAndNewlines)
        self.appName = (app?.isEmpty == false) ? app : nil
        let t = try c.decodeIfPresent(String.self, forKey: .title)?.trimmingCharacters(in: .whitespacesAndNewlines)
        self.title = (t?.isEmpty == false) ? t : nil
        let a = try c.decodeIfPresent(String.self, forKey: .artist)?.trimmingCharacters(in: .whitespacesAndNewlines)
        self.artist = (a?.isEmpty == false) ? a : nil
    }
}

public enum ModKey: String, CaseIterable, Codable, Hashable, Sendable {
    case cmd = "cmd"
    case alt = "alt"
    case ctrl = "ctrl"
    case shift = "shift"

    public var symbol: String {
        switch self {
        case .cmd: return "⌘"
        case .alt: return "⌥"
        case .ctrl: return "⌃"
        case .shift: return "⇧"
        }
    }
}

public enum ModKeyState: String, Codable, Equatable, Sendable {
    case off
    case sticky
    case locked

    public var isActive: Bool { self != .off }
}

public struct ModifierState: Equatable, Sendable {
    public var cmd: ModKeyState
    public var alt: ModKeyState
    public var ctrl: ModKeyState
    public var shift: ModKeyState

    public static let none = ModifierState()

    public init(
        cmd: ModKeyState = .off,
        alt: ModKeyState = .off,
        ctrl: ModKeyState = .off,
        shift: ModKeyState = .off
    ) {
        self.cmd = cmd
        self.alt = alt
        self.ctrl = ctrl
        self.shift = shift
    }

    public var anyActive: Bool {
        cmd.isActive || alt.isActive || ctrl.isActive || shift.isActive
    }

    public func state(for key: ModKey) -> ModKeyState {
        switch key {
        case .cmd: return cmd
        case .alt: return alt
        case .ctrl: return ctrl
        case .shift: return shift
        }
    }

    public func activeKeyNames() -> [String] {
        var out: [String] = []
        if cmd.isActive { out.append(ModKey.cmd.rawValue) }
        if alt.isActive { out.append(ModKey.alt.rawValue) }
        if ctrl.isActive { out.append(ModKey.ctrl.rawValue) }
        if shift.isActive { out.append(ModKey.shift.rawValue) }
        return out
    }

    public func clearStickyOnly() -> ModifierState {
        ModifierState(
            cmd: cmd == .locked ? .locked : .off,
            alt: alt == .locked ? .locked : .off,
            ctrl: ctrl == .locked ? .locked : .off,
            shift: shift == .locked ? .locked : .off
        )
    }

    public func toggled(_ key: ModKey, lock: Bool) -> ModifierState {
        func nextMode(_ current: ModKeyState) -> ModKeyState {
            if lock {
                return current == .locked ? .off : .locked
            }
            return current == .off ? .sticky : .off
        }
        var copy = self
        switch key {
        case .cmd: copy.cmd = nextMode(cmd)
        case .alt: copy.alt = nextMode(alt)
        case .ctrl: copy.ctrl = nextMode(ctrl)
        case .shift: copy.shift = nextMode(shift)
        }
        return copy
    }
}

public struct FileOffer: Identifiable, Codable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let size: Int64
    public let mime: String
    public let createdAt: Int64
    public var status: String

    public init(
        id: String,
        name: String,
        size: Int64,
        mime: String,
        createdAt: Int64,
        status: String = "pending"
    ) {
        self.id = id
        self.name = name
        self.size = max(0, size)
        self.mime = mime.isEmpty ? "application/octet-stream" : mime
        self.createdAt = createdAt
        self.status = status
    }

    private enum CodingKeys: String, CodingKey {
        case id
        case name
        case size
        case mime
        case createdAt = "created_at"
        case status
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
        self.size = max(0, try c.decodeIfPresent(Int64.self, forKey: .size) ?? 0)
        let m = try c.decodeIfPresent(String.self, forKey: .mime)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        self.mime = m.isEmpty ? "application/octet-stream" : m
        self.createdAt = try c.decodeIfPresent(Int64.self, forKey: .createdAt) ?? 0
        self.status = try c.decodeIfPresent(String.self, forKey: .status) ?? "pending"
    }
}

public struct FileReceived: Identifiable, Codable, Equatable, Sendable {
    public let id: String
    public let name: String
    public let size: Int64
    public let mime: String
    public let createdAt: Int64

    public init(id: String, name: String, size: Int64, mime: String, createdAt: Int64) {
        self.id = id
        self.name = name
        self.size = max(0, size)
        self.mime = mime.isEmpty ? "application/octet-stream" : mime
        self.createdAt = createdAt
    }

    private enum CodingKeys: String, CodingKey {
        case id
        case name
        case size
        case mime
        case createdAt = "created_at"
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        self.id = try c.decode(String.self, forKey: .id)
        self.name = try c.decode(String.self, forKey: .name)
        self.size = max(0, try c.decodeIfPresent(Int64.self, forKey: .size) ?? 0)
        let m = try c.decodeIfPresent(String.self, forKey: .mime)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        self.mime = m.isEmpty ? "application/octet-stream" : m
        self.createdAt = try c.decodeIfPresent(Int64.self, forKey: .createdAt) ?? 0
    }
}

public struct PairedHost: Identifiable, Codable, Equatable, Sendable {
    public var id: String { serverId }
    public let serverId: String
    public var name: String
    public var address: String
    public var os: String
    public var cred: String
    public var lastUsedMs: Int64

    public init(
        serverId: String,
        name: String,
        address: String,
        os: String,
        cred: String,
        lastUsedMs: Int64
    ) {
        self.serverId = serverId
        self.name = name
        self.address = address
        self.os = os
        self.cred = cred
        self.lastUsedMs = lastUsedMs
    }
}

public struct DiscoveredHost: Identifiable, Equatable, Sendable {
    public var id: String { serverId }
    public let serviceName: String
    public let serverId: String
    public let displayName: String
    public let os: String
    public let host: String
    public let port: Int

    public var address: String {
        ProtocolV2.formatHostPort(host: host, port: port)
    }

    public init(
        serviceName: String,
        serverId: String,
        displayName: String,
        os: String,
        host: String,
        port: Int
    ) {
        self.serviceName = serviceName
        self.serverId = serverId
        self.displayName = displayName
        self.os = os
        self.host = host
        self.port = port
    }
}

public struct PairTarget: Equatable, Sendable {
    public let host: String
    public let port: Int
    public let token: String?
    public let serverId: String?
    public let serverName: String?

    public var address: String {
        ProtocolV2.formatHostPort(host: host, port: port)
    }

    public init(
        host: String,
        port: Int,
        token: String? = nil,
        serverId: String? = nil,
        serverName: String? = nil
    ) {
        self.host = host
        self.port = port
        self.token = token
        self.serverId = serverId
        self.serverName = serverName
    }
}

// MARK: - Decoded Server Messages

public enum ServerMessage: Equatable, Sendable {
    case welcome(
        protocolVersion: Int,
        serverId: String,
        serverName: String,
        os: String,
        version: String,
        trusted: Bool,
        paused: Bool,
        clipboardEnabled: Bool,
        prefs: HostPrefs
    )
    case pairPending(requestId: String, code: String, expiresIn: UInt64)
    case pairOk(
        cred: String,
        serverId: String,
        serverName: String,
        udpPort: UInt16?,
        udpToken: String?,
        fileToken: String?
    )
    case pairErr(code: String, message: String, retryAfterSecs: UInt64?)
    case clipboardData(text: String)
    case hostStatus(
        trusted: Bool,
        paused: Bool,
        serverName: String,
        clipboardEnabled: Bool,
        prefs: HostPrefs
    )
    case mediaStatus(MediaState)
    case fileOffer(FileOffer)
    case fileRemoved(id: String)
    case pong(ts: UInt64)
    case actionAck(action: String, message: String)
    case error(code: String, message: String)
}

// MARK: - ProtocolV2 Wire Codec

public enum ProtocolV2 {
    public static let version: UInt8 = 2
    public static let platform: String = "ios"
    public static let appVersion: String = "2.3.0"
    public static let q4Scale: Float = 16.0
    public static let defaultPort: Int = 8787

    public static let frameMove: UInt8 = 0x01
    public static let frameScroll: UInt8 = 0x02
    public static let frameButton: UInt8 = 0x03
    public static let framePinch: UInt8 = 0x04
    public static let frameGesture: UInt8 = 0x05

    public static let udpOpMove: UInt8 = 0x01
    public static let udpOpPing: UInt8 = 0x02
    public static let udpOpStop: UInt8 = 0x03
    public static let udpOpPong: UInt8 = 0x82
    public static let udpPingLen: Int = 9
    public static let udpStopLen: Int = 9
    public static let udpMoveLen: Int = 21

    public static func toQ4(_ px: Float) -> Int16 {
        guard px.isFinite else { return 0 }
        let scaled = (px * q4Scale).rounded(.toNearestOrAwayFromZero)
        let clamped = min(max(scaled, Float(Int16.min)), Float(Int16.max))
        return Int16(clamped)
    }

    public static func clampInt16(_ value: Int) -> Int16 {
        Int16(clamping: min(max(value, Int(Int16.min)), Int(Int16.max)))
    }

    // MARK: Binary Pointer Frames (Little-Endian)

    public static func moveFrame(dx: Float, dy: Float) -> Data {
        moveFrameQ4(dxQ4: Int(toQ4(dx)), dyQ4: Int(toQ4(dy)))
    }

    public static func moveFrameQ4(dxQ4: Int, dyQ4: Int) -> Data {
        var bytes = Data(capacity: 5)
        bytes.append(frameMove)
        appendLE(&bytes, clampInt16(dxQ4))
        appendLE(&bytes, clampInt16(dyQ4))
        return bytes
    }

    public static func scrollFrame(phase: ScrollPhase, dx: Float, dy: Float) -> Data {
        scrollFrameQ4(phase: phase, dxQ4: Int(toQ4(dx)), dyQ4: Int(toQ4(dy)))
    }

    public static func scrollFrameQ4(phase: ScrollPhase, dxQ4: Int, dyQ4: Int) -> Data {
        var bytes = Data(capacity: 6)
        bytes.append(frameScroll)
        bytes.append(phase.rawValue)
        appendLE(&bytes, clampInt16(dxQ4))
        appendLE(&bytes, clampInt16(dyQ4))
        return bytes
    }

    public static func buttonFrame(btn: MouseBtn, action: ButtonAction, count: UInt8 = 0) -> Data {
        Data([frameButton, btn.rawValue, action.rawValue, min(count, 3)])
    }

    public static func pinchFrame(phase: ScrollPhase, deltaPermille: Int) -> Data {
        var bytes = Data(capacity: 4)
        bytes.append(framePinch)
        bytes.append(phase.rawValue)
        appendLE(&bytes, clampInt16(deltaPermille))
        return bytes
    }

    public static func gestureFrame(fingers: UInt8, dir: GestureDir) -> Data {
        Data([frameGesture, fingers, dir.rawValue])
    }

    // MARK: UDP Fast-Path Datagrams (Little-Endian)

    public static func parseUdpTokenHex(_ hex: String?) -> UInt64? {
        guard let raw = hex?.trimmingCharacters(in: .whitespacesAndNewlines), !raw.isEmpty else {
            return nil
        }
        return UInt64(raw, radix: 16)
    }

    public static func udpPing(token: UInt64) -> Data {
        var bytes = Data(capacity: udpPingLen)
        bytes.append(udpOpPing)
        appendLE(&bytes, token)
        return bytes
    }

    public static func udpStop(token: UInt64) -> Data {
        var bytes = Data(capacity: udpStopLen)
        bytes.append(udpOpStop)
        appendLE(&bytes, token)
        return bytes
    }

    public static func udpMove(token: UInt64, seq: UInt32, cumXQ4: Int32, cumYQ4: Int32) -> Data {
        var bytes = Data(capacity: udpMoveLen)
        bytes.append(udpOpMove)
        appendLE(&bytes, token)
        appendLE(&bytes, seq)
        appendLE(&bytes, cumXQ4)
        appendLE(&bytes, cumYQ4)
        return bytes
    }

    public static func isUdpPong(_ data: Data, expectedToken: UInt64) -> Bool {
        guard data.count == udpPingLen else { return false }
        let start = data.startIndex
        guard data[start] == udpOpPong else { return false }
        var rawToken: UInt64 = 0
        for i in 0..<8 {
            rawToken |= UInt64(data[start + 1 + i]) << (i * 8)
        }
        return rawToken == expectedToken
    }

    private static func appendLE<T: FixedWidthInteger>(_ data: inout Data, _ value: T) {
        var le = value.littleEndian
        withUnsafeBytes(of: &le) { buf in
            data.append(contentsOf: buf)
        }
    }

    // MARK: JSON Control Frame Encoders (Client -> Server)

    private struct HelloPayload: Encodable {
        let type = "hello"
        let protocolVersion: UInt8
        let deviceId: String
        let deviceName: String
        let platform: String
        let appVersion: String

        enum CodingKeys: String, CodingKey {
            case type
            case protocolVersion = "protocol"
            case deviceId = "device_id"
            case deviceName = "device_name"
            case platform
            case appVersion = "app_version"
        }
    }

    private struct PairCredPayload: Encodable {
        let type = "pair_cred"
        let cred: String
    }

    private struct PairTokenPayload: Encodable {
        let type = "pair_token"
        let token: String
    }

    private struct PairRequestPayload: Encodable {
        let type = "pair_request"
    }

    private struct PairCodePayload: Encodable {
        let type = "pair_code"
        let code: String
    }

    private struct KeyPayload: Encodable {
        let type = "key"
        let key: String
        let down: Bool
    }

    private struct KeyTapPayload: Encodable {
        let type = "key_tap"
        let key: String
    }

    private struct KeyComboPayload: Encodable {
        let type = "key_combo"
        let keys: [String]
    }

    private struct ModifiersPayload: Encodable {
        let type = "modifiers"
        let cmd: Bool
        let alt: Bool
        let ctrl: Bool
        let shift: Bool
    }

    private struct TextPayload: Encodable {
        let type = "text"
        let text: String
    }

    private struct BackspacePayload: Encodable {
        let type = "backspace"
        let count: UInt32
    }

    private struct MediaPayload: Encodable {
        let type = "media"
        let action: String
    }

    private struct ClipboardSetPayload: Encodable {
        let type = "clipboard_set"
        let text: String
        let paste: Bool?
    }

    private struct ClipboardSetImagePayload: Encodable {
        let type = "clipboard_set_image"
        let mime: String
        let dataB64: String
        let paste: Bool?

        enum CodingKeys: String, CodingKey {
            case type
            case mime
            case dataB64 = "data_b64"
            case paste
        }
    }

    private struct ClipboardGetPayload: Encodable {
        let type = "clipboard_get"
    }

    private struct OpenUrlPayload: Encodable {
        let type = "open_url"
        let url: String
    }

    private struct FileAckPayload: Encodable {
        let type = "file_ack"
        let id: String
        let status: String
    }

    private struct UpdatePrefsPayload: Encodable {
        let type = "update_prefs"
        let naturalScroll: Bool?
        let g3Up: String?
        let g3Down: String?
        let g3Left: String?
        let g3Right: String?

        enum CodingKeys: String, CodingKey {
            case type
            case naturalScroll = "natural_scroll"
            case g3Up = "g3_up"
            case g3Down = "g3_down"
            case g3Left = "g3_left"
            case g3Right = "g3_right"
        }
    }

    private struct PingPayload: Encodable {
        let type = "ping"
        let ts: UInt64
        let rttMs: UInt32?

        enum CodingKeys: String, CodingKey {
            case type
            case ts
            case rttMs = "rtt_ms"
        }
    }

    private static func encodeJSON<T: Encodable>(_ value: T) -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        guard let data = try? encoder.encode(value),
              let str = String(data: data, encoding: .utf8) else {
            return "{}"
        }
        return str
    }

    public static func helloJSON(
        deviceId: String,
        deviceName: String,
        appVersion: String = ProtocolV2.appVersion
    ) -> String {
        encodeJSON(
            HelloPayload(
                protocolVersion: version,
                deviceId: deviceId,
                deviceName: deviceName,
                platform: platform,
                appVersion: appVersion
            )
        )
    }

    public static func pairCredJSON(_ cred: String) -> String {
        encodeJSON(PairCredPayload(cred: cred))
    }

    public static func pairTokenJSON(_ token: String) -> String {
        encodeJSON(PairTokenPayload(token: token))
    }

    public static func pairRequestJSON() -> String {
        encodeJSON(PairRequestPayload())
    }

    public static func pairCodeJSON(_ code: String) -> String {
        encodeJSON(PairCodePayload(code: code))
    }

    public static func keyJSON(_ key: String, down: Bool) -> String {
        encodeJSON(KeyPayload(key: key, down: down))
    }

    public static func keyTapJSON(_ key: String) -> String {
        encodeJSON(KeyTapPayload(key: key))
    }

    public static func keyComboJSON(_ keys: [String]) -> String {
        encodeJSON(KeyComboPayload(keys: keys))
    }

    public static func modifiersJSON(cmd: Bool, alt: Bool, ctrl: Bool, shift: Bool) -> String {
        encodeJSON(ModifiersPayload(cmd: cmd, alt: alt, ctrl: ctrl, shift: shift))
    }

    public static func textJSON(_ text: String) -> String {
        encodeJSON(TextPayload(text: text))
    }

    public static func backspaceJSON(count: Int = 1) -> String {
        let clamped = UInt32(min(max(count, 1), 100))
        return encodeJSON(BackspacePayload(count: clamped))
    }

    public static func mediaJSON(_ action: MediaAction) -> String {
        encodeJSON(MediaPayload(action: action.rawValue))
    }

    public static func mediaJSON(rawAction: String) -> String {
        encodeJSON(MediaPayload(action: rawAction))
    }

    public static func clipboardSetJSON(_ text: String, paste: Bool = false) -> String {
        encodeJSON(ClipboardSetPayload(text: text, paste: paste ? true : nil))
    }

    public static func clipboardSetImageJSON(mime: String, dataB64: String, paste: Bool = false) -> String {
        encodeJSON(ClipboardSetImagePayload(mime: mime, dataB64: dataB64, paste: paste ? true : nil))
    }

    public static func clipboardGetJSON() -> String {
        encodeJSON(ClipboardGetPayload())
    }

    public static func openUrlJSON(_ url: String) -> String {
        encodeJSON(OpenUrlPayload(url: url))
    }

    public static func fileAckJSON(id: String, status: String) -> String {
        encodeJSON(FileAckPayload(id: id, status: status))
    }

    public static func updatePrefsJSON(
        naturalScroll: Bool? = nil,
        g3Up: String? = nil,
        g3Down: String? = nil,
        g3Left: String? = nil,
        g3Right: String? = nil
    ) -> String {
        encodeJSON(
            UpdatePrefsPayload(
                naturalScroll: naturalScroll,
                g3Up: g3Up,
                g3Down: g3Down,
                g3Left: g3Left,
                g3Right: g3Right
            )
        )
    }

    public static func pingJSON(ts: UInt64, rttMs: UInt32? = nil) -> String {
        encodeJSON(PingPayload(ts: ts, rttMs: rttMs))
    }

    // MARK: JSON Control Frame Decoder (Server -> Client)

    private struct RawTypeEnvelope: Decodable {
        let type: String
    }

    private struct RawWelcome: Decodable {
        let protocolVersion: Int?
        let serverId: String?
        let serverName: String?
        let os: String?
        let version: String?
        let trusted: Bool?
        let paused: Bool?
        let clipboardEnabled: Bool?
        let prefs: HostPrefs?

        enum CodingKeys: String, CodingKey {
            case protocolVersion = "protocol"
            case serverId = "server_id"
            case serverName = "server_name"
            case os
            case version
            case trusted
            case paused
            case clipboardEnabled = "clipboard_enabled"
            case prefs
        }
    }

    private struct RawPairPending: Decodable {
        let requestId: String?
        let code: String?
        let expiresIn: UInt64?

        enum CodingKeys: String, CodingKey {
            case requestId = "request_id"
            case code
            case expiresIn = "expires_in"
        }
    }

    private struct RawPairOk: Decodable {
        let cred: String?
        let serverId: String?
        let serverName: String?
        let udpPort: UInt16?
        let udpToken: String?
        let fileToken: String?

        enum CodingKeys: String, CodingKey {
            case cred
            case serverId = "server_id"
            case serverName = "server_name"
            case udpPort = "udp_port"
            case udpToken = "udp_token"
            case fileToken = "file_token"
        }
    }

    private struct RawPairErr: Decodable {
        let code: String?
        let message: String?
        let retryAfterSecs: UInt64?

        enum CodingKeys: String, CodingKey {
            case code
            case message
            case retryAfterSecs = "retry_after_secs"
        }
    }

    private struct RawClipboardData: Decodable {
        let text: String?
    }

    private struct RawHostStatus: Decodable {
        let trusted: Bool?
        let paused: Bool?
        let serverName: String?
        let clipboardEnabled: Bool?
        let prefs: HostPrefs?

        enum CodingKeys: String, CodingKey {
            case trusted
            case paused
            case serverName = "server_name"
            case clipboardEnabled = "clipboard_enabled"
            case prefs
        }
    }

    private struct RawFileRemoved: Decodable {
        let id: String?
    }

    private struct RawPong: Decodable {
        let ts: UInt64?
    }

    private struct RawActionAck: Decodable {
        let action: String?
        let message: String?
    }

    private struct RawError: Decodable {
        let code: String?
        let message: String?
    }

    public static func decodeServerMessage(_ jsonString: String) -> ServerMessage? {
        guard let data = jsonString.data(using: .utf8) else { return nil }
        return decodeServerMessage(data)
    }

    public static func decodeServerMessage(_ data: Data) -> ServerMessage? {
        let decoder = JSONDecoder()
        guard let envelope = try? decoder.decode(RawTypeEnvelope.self, from: data) else {
            return nil
        }

        switch envelope.type {
        case "welcome":
            guard let m = try? decoder.decode(RawWelcome.self, from: data) else { return nil }
            return .welcome(
                protocolVersion: m.protocolVersion ?? Int(version),
                serverId: m.serverId ?? "",
                serverName: m.serverName ?? "Mac",
                os: m.os ?? "macos",
                version: m.version ?? "",
                trusted: m.trusted ?? true,
                paused: m.paused ?? false,
                clipboardEnabled: m.clipboardEnabled ?? true,
                prefs: m.prefs ?? .default
            )

        case "pair_pending":
            guard let m = try? decoder.decode(RawPairPending.self, from: data) else { return nil }
            return .pairPending(
                requestId: m.requestId ?? "",
                code: m.code ?? "",
                expiresIn: m.expiresIn ?? 60
            )

        case "pair_ok":
            guard let m = try? decoder.decode(RawPairOk.self, from: data) else { return nil }
            let cleanFileToken = m.fileToken?.trimmingCharacters(in: .whitespacesAndNewlines)
            let cleanUdpToken = m.udpToken?.trimmingCharacters(in: .whitespacesAndNewlines)
            return .pairOk(
                cred: m.cred ?? "",
                serverId: m.serverId ?? "",
                serverName: m.serverName ?? "Mac",
                udpPort: m.udpPort,
                udpToken: (cleanUdpToken?.isEmpty == false) ? cleanUdpToken : nil,
                fileToken: (cleanFileToken?.isEmpty == false) ? cleanFileToken : nil
            )

        case "pair_err":
            guard let m = try? decoder.decode(RawPairErr.self, from: data) else { return nil }
            return .pairErr(
                code: m.code ?? "error",
                message: m.message ?? "配对失败",
                retryAfterSecs: m.retryAfterSecs
            )

        case "clipboard_data":
            guard let m = try? decoder.decode(RawClipboardData.self, from: data) else { return nil }
            return .clipboardData(text: m.text ?? "")

        case "host_status":
            guard let m = try? decoder.decode(RawHostStatus.self, from: data) else { return nil }
            return .hostStatus(
                trusted: m.trusted ?? true,
                paused: m.paused ?? false,
                serverName: m.serverName ?? "",
                clipboardEnabled: m.clipboardEnabled ?? true,
                prefs: m.prefs ?? .default
            )

        case "media_status":
            guard let m = try? decoder.decode(MediaState.self, from: data) else { return nil }
            return .mediaStatus(m)

        case "file_offer":
            guard let offer = try? decoder.decode(FileOffer.self, from: data),
                  !offer.id.isEmpty,
                  !offer.name.isEmpty else {
                return nil
            }
            return .fileOffer(offer)

        case "file_removed":
            guard let m = try? decoder.decode(RawFileRemoved.self, from: data),
                  let id = m.id?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !id.isEmpty else {
                return nil
            }
            return .fileRemoved(id: id)

        case "pong":
            guard let m = try? decoder.decode(RawPong.self, from: data),
                  let ts = m.ts else {
                return nil
            }
            return .pong(ts: ts)

        case "action_ack":
            guard let m = try? decoder.decode(RawActionAck.self, from: data) else { return nil }
            return .actionAck(action: m.action ?? "", message: m.message ?? "")

        case "error":
            guard let m = try? decoder.decode(RawError.self, from: data) else { return nil }
            return .error(code: m.code ?? "error", message: m.message ?? "连接异常")

        default:
            return nil
        }
    }

    // MARK: Formatting & Parsing Utilities

    public static func formatHostPort(host: String, port: Int) -> String {
        let trimmed = host.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.contains(":") && !trimmed.hasPrefix("[") && !trimmed.hasSuffix("]") {
            return "[\(trimmed)]:\(port)"
        }
        return "\(trimmed):\(port)"
    }

    public static func extractHost(from address: String) -> String {
        let trimmed = address.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasPrefix("[") {
            if let end = trimmed.firstIndex(of: "]") {
                return String(trimmed[trimmed.index(after: trimmed.startIndex)..<end])
            }
        }
        if let colon = trimmed.lastIndex(of: ":"),
           trimmed.firstIndex(of: ":") == colon {
            return String(trimmed[..<colon])
        }
        return trimmed
    }

    /// RFC 3986 UTF-8 percent-encoder for `X-Palm-Filename` HTTP header (matches Rust `percent_encode_utf8`).
    public static func encodeFilenameRfc3986(_ name: String) -> String {
        let hexChars: [Character] = Array("0123456789ABCDEF")
        var out = String()
        out.reserveCapacity(name.utf8.count * 2)
        for byte in name.utf8 {
            let isUnreserved =
                (byte >= 0x41 && byte <= 0x5A) || // A-Z
                (byte >= 0x61 && byte <= 0x7A) || // a-z
                (byte >= 0x30 && byte <= 0x39) || // 0-9
                byte == 0x2D || // -
                byte == 0x5F || // _
                byte == 0x2E || // .
                byte == 0x7E    // ~
            if isUnreserved {
                out.append(Character(UnicodeScalar(byte)))
            } else {
                out.append("%")
                out.append(hexChars[Int(byte >> 4)])
                out.append(hexChars[Int(byte & 0x0F)])
            }
        }
        return out
    }

    public static func formatBytes(_ bytes: Int64) -> String {
        let b = max(0, bytes)
        let kb: Double = 1024.0
        let mb: Double = kb * 1024.0
        let gb: Double = mb * 1024.0
        if Double(b) >= gb {
            return String(format: "%.2f GB", Double(b) / gb)
        } else if Double(b) >= mb {
            return String(format: "%.1f MB", Double(b) / mb)
        } else if Double(b) >= kb {
            return String(format: "%.1f KB", Double(b) / kb)
        } else {
            return "\(b) B"
        }
    }

    public static func formatSpeed(_ bytesPerSec: Int64) -> String {
        guard bytesPerSec > 0 else { return "" }
        return "\(formatBytes(bytesPerSec))/s"
    }

    public static func formatCode6(_ code: String) -> String {
        let digits = code.filter { $0.isNumber }
        if digits.count == 6 {
            let split = digits.index(digits.startIndex, offsetBy: 3)
            return "\(digits[..<split]) \(digits[split...])"
        }
        return code.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    public static func extractFirstHttpUrl(_ raw: String?) -> String? {
        guard let text = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else {
            return nil
        }
        let pattern = #"https?://[^\s<>"'{}|\\^`\[\]\u2018-\u201F\u3000-\u303F\uFF00-\uFFEF]+"#
        guard let regex = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]) else {
            return nil
        }
        let range = NSRange(text.startIndex..<text.endIndex, in: text)
        guard let match = regex.firstMatch(in: text, options: [], range: range),
              let swiftRange = Range(match.range, in: text) else {
            return nil
        }

        var candidate = String(text[swiftRange])
        let trailingPunct = Set(".,;:!?)]}>")
        while let last = candidate.last, trailingPunct.contains(last) {
            if last == ")" {
                let openCount = candidate.filter { $0 == "(" }.count
                let closeCount = candidate.filter { $0 == ")" }.count
                if openCount >= closeCount {
                    break
                }
            }
            candidate.removeLast()
        }

        let lower = candidate.lowercased()
        let afterScheme: Substring
        if lower.hasPrefix("https://") {
            afterScheme = candidate.dropFirst(8)
        } else if lower.hasPrefix("http://") {
            afterScheme = candidate.dropFirst(7)
        } else {
            return nil
        }

        let hostPart = afterScheme
            .split(separator: "/", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? ""
        let cleanHost = hostPart
            .split(separator: "?", maxSplits: 1, omittingEmptySubsequences: false).first
            .flatMap { $0.split(separator: "#", maxSplits: 1, omittingEmptySubsequences: false).first }
            .map(String.init) ?? ""

        guard !cleanHost.isEmpty, !cleanHost.hasPrefix("-") else { return nil }
        return candidate
    }
}

// MARK: - Top-level Convenience Functions

public func encodeFilenameRfc3986(_ name: String) -> String {
    ProtocolV2.encodeFilenameRfc3986(name)
}

public func formatBytes(_ bytes: Int64) -> String {
    ProtocolV2.formatBytes(bytes)
}

public func formatCode6(_ code: String) -> String {
    ProtocolV2.formatCode6(code)
}

public func extractFirstHttpUrl(_ raw: String?) -> String? {
    ProtocolV2.extractFirstHttpUrl(raw)
}

// MARK: - PairUriParser

public enum PairUriParser {
    /// Parses `palm://pair?h=...&p=...&t=...&id=...&n=...`, `http(s)://host:port[/][#t=... | ?t=...]`,
    /// or `host:port` / `host` (default port 8787), safely supporting bracketed IPv6 literals.
    public static func parse(_ rawInput: String) -> PairTarget? {
        let raw = rawInput.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !raw.isEmpty else { return nil }

        let lower = raw.lowercased()

        // 1. palm://pair?h=...&p=...&t=...&id=...&n=...
        if lower.hasPrefix("palm://") {
            guard let comps = URLComponents(string: raw) else { return nil }
            let params = queryMap(from: comps.percentEncodedQuery ?? "")
            guard let host = params["h"]?.trimmingCharacters(in: .whitespacesAndNewlines), !host.isEmpty else {
                return nil
            }
            let port = parseValidPort(params["p"]) ?? ProtocolV2.defaultPort
            let token = nonEmpty(params["t"])
            let serverId = nonEmpty(params["id"])
            let serverName = nonEmpty(params["n"])
            return PairTarget(
                host: stripBrackets(host),
                port: port,
                token: token,
                serverId: serverId,
                serverName: serverName
            )
        }

        // 2. http:// or https://
        if lower.hasPrefix("http://") || lower.hasPrefix("https://") {
            guard let comps = URLComponents(string: raw),
                  let rawHost = comps.host?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !rawHost.isEmpty else {
                return nil
            }
            let port = comps.port.flatMap { (1...65535).contains($0) ? $0 : nil } ?? ProtocolV2.defaultPort
            let queryParams = queryMap(from: comps.percentEncodedQuery ?? "")
            let fragParams = queryMap(from: comps.percentEncodedFragment ?? "")
            let token = nonEmpty(queryParams["t"]) ?? nonEmpty(fragParams["t"])
            let serverId = nonEmpty(queryParams["id"]) ?? nonEmpty(fragParams["id"])
            let serverName = nonEmpty(queryParams["n"]) ?? nonEmpty(fragParams["n"])
            return PairTarget(
                host: stripBrackets(rawHost),
                port: port,
                token: token,
                serverId: serverId,
                serverName: serverName
            )
        }

        // 3. Bare host[:port] or [ipv6][:port] (optionally with trailing /path)
        let authority: String
        if let slash = raw.firstIndex(of: "/") {
            authority = String(raw[..<slash]).trimmingCharacters(in: .whitespacesAndNewlines)
        } else {
            authority = raw
        }
        guard !authority.isEmpty else { return nil }

        // Bracketed IPv6: [fe80::1]:8787 or [::1]
        if authority.hasPrefix("[") {
            guard let closeIdx = authority.firstIndex(of: "]") else { return nil }
            let host = String(authority[authority.index(after: authority.startIndex)..<closeIdx])
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !host.isEmpty else { return nil }
            let rest = authority[authority.index(after: closeIdx)...]
            if rest.isEmpty {
                return PairTarget(host: host, port: ProtocolV2.defaultPort)
            }
            guard rest.hasPrefix(":") else { return nil }
            let portStr = String(rest.dropFirst())
            guard let port = parseValidPort(portStr) else { return nil }
            return PairTarget(host: host, port: port)
        }

        // Unbracketed IPv6 (multiple colons without port): e.g. fe80::1 or ::1
        let colonCount = authority.filter { $0 == ":" }.count
        if colonCount > 1 {
            return PairTarget(host: authority, port: ProtocolV2.defaultPort)
        }

        // IPv4 or hostname with optional :port
        if let colon = authority.firstIndex(of: ":") {
            let host = String(authority[..<colon]).trimmingCharacters(in: .whitespacesAndNewlines)
            let portStr = String(authority[authority.index(after: colon)...]).trimmingCharacters(in: .whitespacesAndNewlines)
            guard !host.isEmpty, !host.contains(where: { $0.isWhitespace }) else { return nil }
            if portStr.isEmpty {
                return PairTarget(host: host, port: ProtocolV2.defaultPort)
            }
            guard let port = parseValidPort(portStr) else { return nil }
            return PairTarget(host: host, port: port)
        }

        guard !authority.contains(where: { $0.isWhitespace }) else { return nil }
        return PairTarget(host: authority, port: ProtocolV2.defaultPort)
    }

    private static func queryMap(from encoded: String) -> [String: String] {
        guard !encoded.isEmpty else { return [:] }
        var out: [String: String] = [:]
        for pair in encoded.split(separator: "&") {
            guard let eq = pair.firstIndex(of: "=") else { continue }
            let rawK = String(pair[..<eq]).replacingOccurrences(of: "+", with: " ")
            let rawV = String(pair[pair.index(after: eq)...]).replacingOccurrences(of: "+", with: " ")
            let k = rawK.removingPercentEncoding ?? rawK
            let v = rawV.removingPercentEncoding ?? rawV
            if !k.isEmpty {
                out[k] = v
            }
        }
        return out
    }

    private static func parseValidPort(_ raw: String?) -> Int? {
        guard let s = raw?.trimmingCharacters(in: .whitespacesAndNewlines),
              let port = Int(s),
              (1...65535).contains(port) else {
            return nil
        }
        return port
    }

    private static func nonEmpty(_ raw: String?) -> String? {
        guard let s = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !s.isEmpty else {
            return nil
        }
        return s
    }

    private static func stripBrackets(_ host: String) -> String {
        if host.hasPrefix("[") && host.hasSuffix("]") && host.count >= 2 {
            return String(host.dropFirst().dropLast())
        }
        return host
    }
}
