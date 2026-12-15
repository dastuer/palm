import Combine
import Foundation
import UIKit

// MARK: - Connection State

public enum ConnectionState: Equatable {
    case idle
    case connecting(label: String)
    case pendingApproval(hostName: String, requestId: String, code: String, expiresAt: Date)
    case connected(serverId: String, hostName: String, rttMs: Int)
    case busy(holderName: String)
    case offline(message: String)

    public var isConnected: Bool {
        if case .connected = self { return true }
        return false
    }

    public var connectedServerId: String? {
        if case .connected(let id, _, _) = self { return id }
        return nil
    }
}

// MARK: - PalmConnection

@MainActor
public final class PalmConnection: ObservableObject {
    @Published public private(set) var state: ConnectionState = .idle
    @Published public private(set) var targetAddress: String?
    @Published public private(set) var targetServerId: String?
    @Published public private(set) var fileToken: String?
    @Published public private(set) var hostOs: String = "macos"
    @Published public private(set) var hostTrusted: Bool = true
    @Published public private(set) var hostPaused: Bool = false
    @Published public private(set) var clipboardEnabled: Bool = true
    @Published public private(set) var hostPrefs: HostPrefs = .default
    @Published public private(set) var modifiers: ModifierState = .none
    @Published public private(set) var media: MediaState = .empty
    @Published public private(set) var appSwitcherActive: Bool = false

    public let toastPublisher = PassthroughSubject<String, Never>()
    public let clipboardPublisher = PassthroughSubject<String, Never>()
    public let actionAckPublisher = PassthroughSubject<String, Never>()
    public let fileOfferPublisher = PassthroughSubject<FileOffer, Never>()
    public let fileRemovedPublisher = PassthroughSubject<String, Never>()

    private let prefsStore: PrefsStore
    private let udpFastPath = UdpFastPath()

    private var urlSession: URLSession!
    private let wsDelegateProxy = WebSocketDelegateProxy()
    private var webSocketTask: URLSessionWebSocketTask?
    private var generation: UInt64 = 0

    private var inForeground: Bool = true
    private var wantsConnection: Bool = false
    private var currentAddress: String?
    private var currentLabel: String = ""
    private var currentCred: String?
    private var currentToken: String?
    private var currentServerId: String?
    private var currentHostName: String = "Mac"
    private var lastUdpPort: UInt16?
    private var lastUdpToken: String?

    private var lastPingSentMs: UInt64 = 0
    private var retryCount: Int = 0
    private var pingTask: Task<Void, Never>?
    private var reconnectTask: Task<Void, Never>?
    private var receiveTask: Task<Void, Never>?

    private var switcherModifier: String = "cmd"
    private var gestureSwitcherActive: Bool = false

    public init(prefsStore: PrefsStore) {
        self.prefsStore = prefsStore

        let config = URLSessionConfiguration.default
        config.waitsForConnectivity = false
        config.timeoutIntervalForRequest = 6
        config.timeoutIntervalForResource = 0
        self.urlSession = URLSession(configuration: config, delegate: wsDelegateProxy, delegateQueue: nil)

        wsDelegateProxy.onOpen = { [weak self] task in
            Task { @MainActor [weak self] in
                self?.handleSocketOpened(task: task)
            }
        }
        wsDelegateProxy.onClose = { [weak self] task, _, _ in
            Task { @MainActor [weak self] in
                self?.handleSocketClosed(task: task)
            }
        }
        wsDelegateProxy.onCompleteWithError = { [weak self] task, error in
            Task { @MainActor [weak self] in
                if let error {
                    self?.handleSocketFailure(task: task, error: error)
                }
            }
        }
    }

    deinit {
        pingTask?.cancel()
        reconnectTask?.cancel()
        receiveTask?.cancel()
        udpFastPath.stop(sendStopPacket: false)
    }

    // MARK: - Lifecycle & Connection Entrypoints

    public func autoConnectLastHost() {
        guard let lastId = prefsStore.lastServerId,
              let host = prefsStore.findHost(serverId: lastId) else {
            return
        }
        connectToPaired(host)
    }

    public func onForeground() {
        inForeground = true
        guard wantsConnection else { return }
        switch state {
        case .offline, .idle, .busy:
            retryCount = 0
            openSocket()
        default:
            break
        }
    }

