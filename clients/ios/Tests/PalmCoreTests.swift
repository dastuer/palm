import Foundation
import XCTest
@testable import Palm

final class PalmCoreTests: XCTestCase {
    private func hex(_ data: Data) -> String {
        data.map { String(format: "%02x", $0) }.joined()
    }

    // MARK: - Golden Binary Vectors (spec/gesture-vectors.json)

    func testBinaryMoveFrames() {
        XCTAssertEqual(hex(ProtocolV2.moveFrame(dx: 0.5, dy: -0.25)), "010800fcff")
        XCTAssertEqual(hex(ProtocolV2.moveFrame(dx: 10.0, dy: -10.0)), "01a00060ff")
        XCTAssertEqual(hex(ProtocolV2.moveFrame(dx: -1.5, dy: 3.75)), "01e8ff3c00")
    }

    func testBinaryScrollFrames() {
        XCTAssertEqual(hex(ProtocolV2.scrollFrame(phase: .began, dx: 0.0, dy: 2.5)), "020100002800")
        XCTAssertEqual(hex(ProtocolV2.scrollFrame(phase: .momentumChanged, dx: -1.0, dy: -4.0)), "0205f0ffc0ff")
        XCTAssertEqual(hex(ProtocolV2.scrollFrame(phase: .cancelled, dx: 0.0, dy: 0.0)), "020700000000")
    }

    func testBinaryButtonFrames() {
        XCTAssertEqual(hex(ProtocolV2.buttonFrame(btn: .left, action: .click, count: 1)), "03000201")
        XCTAssertEqual(hex(ProtocolV2.buttonFrame(btn: .left, action: .click, count: 2)), "03000202")
        XCTAssertEqual(hex(ProtocolV2.buttonFrame(btn: .right, action: .down, count: 0)), "03010100")
    }

    func testBinaryPinchFrames() {
        XCTAssertEqual(hex(ProtocolV2.pinchFrame(phase: .changed, deltaPermille: 120)), "04027800")
        XCTAssertEqual(hex(ProtocolV2.pinchFrame(phase: .changed, deltaPermille: -80)), "0402b0ff")
    }

    func testBinaryGestureFrames() {
        XCTAssertEqual(hex(ProtocolV2.gestureFrame(fingers: 3, dir: .up)), "050300")
        XCTAssertEqual(hex(ProtocolV2.gestureFrame(fingers: 3, dir: .right)), "050303")
    }

    func testUdpPackets() {
        guard let tok1 = ProtocolV2.parseUdpTokenHex("0102030405060708"),
              let tok2 = ProtocolV2.parseUdpTokenHex("deadbeefcafebabe") else {
            return XCTFail("Failed to parse hex UDP tokens")
        }
        XCTAssertEqual(
            hex(ProtocolV2.udpMove(token: tok1, seq: 1, cumXQ4: 16, cumYQ4: -32)),
            "0108070605040302010100000010000000e0ffffff"
        )
        XCTAssertEqual(
            hex(ProtocolV2.udpMove(token: tok2, seq: 42, cumXQ4: -128, cumYQ4: 256)),
            "01bebafecaefbeadde2a00000080ffffff00010000"
        )

        let ping = ProtocolV2.udpPing(token: tok1)
        XCTAssertEqual(ping.count, ProtocolV2.udpPingLen)
        XCTAssertEqual(hex(ping), "020807060504030201")

        let stop = ProtocolV2.udpStop(token: tok1)
        XCTAssertEqual(stop.count, ProtocolV2.udpStopLen)
        XCTAssertEqual(hex(stop), "030807060504030201")

        var pong = Data([ProtocolV2.udpOpPong])
        var le = tok1.littleEndian
        withUnsafeBytes(of: &le) { pong.append(contentsOf: $0) }
        XCTAssertTrue(ProtocolV2.isUdpPong(pong, expectedToken: tok1))
        XCTAssertFalse(ProtocolV2.isUdpPong(pong, expectedToken: tok2))
    }

    func testAccelerationCurveGoldenVectors() {
        let samples: [(Float, Float, Float)] = [
            (20.0, 0.90, 0.001),
            (35.0, 0.90, 0.001),
            (567.5, 2.55, 0.005),
            (1100.0, 4.20, 0.001),
            (2500.0, 4.20, 0.001),
        ]
        for (speed, expected, tol) in samples {
            let gain = GestureMath.accelGain(speedPtPerSec: speed, sensitivity: 1.0, accelerated: true)
            XCTAssertEqual(gain, expected, accuracy: tol, "speed=\(speed)")
        }
        XCTAssertEqual(GestureMath.accelGain(speedPtPerSec: 1100.0, sensitivity: 1.5, accelerated: false), 1.5, accuracy: 0.0001)
    }

