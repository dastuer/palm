import Foundation
import Network

/// Authenticated zero-HoL UDP pointer fast-path using `Network.framework` (`NWConnection`).
///
/// Remains inactive (returning `false` from `sendMove`) until the host echoes `0x82 UDP_PONG`
/// with the matching 64-bit session token, seamlessly falling back to WebSocket TCP otherwise.
public final class UdpFastPath {
    private let queue = DispatchQueue(label: "io.palm.client.udp", qos: .userInteractive)
    private let lock = NSLock()

    private var connection: NWConnection?
    private var generation: UInt64 = 0
    private var token: UInt64 = 0
    private var verified: Bool = false
    private var seq: UInt32 = 0
    private var cumXQ4: Int32 = 0
    private var cumYQ4: Int32 = 0
    private var lastSentSeq: UInt32 = 0
    private var pingRetryWork: DispatchWorkItem?
    private var tailRedundancyWork: DispatchWorkItem?

    public var isVerified: Bool {
        lock.lock()
        defer { lock.unlock() }
        return verified
    }

    public init() {}

    deinit {
        stop(sendStopPacket: false)
    }

    public func start(host: String, port: UInt16, tokenHex: String) {
        guard let parsedToken = ProtocolV2.parseUdpTokenHex(tokenHex),
              let nwPort = NWEndpoint.Port(rawValue: port),
              !host.isEmpty else {
            stop(sendStopPacket: false)
            return
        }

        stop(sendStopPacket: false)

        let gen: UInt64
        lock.lock()
        generation &+= 1
        gen = generation
        token = parsedToken
        verified = false
        seq = 0
        cumXQ4 = 0
        cumYQ4 = 0
        lastSentSeq = 0
        lock.unlock()

        let params = NWParameters.udp
        params.serviceClass = .interactiveVoice
        let nwHost = NWEndpoint.Host(host)
        let conn = NWConnection(host: nwHost, port: nwPort, using: params)

        queue.async { [weak self] in
            guard let self else {
                conn.cancel()
                return
            }
            guard self.currentGeneration() == gen else {
                conn.cancel()
                return
            }
            self.connection = conn

            conn.stateUpdateHandler = { [weak self] newState in
                guard let self, self.currentGeneration() == gen else { return }
                switch newState {
                case .ready:
                    self.startReceiveLoop(conn: conn, gen: gen, expectedToken: parsedToken)
                    self.sendPingProbe(conn: conn, gen: gen, token: parsedToken, attempt: 0)
                case .failed, .cancelled:
                    self.setVerified(false, expectedGen: gen)
                default:
                    break
                }
            }
            conn.start(queue: self.queue)
        }
    }

    public func stop(sendStopPacket: Bool = false) {
        let shouldSendStop: Bool
        let stopToken: UInt64
        lock.lock()
        shouldSendStop = sendStopPacket && verified
        stopToken = token
        verified = false
        generation &+= 1
        lock.unlock()

        queue.async { [weak self] in
            guard let self else { return }
            self.pingRetryWork?.cancel()
            self.pingRetryWork = nil
            self.tailRedundancyWork?.cancel()
            self.tailRedundancyWork = nil

            if let conn = self.connection {
                self.connection = nil
                if shouldSendStop {
                    let pkt = ProtocolV2.udpStop(token: stopToken)
                    conn.send(content: pkt, completion: .contentProcessed { _ in
                        conn.cancel()
                    })
                } else {
                    conn.cancel()
                }
            }
        }
    }