    public func onBackground() {
        inForeground = false
        if appSwitcherActive || gestureSwitcherActive {
            endAppSwitcher(cancel: true)
        }
        if modifiers.anyActive {
            applyModifiers(.none)
        }
        // Close socket cleanly without clearing `wantsConnection` so foreground resumes seamlessly.
        stopInternal(clearIntent: false, sendUdpStop: true)
        gestureSwitcherActive = false
        if case .connected = state {
            state = .offline(message: "后台暂停连接")
        }
        appSwitcherActive = false
    }

    public func connectToPaired(_ host: PairedHost) {
        stopInternal(clearIntent: false, sendUdpStop: true)
        wantsConnection = true
        currentAddress = host.address
        currentLabel = host.name
        currentCred = host.cred.isEmpty ? prefsStore.credential(for: host.serverId) : host.cred
        currentToken = nil
        currentServerId = host.serverId
        currentHostName = host.name
        retryCount = 0
        openSocket()
    }

    public func connectDiscovered(_ host: DiscoveredHost) {
        if let saved = prefsStore.findHost(serverId: host.serverId) {
            prefsStore.updateAddress(serverId: host.serverId, address: host.address, name: host.displayName)
            var updated = saved
            updated.address = host.address
            updated.name = host.displayName
            connectToPaired(updated)
            return
        }
        stopInternal(clearIntent: false, sendUdpStop: true)
        wantsConnection = true
        currentAddress = host.address
        currentLabel = host.displayName
        currentCred = nil
        currentToken = nil
        currentServerId = host.serverId
        currentHostName = host.displayName
        retryCount = 0
        openSocket()
    }

    public func connectWithTarget(_ target: PairTarget) {
        if target.token == nil, let sid = target.serverId, let saved = prefsStore.findHost(serverId: sid) {
            var updated = saved
            updated.address = target.address
            if let n = target.serverName, !n.isEmpty { updated.name = n }
            connectToPaired(updated)
            return
        }
        stopInternal(clearIntent: false, sendUdpStop: true)
        wantsConnection = true
        currentAddress = target.address
        currentLabel = target.serverName ?? target.address
        currentCred = nil
        currentToken = target.token
        currentServerId = target.serverId
        currentHostName = target.serverName ?? target.address
        retryCount = 0
        openSocket()
    }

    public func disconnect() {
        if appSwitcherActive || gestureSwitcherActive {
            endAppSwitcher(cancel: true)
        }
        stopInternal(clearIntent: true, sendUdpStop: true)
        gestureSwitcherActive = false
        state = .idle
        modifiers = .none
        media = .empty
        appSwitcherActive = false
        fileToken = nil
    }

    public func submitPairCode(_ code: String) {
        sendTextFrame(ProtocolV2.pairCodeJSON(code))
    }

    public func cancelPendingPair() {
        disconnect()
    }

    // MARK: - Input & Control Sending

    public func sendBinary(_ data: Data) {
        guard let task = webSocketTask else { return }
        task.send(.data(data)) { _ in }
    }

    public func sendMoveQ4(dxQ4: Int, dyQ4: Int) {
        if !hostPaused && udpFastPath.sendMove(dxQ4: dxQ4, dyQ4: dyQ4) {
            return
        }
        sendBinary(ProtocolV2.moveFrameQ4(dxQ4: dxQ4, dyQ4: dyQ4))
    }

    public func sendMoveStop() {
        udpFastPath.sendStrokeStop()
    }

    public func sendTextFrame(_ json: String) {
        guard let task = webSocketTask else { return }
        task.send(.string(json)) { _ in }
    }

    public func sendText(_ text: String) {
        guard !text.isEmpty else { return }
        sendTextFrame(ProtocolV2.textJSON(text))
    }

    public func sendBackspace(count: Int = 1) {
        sendTextFrame(ProtocolV2.backspaceJSON(count: count))
    }

    public func sendKeyTap(_ key: String) {
        if modifiers.anyActive {
            sendTextFrame(ProtocolV2.keyComboJSON(modifiers.activeKeyNames() + [key]))
            clearStickyModifiers()
        } else {
            sendTextFrame(ProtocolV2.keyTapJSON(key))
        }
    }

    public func sendCombo(_ keys: [String]) {
        sendTextFrame(ProtocolV2.keyComboJSON(keys))
        clearStickyModifiers()
    }

    public func sendKey(_ key: String, down: Bool) {
        sendTextFrame(ProtocolV2.keyJSON(key, down: down))
    }