    // MARK: - JSON Frames & Utilities

    func testJsonEncodersAndDecoders() throws {
        let hello = ProtocolV2.helloJSON(deviceId: "dev-1", deviceName: "iPhone")
        let helloObj = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(hello.utf8)) as? [String: Any])
        XCTAssertEqual(helloObj["type"] as? String, "hello")
        XCTAssertEqual(helloObj["protocol"] as? Int, 2)
        XCTAssertEqual(helloObj["platform"] as? String, "ios")
        XCTAssertEqual(helloObj["app_version"] as? String, "2.3.0")

        let ping = ProtocolV2.pingJSON(ts: 1_700_000_000_123, rttMs: 7)
        let pingObj = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(ping.utf8)) as? [String: Any])
        XCTAssertEqual(pingObj["type"] as? String, "ping")
        XCTAssertEqual((pingObj["ts"] as? NSNumber)?.uint64Value, 1_700_000_000_123)
        XCTAssertEqual((pingObj["rtt_ms"] as? NSNumber)?.uint32Value, 7)

        let welcomeRaw = #"{"type":"welcome","protocol":2,"server_id":"s1","server_name":"MacBook","os":"macos","version":"2.2.3","trusted":true,"paused":false,"clipboard_enabled":true,"prefs":{"natural_scroll":false,"g3_left":"page_back","g4_up":"ignored"}}"#
        let decodedWelcome = ProtocolV2.decodeServerMessage(welcomeRaw)
        if case .welcome(let proto, let sid, let name, let os, _, let trusted, let paused, let clip, let prefs) = decodedWelcome {
            XCTAssertEqual(proto, 2)
            XCTAssertEqual(sid, "s1")
            XCTAssertEqual(name, "MacBook")
            XCTAssertEqual(os, "macos")
            XCTAssertTrue(trusted)
            XCTAssertFalse(paused)
            XCTAssertTrue(clip)
            XCTAssertFalse(prefs.naturalScroll)
            XCTAssertEqual(prefs.g3Left, "page_back")
            XCTAssertEqual(prefs.g3Right, "app_next")
        } else {
            XCTFail("Expected .welcome, got \(String(describing: decodedWelcome))")
        }

        let pairOkRaw = #"{"type":"pair_ok","cred":"c","server_id":"s1","server_name":"Mac","udp_port":8787,"udp_token":"0102030405060708","file_token":"ftok"}"#
        if case .pairOk(let cred, let sid, let name, let uPort, let uTok, let fTok) = ProtocolV2.decodeServerMessage(pairOkRaw) {
            XCTAssertEqual(cred, "c")
            XCTAssertEqual(sid, "s1")
            XCTAssertEqual(name, "Mac")
            XCTAssertEqual(uPort, 8787)
            XCTAssertEqual(uTok, "0102030405060708")
            XCTAssertEqual(fTok, "ftok")
        } else {
            XCTFail("Expected .pairOk")
        }
    }

    func testPairUriParserAndHelpers() {
        let qr = PairUriParser.parse("palm://pair?h=192.168.1.42&p=8787&t=tok123&id=srv1&n=My%20Mac")
        XCTAssertEqual(qr, PairTarget(host: "192.168.1.42", port: 8787, token: "tok123", serverId: "srv1", serverName: "My Mac"))

        let httpHash = PairUriParser.parse("http://10.0.0.5:9000/#t=abc")
        XCTAssertEqual(httpHash?.host, "10.0.0.5")
        XCTAssertEqual(httpHash?.port, 9000)
        XCTAssertEqual(httpHash?.token, "abc")

        let ipv6 = PairUriParser.parse("[fe80::1]:8787")
        XCTAssertEqual(ipv6?.host, "fe80::1")
        XCTAssertEqual(ipv6?.port, 8787)
        XCTAssertEqual(ipv6?.address, "[fe80::1]:8787")

        let bareHost = PairUriParser.parse("192.168.31.10")
        XCTAssertEqual(bareHost?.port, 8787)

        XCTAssertEqual(ProtocolV2.encodeFilenameRfc3986("测试 a-b_1.pdf"), "%E6%B5%8B%E8%AF%95%20a-b_1.pdf")
        XCTAssertEqual(ProtocolV2.formatCode6("482917"), "482 917")
        XCTAssertEqual(ProtocolV2.formatBytes(1536), "1.5 KB")
        XCTAssertEqual(
            ProtocolV2.extractFirstHttpUrl("【标题】https://example.com/a_(b) 复制打开"),
            "https://example.com/a_(b)"
        )
    }

    // MARK: - Deterministic GestureEngine State Machine

    func testClickDriftSuppressionAndTapToClick() {
        var now = 10.0
        var frames: [Data] = []
        let engine = GestureEngine(
            sendBinary: { frames.append($0) },
            clockSec: { now },
            scheduleDelay: { _, _ in nil },
            cancelDelay: { _ in }
        )

        engine.handleTouchDown(id: 1, x: 100, y: 100)
        now += 0.04
        // Move within 3.2 pt dead zone: must emit ZERO movement!
        engine.handleTouchesMoved([(id: 1, x: 101.8, y: 101.0)], timestampSec: now)
        XCTAssertTrue(frames.isEmpty)

        now += 0.04
        engine.handleTouchUp(id: 1, x: 101.8, y: 101.0)
        XCTAssertEqual(frames.count, 1)
        XCTAssertEqual(hex(frames[0]), "03000200")
    }

    func testQuickTapThenMoveDoesNotTriggerDrag() {
        var now = 20.0
        var frames: [Data] = []
        var dragStates: [Bool] = []
        let engine = GestureEngine(
            sendBinary: { frames.append($0) },
            onDragChanged: { dragStates.append($0) },
            clockSec: { now },
            scheduleDelay: { _, _ in nil },
            cancelDelay: { _ in }
        )

        // First tap
        engine.handleTouchDown(id: 1, x: 50, y: 50)
        now += 0.05
        engine.handleTouchUp(id: 1, x: 50, y: 50)
        XCTAssertEqual(frames.map(hex), ["03000200"])

        // Second tap within double-tap window + move beyond dead-zone -> normal cursor move, no drag
        now += 0.10
        engine.handleTouchDown(id: 2, x: 52, y: 50)
        now += 0.02
        engine.handleTouchesMoved([(id: 2, x: 64, y: 50)], timestampSec: now)
        XCTAssertFalse(engine.isDragging)
        XCTAssertTrue(dragStates.isEmpty)
        XCTAssertEqual(frames.count, 2)
        XCTAssertEqual(frames[1][0], ProtocolV2.frameMove)

        now += 0.02
        engine.handleTouchUp(id: 2, x: 64, y: 50)
        XCTAssertFalse(engine.isDragging)
        XCTAssertTrue(dragStates.isEmpty)
        XCTAssertEqual(frames.filter { $0[0] == ProtocolV2.frameButton }.map(hex), ["03000200"])
    }

    func testTwoFingerScrollInertiaAndImmediateCancel() {
        var now = 30.0
        var frames: [Data] = []
        let engine = GestureEngine(
            sendBinary: { frames.append($0) },
            clockSec: { now },
            scheduleDelay: { _, _ in nil },
            cancelDelay: { _ in }
        )

        engine.handleTouchDown(id: 1, x: 100, y: 200)
        engine.handleTouchDown(id: 2, x: 140, y: 200)
        XCTAssertEqual(hex(frames.last!), "020000000000") // MayBegin

        // Fast two-finger upward flick -> Began + Changed
        for step in 1...4 {
            now += 0.016
            let y = Float(200 - step * 18)
            engine.handleTouchesMoved([(id: 1, x: 100, y: y), (id: 2, x: 140, y: y)], timestampSec: now)
        }
        // Lift both fingers -> Ended + MomentumBegin
        now += 0.016
        engine.handleTouchUp(id: 1, x: 100, y: 128)
        engine.handleTouchUp(id: 2, x: 140, y: 128)
        XCTAssertTrue(engine.hasActiveInertia)
        XCTAssertEqual(hex(frames.last!), "020400000000") // MomentumBegin

        // Tick inertia frame -> MomentumChanged
        now += 0.016
        engine.tick(nowSec: now)
        XCTAssertEqual(frames.last?[0], ProtocolV2.frameScroll)
        XCTAssertEqual(frames.last?[1], ScrollPhase.momentumChanged.rawValue)

        // Touch down cancels inertia immediately -> Cancelled
        now += 0.01
        engine.handleTouchDown(id: 3, x: 120, y: 120)
        XCTAssertFalse(engine.hasActiveInertia)
        XCTAssertEqual(hex(frames.last!), "020700000000")
    }

    func testTwoFingerPinchClassificationAndGating() {
        // Opposing radial movement -> Pinch when enabled, Scroll/Undecided when disabled
        let pinchIntent = GestureMath.classifyTwoFinger(
            startAX: 100, startAY: 100,
            startBX: 150, startBY: 100,
            curAX: 80, curAY: 100,
            curBX: 170, curBY: 100,
            pinchEnabled: true
        )
        XCTAssertEqual(pinchIntent, .pinch)

        let disabledIntent = GestureMath.classifyTwoFinger(
            startAX: 100, startAY: 100,
            startBX: 150, startBY: 100,
            curAX: 80, curAY: 100,
            curBX: 170, curBY: 100,
            pinchEnabled: false
        )
        XCTAssertNotEqual(disabledIntent, .pinch)

        // Parallel scroll -> Scroll
        let scrollIntent = GestureMath.classifyTwoFinger(
            startAX: 100, startAY: 100,
            startBX: 140, startBY: 100,
            curAX: 100, curAY: 120,
            curBX: 140, curBY: 120,
            pinchEnabled: true
        )
        XCTAssertEqual(scrollIntent, .scroll)
    }

    func testThreeFingerTransientAndInlinePersistentAppSwitcher() {
        var now = 40.0
        var persistentActive = false
        var steps: [Bool] = []
        var ends: [Bool] = []

        let engine = GestureEngine(
            sendBinary: { _ in },
            shouldThreeFingerAppSwitch: { dir in
                if dir == .right { return true }
                if dir == .left { return false }
                return nil
            },
            onThreeFingerAppSwitchStart: { steps.append($0) },
            onThreeFingerAppSwitchStep: { steps.append($0) },
            onThreeFingerAppSwitchEnd: { ends.append($0) },
            isAppSwitcherActive: { persistentActive },
            onAppSwitcherStep: { steps.append($0) },
            onAppSwitcherEnd: { cancel in
                ends.append(cancel)
                persistentActive = false
            },
            clockSec: { now },
            scheduleDelay: { _, _ in nil },
            cancelDelay: { _ in }
        )

        // 1. Transient 3-finger horizontal switch
        engine.handleTouchDown(id: 1, x: 100, y: 100)
        engine.handleTouchDown(id: 2, x: 130, y: 100)
        engine.handleTouchDown(id: 3, x: 160, y: 100)
        now += 0.02
        engine.handleTouchesMoved([(id: 1, x: 140, y: 100), (id: 2, x: 170, y: 100), (id: 3, x: 200, y: 100)], timestampSec: now)
        now += 0.02
        engine.handleTouchesMoved([(id: 1, x: 180, y: 100), (id: 2, x: 210, y: 100), (id: 3, x: 240, y: 100)], timestampSec: now)
        // First finger lift confirms
        engine.handleTouchUp(id: 1, x: 180, y: 100)
        engine.handleTouchUp(id: 2, x: 210, y: 100)
        engine.handleTouchUp(id: 3, x: 240, y: 100)
        XCTAssertEqual(steps, [true, true])
        XCTAssertEqual(ends, [false])

        // 2. Inline persistent app switcher: scrub, 1-finger tap confirm, 2-finger tap cancel
        steps.removeAll()
        ends.removeAll()
        persistentActive = true

        engine.handleTouchDown(id: 10, x: 100, y: 100)
        now += 0.02
        engine.handleTouchesMoved([(id: 10, x: 142, y: 100)], timestampSec: now)
        engine.handleTouchUp(id: 10, x: 142, y: 100)
        XCTAssertEqual(steps, [true])
        XCTAssertTrue(persistentActive)

        // Quick 1-finger tap confirms
        now += 0.1
        engine.handleTouchDown(id: 11, x: 100, y: 100)
        now += 0.05
        engine.handleTouchUp(id: 11, x: 101, y: 100)
        XCTAssertEqual(ends, [false])
        XCTAssertFalse(persistentActive)

        // Quick 2-finger tap cancels
        ends.removeAll()
        persistentActive = true
        now += 0.1
        engine.handleTouchDown(id: 12, x: 100, y: 100)
        engine.handleTouchDown(id: 13, x: 140, y: 100)
        now += 0.05
        engine.handleTouchUp(id: 12, x: 100, y: 100)
        engine.handleTouchUp(id: 13, x: 140, y: 100)
        XCTAssertEqual(ends, [true])
        XCTAssertFalse(persistentActive)
    }

    func testFourthFingerFreezesCleanly() {
        var now = 50.0
        var frames: [Data] = []
        let engine = GestureEngine(
            sendBinary: { frames.append($0) },
            clockSec: { now },
            scheduleDelay: { _, _ in nil },
            cancelDelay: { _ in }
        )

        engine.handleTouchDown(id: 1, x: 100, y: 100)
        engine.handleTouchDown(id: 2, x: 130, y: 100)
        engine.handleTouchDown(id: 3, x: 160, y: 100)
        engine.handleTouchDown(id: 4, x: 190, y: 100)
        frames.removeAll()

        now += 0.02
        engine.handleTouchesMoved([
            (id: 1, x: 100, y: 40),
            (id: 2, x: 130, y: 40),
            (id: 3, x: 160, y: 40),
            (id: 4, x: 190, y: 40),
        ], timestampSec: now)
        XCTAssertTrue(frames.isEmpty, "4-finger swipe must not emit any gesture frame")
    }
}