    /// Sends a cumulative Q4 move datagram if the UDP fast-path has been verified via `UDP_PONG`.
    /// Returns `false` if not verified so the caller immediately falls back to WebSocket binary frames.
    @discardableResult
    public func sendMove(dxQ4: Int, dyQ4: Int) -> Bool {
        let gen: UInt64
        let tok: UInt64
        let nextSeq: UInt32
        let x: Int32
        let y: Int32

        lock.lock()
        guard verified else {
            lock.unlock()
            return false
        }
        gen = generation
        tok = token
        cumXQ4 = cumXQ4 &+ Int32(clamping: dxQ4)
        cumYQ4 = cumYQ4 &+ Int32(clamping: dyQ4)
        seq = seq &+ 1
        nextSeq = seq
        x = cumXQ4
        y = cumYQ4
        lock.unlock()

        queue.async { [weak self] in
            guard let self, self.currentGeneration() == gen, let conn = self.connection else { return }
            let pkt = ProtocolV2.udpMove(token: tok, seq: nextSeq, cumXQ4: x, cumYQ4: y)
            self.lock.lock()
            self.lastSentSeq = nextSeq
            self.lock.unlock()

            conn.send(content: pkt, completion: .contentProcessed { [weak self] error in
                if error != nil {
                    self?.setVerified(false, expectedGen: gen)
                }
            })

            // Single 21B trailing redundancy resend 12ms after stroke pause recovers a dropped final packet.
            self.tailRedundancyWork?.cancel()
            let resend = DispatchWorkItem { [weak self] in
                guard let self, self.currentGeneration() == gen, let conn = self.connection else { return }
                let snapshot: (Bool, UInt32, Int32, Int32)
                self.lock.lock()
                snapshot = (self.verified && self.seq == nextSeq && self.lastSentSeq == nextSeq, self.seq, self.cumXQ4, self.cumYQ4)
                self.lock.unlock()
                guard snapshot.0 else { return }
                let dup = ProtocolV2.udpMove(token: tok, seq: snapshot.1, cumXQ4: snapshot.2, cumYQ4: snapshot.3)
                conn.send(content: dup, completion: .idempotent)
            }
            self.tailRedundancyWork = resend
            self.queue.asyncAfter(deadline: .now() + .milliseconds(12), execute: resend)
        }
        return true
    }

    public func sendStrokeStop() {
        let gen: UInt64
        let tok: UInt64
        lock.lock()
        guard verified else {
            lock.unlock()
            return
        }
        gen = generation
        tok = token
        lock.unlock()

        queue.async { [weak self] in
            guard let self, self.currentGeneration() == gen, let conn = self.connection else { return }
            let pkt = ProtocolV2.udpStop(token: tok)
            conn.send(content: pkt, completion: .idempotent)
        }
    }

    // MARK: - Private Handshake Helpers (queue-isolated)

    private func currentGeneration() -> UInt64 {
        lock.lock()
        defer { lock.unlock() }
        return generation
    }

    private func setVerified(_ value: Bool, expectedGen: UInt64) {
        lock.lock()
        if generation == expectedGen {
            verified = value
        }
        lock.unlock()
    }

    private func sendPingProbe(conn: NWConnection, gen: UInt64, token: UInt64, attempt: Int) {
        guard currentGeneration() == gen, !isVerified, attempt < 3 else { return }
        let pingData = ProtocolV2.udpPing(token: token)
        conn.send(content: pingData, completion: .idempotent)

        let nextAttempt = attempt + 1
        guard nextAttempt < 3 else { return }
        let retry = DispatchWorkItem { [weak self] in
            guard let self, self.currentGeneration() == gen, !self.isVerified else { return }
            self.sendPingProbe(conn: conn, gen: gen, token: token, attempt: nextAttempt)
        }
        pingRetryWork?.cancel()
        pingRetryWork = retry
        queue.asyncAfter(deadline: .now() + .milliseconds(300), execute: retry)
    }

    private func startReceiveLoop(conn: NWConnection, gen: UInt64, expectedToken: UInt64) {
        conn.receiveMessage { [weak self] data, _, _, error in
            guard let self, self.currentGeneration() == gen else { return }
            if let data, ProtocolV2.isUdpPong(data, expectedToken: expectedToken) {
                self.pingRetryWork?.cancel()
                self.pingRetryWork = nil
                self.setVerified(true, expectedGen: gen)
                return
            }
            if error == nil && !self.isVerified {
                self.startReceiveLoop(conn: conn, gen: gen, expectedToken: expectedToken)
            }
        }
    }
}