    public func sendMedia(_ action: MediaAction) {
        sendTextFrame(ProtocolV2.mediaJSON(action))
    }

    public func sendMedia(rawAction: String) {
        sendTextFrame(ProtocolV2.mediaJSON(rawAction: rawAction))
    }

    public func pushClipboard(_ text: String, paste: Bool = false) {
        guard !text.isEmpty else {
            toastPublisher.send("手机剪贴板为空")
            return
        }
        sendTextFrame(ProtocolV2.clipboardSetJSON(text, paste: paste))
        if !paste {
            toastPublisher.send("已发送到电脑剪贴板")
        }
    }

    public func pushImageClipboard(mime: String, dataB64: String, paste: Bool = false) {
        guard !dataB64.isEmpty else { return }
        sendTextFrame(ProtocolV2.clipboardSetImageJSON(mime: mime, dataB64: dataB64, paste: paste))
    }

    public func pullClipboard() {
        sendTextFrame(ProtocolV2.clipboardGetJSON())
    }

    public func openUrl(_ url: String) {
        let trimmed = url.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        sendTextFrame(ProtocolV2.openUrlJSON(trimmed))
    }

    public func sendFileAck(id: String, status: String) {
        guard !id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        sendTextFrame(ProtocolV2.fileAckJSON(id: id, status: status))
    }

    public func updateHostPrefs(
        naturalScroll: Bool? = nil,
        g3Up: String? = nil,
        g3Down: String? = nil,
        g3Left: String? = nil,
        g3Right: String? = nil
    ) {
        sendTextFrame(
            ProtocolV2.updatePrefsJSON(
                naturalScroll: naturalScroll,
                g3Up: g3Up,
                g3Down: g3Down,
                g3Left: g3Left,
                g3Right: g3Right
            )
        )
    }

    // MARK: - 3-State Modifiers

    public func tapModifier(_ key: ModKey, lock: Bool = false) {
        let next = modifiers.toggled(key, lock: lock)
        applyModifiers(next)
    }

    public func clearStickyModifiers() {
        let next = modifiers.clearStickyOnly()
        if next != modifiers {
            applyModifiers(next)
        }
    }

    private func applyModifiers(_ next: ModifierState) {
        modifiers = next
        sendTextFrame(
            ProtocolV2.modifiersJSON(
                cmd: next.cmd.isActive,
                alt: next.alt.isActive,
                ctrl: next.ctrl.isActive,
                shift: next.shift.isActive
            )
        )
    }

    // MARK: - Interactive OS App Switcher

    public func startAppSwitcher(forward: Bool = true, persistent: Bool = true) {
        guard state.isConnected, !hostPaused else { return }
        if appSwitcherActive || gestureSwitcherActive {
            if persistent && !appSwitcherActive {
                appSwitcherActive = true
            }
            sendTabStep(forward: forward)
            return
        }
        if modifiers.anyActive {
            applyModifiers(.none)
        }
        let mod = hostOs.lowercased() == "macos" ? "cmd" : "alt"
        switcherModifier = mod
        if persistent {
            appSwitcherActive = true
        } else {
            gestureSwitcherActive = true
        }
        sendTextFrame(ProtocolV2.keyJSON(mod, down: true))
        sendTabStep(forward: forward)
    }

    public func stepAppSwitcher(forward: Bool) {
        guard appSwitcherActive || gestureSwitcherActive else { return }
        sendTabStep(forward: forward)
    }

    public func endAppSwitcher(cancel: Bool) {
        guard appSwitcherActive || gestureSwitcherActive else { return }
        gestureSwitcherActive = false
        if cancel {
            sendTextFrame(ProtocolV2.keyTapJSON("esc"))
        }
        sendTextFrame(ProtocolV2.keyJSON(switcherModifier, down: false))
        if appSwitcherActive {
            appSwitcherActive = false
        }
    }

    public func confirmAppSwitcher() {
        endAppSwitcher(cancel: false)
    }

    public func cancelAppSwitcher() {
        endAppSwitcher(cancel: true)
    }

    private func sendTabStep(forward: Bool) {
        if forward {
            sendTextFrame(ProtocolV2.keyTapJSON("tab"))
        } else {
            sendTextFrame(ProtocolV2.keyComboJSON(["shift", "tab"]))
        }
    }

    // MARK: - Internal Socket Lifecycle

    private func stopInternal(clearIntent: Bool, sendUdpStop: Bool) {
        if clearIntent {
            wantsConnection = false
        }
        generation &+= 1
        reconnectTask?.cancel()
        reconnectTask = nil
        pingTask?.cancel()
        pingTask = nil
        receiveTask?.cancel()
        receiveTask = nil
        udpFastPath.stop(sendStopPacket: sendUdpStop)
        lastUdpPort = nil
        lastUdpToken = nil

        if let task = webSocketTask {
            webSocketTask = nil
            task.cancel(with: .normalClosure, reason: nil)
        }
        fileToken = nil
    }

    private func openSocket() {
        guard let addr = currentAddress, !addr.isEmpty else { return }
        generation &+= 1
        let gen = generation
        reconnectTask?.cancel()
        reconnectTask = nil
        pingTask?.cancel()
        pingTask = nil
        receiveTask?.cancel()
        receiveTask = nil
        udpFastPath.stop(sendStopPacket: false)

        if let prev = webSocketTask {
            webSocketTask = nil
            prev.cancel(with: .goingAway, reason: nil)
        }

        let label = currentLabel.isEmpty ? addr : currentLabel
        state = .connecting(label: label)
        targetAddress = addr
        targetServerId = currentServerId
        fileToken = nil

        guard let url = URL(string: "ws://\(addr)/ws") else {
            state = .offline(message: "地址格式无效")
            return
        }

        var request = URLRequest(url: url)
        request.timeoutInterval = 5
        let task = urlSession.webSocketTask(with: request)
        webSocketTask = task
        task.resume()
        startReceiveLoop(task: task, gen: gen)
    }

    private func handleSocketOpened(task: URLSessionWebSocketTask) {
        guard task === webSocketTask else {
            task.cancel(with: .goingAway, reason: nil)
            return
        }
        retryCount = 0
        let deviceName = UIDevice.current.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let hello = ProtocolV2.helloJSON(
            deviceId: prefsStore.deviceId,
            deviceName: deviceName.isEmpty ? "iPhone" : deviceName,
            appVersion: ProtocolV2.appVersion
        )
        sendTextFrame(hello)
    }

    private func startReceiveLoop(task: URLSessionWebSocketTask, gen: UInt64) {
        receiveTask?.cancel()
        receiveTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                guard let self, self.generation == gen, self.webSocketTask === task else { return }
                do {
                    let message = try await task.receive()
                    guard self.generation == gen, self.webSocketTask === task else { return }
                    if case .string(let text) = message {
                        self.handleServerText(text, gen: gen)
                    }
                } catch {
                    guard self.generation == gen, self.webSocketTask === task else { return }
                    self.handleSocketFailure(task: task, error: error)
                    return
                }
            }
        }
    }

    private func handleSocketFailure(task: URLSessionWebSocketTask, error: Error) {
        guard task === webSocketTask else { return }
        let gen = generation
        webSocketTask = nil
        pingTask?.cancel()
        pingTask = nil
        receiveTask?.cancel()
        receiveTask = nil
        udpFastPath.stop(sendStopPacket: false)
        gestureSwitcherActive = false
        fileToken = nil
        appSwitcherActive = false

        guard wantsConnection else { return }

        let nsErr = error as NSError
        let msg: String
        switch nsErr.code {
        case NSURLErrorCannotConnectToHost, NSURLErrorNetworkConnectionLost:
            msg = "电脑拒绝连接（请确认 Palm 已运行）"
        case NSURLErrorTimedOut:
            msg = "连接超时（请确认在同一 Wi-Fi）"
        case NSURLErrorCannotFindHost, NSURLErrorDNSLookupFailed:
            msg = "找不到电脑地址"
        default:
            let desc = error.localizedDescription
            msg = desc.isEmpty ? "网络连接中断" : String(desc.prefix(60))
        }

        if case .busy = state {
            return
        }
        if case .idle = state {
            return
        }
        state = .offline(message: msg)
        scheduleReconnect(gen: gen)
    }

    private func handleSocketClosed(task: URLSessionWebSocketTask) {
        guard task === webSocketTask else { return }
        let gen = generation
        webSocketTask = nil
        pingTask?.cancel()
        pingTask = nil
        receiveTask?.cancel()
        receiveTask = nil
        udpFastPath.stop(sendStopPacket: false)
        gestureSwitcherActive = false
        fileToken = nil
        appSwitcherActive = false

        guard wantsConnection else { return }
        switch state {
        case .idle, .busy:
            break
        default:
            state = .offline(message: "连接已断开")
            scheduleReconnect(gen: gen)
        }
    }

    private func scheduleReconnect(gen: UInt64) {
        guard wantsConnection, inForeground else { return }
        guard currentCred != nil else { return }
        reconnectTask?.cancel()
        let shift = min(retryCount, 3)
        let delayMs = min(250 << shift, 2000)
        retryCount += 1

        reconnectTask = Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(delayMs) * 1_000_000)
            guard !Task.isCancelled, let self, self.generation == gen, self.wantsConnection, self.inForeground else {
                return
            }
            self.openSocket()
        }
    }

    private func startPingLoop(gen: UInt64) {
        pingTask?.cancel()
        pingTask = Task { @MainActor [weak self] in
            var first = true
            while !Task.isCancelled {
                guard let self, self.generation == gen else { return }
                let nowMs = UInt64(Date().timeIntervalSince1970 * 1000.0)
                self.lastPingSentMs = nowMs
                var lastRtt: UInt32?
                if case .connected(_, _, let rtt) = self.state, rtt > 0 {
                    lastRtt = UInt32(rtt)
                }
                self.sendTextFrame(ProtocolV2.pingJSON(ts: nowMs, rttMs: lastRtt))
                let intervalNs: UInt64 = first ? 1_200_000_000 : 4_000_000_000
                first = false
                try? await Task.sleep(nanoseconds: intervalNs)
            }
        }
    }

    private func handleServerText(_ raw: String, gen: UInt64) {
        guard let msg = ProtocolV2.decodeServerMessage(raw) else { return }

        switch msg {
        case .welcome(_, let serverId, let serverName, let os, _, let trusted, let paused, let clipEnabled, let prefs):
            currentServerId = serverId
            currentHostName = serverName
            targetServerId = serverId
            hostOs = os
            hostTrusted = trusted
            hostPaused = paused
            clipboardEnabled = clipEnabled
            hostPrefs = prefs

            // Auth precedence: saved cred -> QR one-time token -> LAN pair_request
            let cred = currentCred ?? prefsStore.credential(for: serverId)
            if let cred, !cred.isEmpty {
                currentCred = cred
                sendTextFrame(ProtocolV2.pairCredJSON(cred))
            } else if let token = currentToken, !token.isEmpty {
                sendTextFrame(ProtocolV2.pairTokenJSON(token))
            } else {
                sendTextFrame(ProtocolV2.pairRequestJSON())
            }

        case .pairPending(let requestId, let code, let expiresIn):
            let expiresAt = Date().addingTimeInterval(TimeInterval(expiresIn))
            state = .pendingApproval(
                hostName: currentHostName,
                requestId: requestId,
                code: code,
                expiresAt: expiresAt
            )

        case .pairOk(let cred, let serverId, let serverName, let udpPort, let udpToken, let fToken):
            let resolvedId = serverId.isEmpty ? (currentServerId ?? "") : serverId
            let resolvedName = serverName.isEmpty ? currentHostName : serverName
            currentCred = cred
            currentToken = nil
            currentServerId = resolvedId
            currentHostName = resolvedName

            if let addr = currentAddress, !addr.isEmpty, !resolvedId.isEmpty, !cred.isEmpty {
                prefsStore.upsertHost(
                    PairedHost(
                        serverId: resolvedId,
                        name: resolvedName,
                        address: addr,
                        os: hostOs,
                        cred: cred,
                        lastUsedMs: Int64(Date().timeIntervalSince1970 * 1000.0)
                    )
                )
            }

            fileToken = fToken
            modifiers = .none
            state = .connected(serverId: resolvedId, hostName: resolvedName, rttMs: 0)

            udpFastPath.stop(sendStopPacket: false)
            lastUdpPort = udpPort
            lastUdpToken = udpToken
            if !hostPaused, let udpPort, udpPort > 0, let udpToken, let addr = currentAddress {
                let hostOnly = ProtocolV2.extractHost(from: addr)
                if !hostOnly.isEmpty {
                    udpFastPath.start(host: hostOnly, port: udpPort, tokenHex: udpToken)
                }
            }
            startPingLoop(gen: gen)

        case .pairErr(let code, let message, _):
            switch code {
            case "unknown_device":
                currentCred = nil
                if let sid = currentServerId {
                    prefsStore.removeHost(serverId: sid)
                }
                if let token = currentToken, !token.isEmpty {
                    sendTextFrame(ProtocolV2.pairTokenJSON(token))
                } else {
                    sendTextFrame(ProtocolV2.pairRequestJSON())
                }
            case "bad_code":
                toastPublisher.send(message)
            default:
                currentToken = nil
                wantsConnection = false
                toastPublisher.send(message)
                state = .offline(message: message)
            }

        case .hostStatus(let trusted, let paused, let serverName, let clipEnabled, let prefs):
            let wasPaused = hostPaused
            hostTrusted = trusted
            hostPaused = paused
            clipboardEnabled = clipEnabled
            hostPrefs = prefs
            if !serverName.isEmpty {
                currentHostName = serverName
                if case .connected(let sid, _, let rtt) = state {
                    state = .connected(serverId: sid, hostName: serverName, rttMs: rtt)
                }
            }
            if paused && !wasPaused {
                udpFastPath.stop(sendStopPacket: true)
            } else if !paused && wasPaused,
                      state.isConnected,
                      let udpPort = lastUdpPort,
                      let udpToken = lastUdpToken,
                      let addr = currentAddress {
                let hostOnly = ProtocolV2.extractHost(from: addr)
                if !hostOnly.isEmpty {
                    udpFastPath.start(host: hostOnly, port: udpPort, tokenHex: udpToken)
                }
            }

        case .mediaStatus(let m):
            media = m

        case .clipboardData(let text):
            clipboardPublisher.send(text)

        case .actionAck(_, let message):
            let trimmed = message.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                actionAckPublisher.send(trimmed)
            }

        case .fileOffer(let offer):
            fileOfferPublisher.send(offer)

        case .fileRemoved(let id):
            fileRemovedPublisher.send(id)

        case .pong(let ts):
            let nowMs = UInt64(Date().timeIntervalSince1970 * 1000.0)
            let sent = ts > 0 ? ts : lastPingSentMs
            let delta = nowMs >= sent ? Int(nowMs - sent) : 1
            let rtt = min(max(delta, 1), 9999)
            if case .connected(let sid, let name, _) = state {
                state = .connected(serverId: sid, hostName: name, rttMs: rtt)
            }

        case .error(let code, let message):
            switch code {
            case "revoked":
                if let sid = currentServerId {
                    prefsStore.removeHost(serverId: sid)
                }
                currentCred = nil
                stopInternal(clearIntent: true, sendUdpStop: false)
                gestureSwitcherActive = false
                appSwitcherActive = false
                state = .idle
                toastPublisher.send(message)

            case "disconnected":
                stopInternal(clearIntent: true, sendUdpStop: false)
                gestureSwitcherActive = false
                appSwitcherActive = false
                state = .idle
                toastPublisher.send(message)

            case "replaced":
                stopInternal(clearIntent: true, sendUdpStop: false)
                gestureSwitcherActive = false
                appSwitcherActive = false
                state = .offline(message: message)

            case "busy":
                stopInternal(clearIntent: true, sendUdpStop: false)
                gestureSwitcherActive = false
                appSwitcherActive = false
                state = .busy(holderName: message)

            default:
                toastPublisher.send(message)
            }
        }
    }
}

// MARK: - URLSessionWebSocketDelegate Proxy

private final class WebSocketDelegateProxy: NSObject, URLSessionWebSocketDelegate, URLSessionTaskDelegate {
    var onOpen: ((URLSessionWebSocketTask) -> Void)?
    var onClose: ((URLSessionWebSocketTask, URLSessionWebSocketTask.CloseCode, Data?) -> Void)?
    var onCompleteWithError: ((URLSessionWebSocketTask, Error?) -> Void)?

    func urlSession(
        _ session: URLSession,
        webSocketTask: URLSessionWebSocketTask,
        didOpenWithProtocol protocol: String?
    ) {
        onOpen?(webSocketTask)
    }

    func urlSession(
        _ session: URLSession,
        webSocketTask: URLSessionWebSocketTask,
        didCloseWith closeCode: URLSessionWebSocketTask.CloseCode,
        reason: Data?
    ) {
        onClose?(webSocketTask, closeCode, reason)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        if let wsTask = task as? URLSessionWebSocketTask {
            onCompleteWithError?(wsTask, error)
        }
    }
}
