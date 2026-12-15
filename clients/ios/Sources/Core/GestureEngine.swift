import Foundation

// MARK: - Gesture Enums & Types

public enum TwoFingerIntent: Equatable, Sendable {
    case undecided
    case scroll
    case pinch
}

public enum HapticCue: Equatable, Sendable {
    case tap
    case rightClick
    case middleClick
    case dragStart
    case dragEnd
    case pinch
    case threeFinger
}

public enum ThreeFingerTapAction: String, CaseIterable, Codable, Equatable, Sendable {
    case lookUp = "look_up"
    case middleClick = "middle_click"
    case appSwitcher = "app_switcher"
    case off = "off"

    public var label: String {
        switch self {
        case .lookUp: return "查询与预览"
        case .middleClick: return "中键点击"
        case .appSwitcher: return "交互式切应用"
        case .off: return "关闭"
        }
    }

    public static func parse(_ raw: String?) -> ThreeFingerTapAction {
        switch raw?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
        case "middle_click", "middle":
            return .middleClick
        case "app_switcher", "switcher":
            return .appSwitcher
        case "off", "none":
            return .off
        default:
            return .lookUp
        }
    }
}

public struct VisualTouch: Equatable, Sendable {
    public let x: Float
    public let y: Float

    public init(x: Float, y: Float) {
        self.x = x
        self.y = y
    }
}

// MARK: - Pure Gesture Math (verified against spec/gesture-vectors.json)

public enum GestureMath {
    public static let scrollStartDeadZonePt: Float = 7.0
    private static let scrollPinchGuardPt: Float = 13.0
    private static let pinchMinStartDistPt: Float = 16.0
    private static let pinchMinDeltaPt: Float = 16.0
    private static let pinchMaxStartDeltaPt: Float = 28.0
    private static let pinchRatioThresh: Float = 0.24
    private static let pinchMinPerFingerPt: Float = 4.5
    private static let pinchGuardPerFingerPt: Float = 3.0
    private static let pinchDominanceRatio: Float = 1.8
    private static let pinchMaxCosAngle: Float = -0.25
    private static let pinchMinDenomPt: Float = 48.0

    /// Smoothstep pointer acceleration curve matching `spec/gesture-vectors.json`.
    /// - Slow micro-aiming (<= 35 pt/s): 0.90x precision floor
    /// - Fast flick (>= 1100 pt/s): 4.20x ceiling
    public static func accelGain(speedPtPerSec: Float, sensitivity: Float, accelerated: Bool) -> Float {
        guard accelerated else { return sensitivity }
        let rawT = (speedPtPerSec - 35.0) / 1065.0
        let t = min(max(rawT, 0.0), 1.0)
        let smooth = t * t * (3.0 - 2.0 * t)
        return sensitivity * (0.90 + 3.30 * smooth)
    }

    /// Soft dominant-axis lock for two-finger scrolling: suppresses micro horizontal drift
    /// while scrolling vertically (and vice versa), without blocking intentional diagonal panning.
    public static func applyScrollAxisBias(dx: Float, dy: Float) -> (Float, Float) {
        let ax = abs(dx)
        let ay = abs(dy)
        if ay > ax * 2.5 && ax < 1.8 {
            return (dx * 0.15, dy)
        } else if ax > ay * 2.5 && ay < 1.8 {
            return (dx, dy * 0.15)
        }
        return (dx, dy)
    }

    /// Classifies initial two-finger motion into Scroll vs Pinch without false-triggering zoom
    /// during staggered, uneven-speed, or slightly splaying two-finger scrolls.
    public static func classifyTwoFinger(
        startAX: Float,
        startAY: Float,
        startBX: Float,
        startBY: Float,
        curAX: Float,
        curAY: Float,
        curBX: Float,
        curBY: Float,
        pinchEnabled: Bool = true
    ) -> TwoFingerIntent {
        let dax = curAX - startAX
        let day = curAY - startAY
        let dbx = curBX - startBX
        let dby = curBY - startBY

        let centerMove = Float(hypot(Double((dax + dbx) * 0.5), Double((day + dby) * 0.5)))
        if !pinchEnabled {
            return centerMove >= scrollStartDeadZonePt ? .scroll : .undecided
        }

        let r0x = startBX - startAX
        let r0y = startBY - startAY
        let startDist = Float(hypot(Double(r0x), Double(r0y)))
        let rx = curBX - curAX
        let ry = curBY - curAY
        let curDist = Float(hypot(Double(rx), Double(ry)))
        let distDelta = curDist - startDist
        let absDistDelta = abs(distDelta)

        var looksLikePinch = false
        if startDist >= pinchMinStartDistPt && absDistDelta > 0.0 {
            // Bisector of start & current inter-finger vectors cancels pure two-finger rotation.
            let midX = r0x + rx
            let midY = r0y + ry
            let midLen = Float(hypot(Double(midX), Double(midY)))
            let ux = midLen > 1e-3 ? midX / midLen : r0x / startDist
            let uy = midLen > 1e-3 ? midY / midLen : r0y / startDist

            let radA = -(dax * ux + day * uy)
            let radB = dbx * ux + dby * uy
            let pinchSign: Float = distDelta >= 0.0 ? 1.0 : -1.0
            let alignedA = radA * pinchSign
            let alignedB = radB * pinchSign

            let dot = dax * dbx + day * dby
            let magA = Float(hypot(Double(dax), Double(day)))
            let magB = Float(hypot(Double(dbx), Double(dby)))
            let requiredDelta = max(
                pinchMinDeltaPt,
                min(startDist * pinchRatioThresh, pinchMaxStartDeltaPt)
            )

            if absDistDelta >= requiredDelta &&
                alignedA >= pinchMinPerFingerPt &&
                alignedB >= pinchMinPerFingerPt &&
                magA > 0.0 &&
                magB > 0.0 &&
                dot <= pinchMaxCosAngle * magA * magB &&
                absDistDelta >= centerMove * pinchDominanceRatio {
                return .pinch
            }

            looksLikePinch =
                alignedA >= pinchGuardPerFingerPt &&
                alignedB >= pinchGuardPerFingerPt &&
                dot < 0.0 &&
                absDistDelta > centerMove * 1.4
        }

        let scrollThresh = looksLikePinch ? scrollPinchGuardPt : scrollStartDeadZonePt
        return centerMove >= scrollThresh ? .scroll : .undecided
    }

    /// Converts frame-to-frame finger spacing change into permille scale delta.
    public static func pinchDeltaPermille(prevDist: Float, curDist: Float) -> Float {
        guard prevDist > 4.0 else { return 0.0 }
        let denom = max(prevDist, pinchMinDenomPt)
        return ((curDist - prevDist) / denom) * 1000.0
    }

    /// Classifies a 3-finger swipe displacement into cardinal ProtocolV2 direction once threshold is crossed.
    public static func classifySwipeDirection(dx: Float, dy: Float, threshold: Float) -> GestureDir? {
        guard Float(hypot(Double(dx), Double(dy))) >= threshold else { return nil }
        if abs(dx) > abs(dy) {
            return dx > 0.0 ? .right : .left
        } else {
            return dy < 0.0 ? .up : .down
        }
    }

    /// Classifies a single-finger swipe on the landscape bottom gesture rail.
    public static func classifyRailSwipe(dx: Float, dy: Float) -> GestureDir? {
        let ax = abs(dx)
        let ay = abs(dy)
        if ax < 28.0 && ay < 22.0 { return nil }
        if ax >= ay * 1.15 {
            return dx > 0.0 ? .right : .left
        } else {
            return dy < 0.0 ? .up : .down
        }
    }
}

// MARK: - GestureEngine (Foundation-only, deterministic)

public final class GestureEngine {
    public struct Options: Equatable, Sendable {
        public var sensitivity: Float = 1.0
        public var scrollSpeed: Float = 1.0
        public var acceleration: Bool = true
        public var tapToClick: Bool = true
        public var tapAndDrag: Bool = true
        public var longPressDrag: Bool = true
        public var longPressMs: Int = 420
        public var threeFingerTapAction: ThreeFingerTapAction = .lookUp
        public var pinchToZoom: Bool = true

        public init(
            sensitivity: Float = 1.0,
            scrollSpeed: Float = 1.0,
            acceleration: Bool = true,
            tapToClick: Bool = true,
            tapAndDrag: Bool = true,
            longPressDrag: Bool = true,
            longPressMs: Int = 420,
            threeFingerTapAction: ThreeFingerTapAction = .lookUp,
            pinchToZoom: Bool = true
        ) {
            self.sensitivity = sensitivity
            self.scrollSpeed = scrollSpeed
            self.acceleration = acceleration
            self.tapToClick = tapToClick
            self.tapAndDrag = tapAndDrag
            self.longPressDrag = longPressDrag
            self.longPressMs = longPressMs
            self.threeFingerTapAction = threeFingerTapAction
            self.pinchToZoom = pinchToZoom
        }
    }

    private enum State {
        case idle
        case pending
        case move
        case drag
        case twoFinger
        case threeFinger
        case appSwitcher
        case freeze
    }

    private struct TouchPoint {
        var x: Float
        var y: Float
    }

    private struct VelocitySample {
        let tSec: Double
        let x: Float
        let y: Float
    }

    // Constants matching Android GestureEngine.kt v2.2.3
    public static let deadZonePt: Float = 3.2
    public static let tapMaxSec: Double = 0.21
    public static let twoTapMaxSec: Double = 0.23
    public static let twoTapDeadZonePt: Float = 9.0
    public static let threeTapMaxSec: Double = 0.26
    public static let threeTapDeadZonePt: Float = 10.0
    public static let multiTapWindowSec: Double = 0.27
    public static let multiTapRadiusPt: Double = 18.0
    public static let threeFingerThreshPt: Float = 34.0
    public static let threeAppSwitchStepPt: Float = 38.0
    public static let switcherTapMaxSec: Double = 0.35
    public static let switcherTapDeadZonePt: Float = 10.0
    public static let scrollBaseGain: Float = 1.65
    public static let inertiaDecay60Hz: Float = 0.942
    public static let inertiaMinStartPtPerSec: Double = 85.0
    public static let inertiaStopPtPerSec: Double = 18.0

    public var options = Options()

    // Output & integration callbacks
    public var sendBinary: (Data) -> Void
    public var sendMoveQ4: ((Int, Int) -> Void)?
    public var onMoveStop: () -> Void
    public var onHaptic: (HapticCue) -> Void
    public var onDragChanged: (Bool) -> Void
    public var onGestureHud: (String) -> Void
    public var onFirstTouch: () -> Void
    public var onSingleClickCompleted: () -> Void
    public var onThreeFingerLookUp: () -> Void
    public var onThreeFingerOpenSwitcher: () -> Void
    public var onThreeFingerSwipe: ((GestureDir) -> Void)?
    public var shouldThreeFingerOpenSwitcher: ((GestureDir) -> Bool)?
    public var shouldThreeFingerAppSwitch: ((GestureDir) -> Bool?)?
    public var onThreeFingerAppSwitchStart: (Bool) -> Void
    public var onThreeFingerAppSwitchStep: (Bool) -> Void
    public var onThreeFingerAppSwitchEnd: (Bool) -> Void
    public var isAppSwitcherActive: () -> Bool
    public var onAppSwitcherStep: (Bool) -> Void
    public var onAppSwitcherEnd: (Bool) -> Void
    public var onVisualFrame: (([VisualTouch], Bool) -> Void)?
    public var onInertiaActiveChanged: ((Bool) -> Void)?

    // Injectable deterministic clock & delay hooks
    private let clockSec: () -> Double
    private let scheduleDelay: (Double, @escaping () -> Void) -> AnyObject?
    private let cancelDelay: (AnyObject) -> Void

    // Internal state
    private var state: State = .idle
    private var points: [Int: TouchPoint] = [:]
    private var pointOrder: [Int] = []
    private var maxFingersInGesture: Int = 0

    // Single-finger tracking
    private var mainId: Int = -1
    private var mainAnchorX: Float = 0
    private var mainAnchorY: Float = 0
    private var downTimeSec: Double = 0
    private var lastTapEndSec: Double = -10.0
    private var lastTapX: Float = 0
    private var lastTapY: Float = 0
    private var tapStreak: Int = 0
    private var tapDragCandidate: Bool = false

    // Sub-pixel pending deltas & smoothed velocity (pt)
    private var moveRemX: Float = 0
    private var moveRemY: Float = 0
    private var smoothedSpeedPtPerSec: Float = 0
    private var lastMoveSec: Double = 0
    private var firstTouchNotified: Bool = false

    // Two-finger scroll / pinch tracking
    private var twoIds: [Int] = []
    private var twoStartAX: Float = 0
    private var twoStartAY: Float = 0
    private var twoStartBX: Float = 0
    private var twoStartBY: Float = 0
    private var twoCenterX: Float = 0
    private var twoCenterY: Float = 0
    private var twoDistPrev: Float = 0
    private var twoStartSec: Double = 0
    private var twoTotalMovePt: Float = 0
    private var twoScrollStarted: Bool = false
    private var twoPinchLocked: Bool = false
    private var scrollAccX: Float = 0
    private var scrollAccY: Float = 0
    private var scrollRemX: Float = 0
    private var scrollRemY: Float = 0
    private var pinchAccPermille: Float = 0
    private var velocitySamples: [VelocitySample] = []

    // Three-finger tracking
    private var threeAnchorX: Float = 0
    private var threeAnchorY: Float = 0
    private var threePrevX: Float = 0
    private var threePrevY: Float = 0
    private var threeStartSec: Double = 0
    private var threeTotalMovePt: Float = 0
    private var threeFired: Bool = false
    private var threeAppSwitchActive: Bool = false
    private var threeAppSwitchAccX: Float = 0

    // Inline persistent app switcher tracking
    private var switcherAccX: Float = 0
    private var switcherMoved: Bool = false
    private var switcherMaxFingers: Int = 0
    private var switcherTwoStartSec: Double = 0
    private var switcherCentroidX: Float = 0
    private var switcherCentroidY: Float = 0
    private var switcherTotalMovePt: Float = 0

    // Inertia state (pt/sec)
    private var inertiaActive: Bool = false {
        didSet {
            if inertiaActive != oldValue {
                onInertiaActiveChanged?(inertiaActive)
            }
        }
    }
    private var inertiaVx: Float = 0
    private var inertiaVy: Float = 0
    private var inertiaRemX: Float = 0
    private var inertiaRemY: Float = 0
    private var inertiaLastSec: Double = 0

    private var longPressToken: AnyObject?

    public var isDragging: Bool { state == .drag }
    public var hasActiveInertia: Bool { inertiaActive }

    public init(
        sendBinary: @escaping (Data) -> Void,
        sendMoveQ4: ((Int, Int) -> Void)? = nil,
        onMoveStop: @escaping () -> Void = {},
        onHaptic: @escaping (HapticCue) -> Void = { _ in },
        onDragChanged: @escaping (Bool) -> Void = { _ in },
        onGestureHud: @escaping (String) -> Void = { _ in },
        onFirstTouch: @escaping () -> Void = {},
        onSingleClickCompleted: @escaping () -> Void = {},
        onThreeFingerLookUp: @escaping () -> Void = {},
        onThreeFingerOpenSwitcher: @escaping () -> Void = {},
        onThreeFingerSwipe: ((GestureDir) -> Void)? = nil,
        shouldThreeFingerOpenSwitcher: ((GestureDir) -> Bool)? = nil,
        shouldThreeFingerAppSwitch: ((GestureDir) -> Bool?)? = nil,
        onThreeFingerAppSwitchStart: @escaping (Bool) -> Void = { _ in },
        onThreeFingerAppSwitchStep: @escaping (Bool) -> Void = { _ in },
        onThreeFingerAppSwitchEnd: @escaping (Bool) -> Void = { _ in },
        isAppSwitcherActive: @escaping () -> Bool = { false },
        onAppSwitcherStep: @escaping (Bool) -> Void = { _ in },
        onAppSwitcherEnd: @escaping (Bool) -> Void = { _ in },
        clockSec: @escaping () -> Double = { ProcessInfo.processInfo.systemUptime },
        scheduleDelay: @escaping (Double, @escaping () -> Void) -> AnyObject? = GestureEngine.defaultScheduleDelay,
        cancelDelay: @escaping (AnyObject) -> Void = GestureEngine.defaultCancelDelay
    ) {
        self.sendBinary = sendBinary
        self.sendMoveQ4 = sendMoveQ4
        self.onMoveStop = onMoveStop
        self.onHaptic = onHaptic
        self.onDragChanged = onDragChanged
        self.onGestureHud = onGestureHud
        self.onFirstTouch = onFirstTouch
        self.onSingleClickCompleted = onSingleClickCompleted
        self.onThreeFingerLookUp = onThreeFingerLookUp
        self.onThreeFingerOpenSwitcher = onThreeFingerOpenSwitcher
        self.onThreeFingerSwipe = onThreeFingerSwipe
        self.shouldThreeFingerOpenSwitcher = shouldThreeFingerOpenSwitcher
        self.shouldThreeFingerAppSwitch = shouldThreeFingerAppSwitch
        self.onThreeFingerAppSwitchStart = onThreeFingerAppSwitchStart
        self.onThreeFingerAppSwitchStep = onThreeFingerAppSwitchStep
        self.onThreeFingerAppSwitchEnd = onThreeFingerAppSwitchEnd
        self.isAppSwitcherActive = isAppSwitcherActive
        self.onAppSwitcherStep = onAppSwitcherStep
        self.onAppSwitcherEnd = onAppSwitcherEnd
        self.clockSec = clockSec
        self.scheduleDelay = scheduleDelay
        self.cancelDelay = cancelDelay
    }

    public static func defaultScheduleDelay(_ delaySec: Double, _ block: @escaping () -> Void) -> AnyObject? {
        let item = DispatchWorkItem(block: block)
        DispatchQueue.main.asyncAfter(deadline: .now() + max(0.0, delaySec), execute: item)
        return item
    }

    public static func defaultCancelDelay(_ token: AnyObject) {
        if let item = token as? DispatchWorkItem {
            item.cancel()
        }
    }

    public static func classifyRailSwipe(dx: Float, dy: Float) -> GestureDir? {
        GestureMath.classifyRailSwipe(dx: dx, dy: dy)
    }

    // MARK: - Touch Entrypoints (Coordinates in logical pt)

    public func handleTouchDown(id: Int, x: Float, y: Float) {
        if !firstTouchNotified {
            firstTouchNotified = true
            onFirstTouch()
        }
        if points[id] == nil {
            pointOrder.append(id)
        }
        points[id] = TouchPoint(x: x, y: y)
        if points.count > maxFingersInGesture {
            maxFingersInGesture = points.count
        }
        lastMoveSec = clockSec()
        onPointerDown(pointerId: id)
        emitVisualState()
    }

    public func handleTouchesMoved(_ updates: [(id: Int, x: Float, y: Float)], timestampSec: Double? = nil) {
        var mainDx: Float = 0
        var mainDy: Float = 0
        var hasMainDelta = false

        for item in updates {
            guard var p = points[item.id] else { continue }
            let dx = item.x - p.x
            let dy = item.y - p.y
            p.x = item.x
            p.y = item.y
            points[item.id] = p
            if item.id == mainId {
                mainDx += dx
                mainDy += dy
                hasMainDelta = true
            }
        }

        let now = timestampSec ?? clockSec()
        let rawDt = now - lastMoveSec
        lastMoveSec = now
        let dtSec: Float = (rawDt >= 0.002 && rawDt <= 0.045) ? Float(rawDt) : 0.00833
        onPointerMoveImmediate(hasMainDelta: hasMainDelta, dxPt: mainDx, dyPt: mainDy, dtSec: dtSec)
        emitVisualState()
    }

    public func handleTouchUp(id: Int, x: Float, y: Float) {
        let released = TouchPoint(x: x, y: y)
        let prev = points.removeValue(forKey: id)
        pointOrder.removeAll { $0 == id }

        if let prev, id == mainId, (state == .move || state == .drag) {
            let fdx = released.x - prev.x
            let fdy = released.y - prev.y
            if abs(fdx) > 0.05 || abs(fdy) > 0.05 {
                let now = clockSec()
                let rawDt = now - lastMoveSec
                lastMoveSec = now
                let dtSec: Float = (rawDt >= 0.002 && rawDt <= 0.045) ? Float(rawDt) : 0.00833
                emitMoveDelta(dxPt: fdx, dyPt: fdy, dtSec: dtSec)
            }
        }

        onPointerUp(pointerId: id, released: released, cancelled: false)
        emitVisualState()
    }

    public func cancel() {
        points.removeAll()
        pointOrder.removeAll()
        releaseAll()
    }

    public func releaseAll() {
        cancelLongPress()
        finishThreeFingerAppSwitch(cancel: true)
        cancelInertia(sendCancelFrame: inertiaActive)
        if state == .drag {
            sendBinary(ProtocolV2.buttonFrame(btn: .left, action: .up, count: 0))
            onDragChanged(false)
        }
        threeFired = false
        maxFingersInGesture = 0
        if state == .twoFinger {
            cancelActiveTwoFinger()
        }
        points.removeAll()
        pointOrder.removeAll()
        moveRemX = 0
        moveRemY = 0
        smoothedSpeedPtPerSec = 0
        onMoveStop()
        scrollAccX = 0
        scrollAccY = 0
        scrollRemX = 0
        scrollRemY = 0
        pinchAccPermille = 0
        tapDragCandidate = false
        state = .idle
        emitVisualState()
    }

    /// Called by CADisplayLink (or unit tests) to flush any pending coalesced deltas and advance scroll inertia.
    public func tick(nowSec: Double? = nil) {
        if state == .twoFinger {
            flushPendingTwoFinger()
        }
        if inertiaActive {
            stepInertia(nowSec: nowSec ?? clockSec())
        }
    }

    // MARK: - State Machine Transitions

    private func onPointerDown(pointerId: Int) {
        // Touching down ALWAYS stops active scroll inertia immediately (MacBook trackpad feel).
        if inertiaActive {
            cancelInertia(sendCancelFrame: true)
        }

        let count = points.count
        let now = clockSec()

        switch state {
        case .idle:
            if isAppSwitcherActive() {
                guard let pt = points[pointerId] else { return }
                state = .appSwitcher
                mainId = pointerId
                mainAnchorX = pt.x
                mainAnchorY = pt.y
                downTimeSec = now
                switcherAccX = 0
                switcherMoved = false
                switcherMaxFingers = count
                switcherTwoStartSec = now
                switcherCentroidX = pt.x
                switcherCentroidY = pt.y
                switcherTotalMovePt = 0
                if count >= 4 {
                    state = .freeze
                } else if count == 3 {
                    enterThreeFinger()
                }
                return
            }
            guard count <= 3, let pt = points[pointerId] else { return }
            state = .pending
            mainId = pointerId
            mainAnchorX = pt.x
            mainAnchorY = pt.y
            downTimeSec = now
            moveRemX = 0
            moveRemY = 0
            smoothedSpeedPtPerSec = 0

            let withinWindow =
                (now - lastTapEndSec) <= Self.multiTapWindowSec &&
                hypot(Double(pt.x - lastTapX), Double(pt.y - lastTapY)) <= Self.multiTapRadiusPt
            tapDragCandidate = withinWindow && options.tapToClick && options.tapAndDrag
            if !withinWindow {
                tapStreak = 0
            }
            if options.longPressDrag && !tapDragCandidate {
                scheduleLongPress()
            }

        case .pending, .move:
            cancelLongPress()
            if count >= 4 {
                onMoveStop()
                tapDragCandidate = false
                state = .freeze
            } else if count == 3 {
                enterThreeFinger()
            } else if count == 2 {
                enterTwoFinger()
            }

        case .twoFinger:
            if count >= 4 {
                cancelActiveTwoFinger()
                state = .freeze
            } else if count == 3 {
                cancelActiveTwoFinger()
                enterThreeFinger()
            } else if count == 2 &&
                !twoScrollStarted &&
                !twoPinchLocked &&
                (twoIds.count < 2 || points[twoIds[0]] == nil || points[twoIds[1]] == nil) {
                enterTwoFinger()
            }

        case .threeFinger:
            if count >= 4 {
                finishThreeFingerAppSwitch(cancel: false)
                state = .freeze
            }

        case .appSwitcher:
            if !isAppSwitcherActive() {
                state = count == 0 ? .idle : .freeze
            } else {
                if count > switcherMaxFingers {
                    switcherMaxFingers = count
                }
                if count >= 4 {
                    state = .freeze
                } else if count == 3 && !switcherMoved {
                    enterThreeFinger()
                } else if count == 2 {
                    switcherTwoStartSec = now
                    let vals = orderedPoints()
                    switcherCentroidX = vals.reduce(0) { $0 + $1.x } / Float(vals.count)
                    switcherCentroidY = vals.reduce(0) { $0 + $1.y } / Float(vals.count)
                }
            }

        case .drag, .freeze:
            break
        }
    }

    private func onPointerMoveImmediate(hasMainDelta: Bool, dxPt: Float, dyPt: Float, dtSec: Float) {
        switch state {
        case .pending:
            guard let p = points[mainId] else { return }
            let dist = Float(hypot(Double(p.x - mainAnchorX), Double(p.y - mainAnchorY)))
            if dist > Self.deadZonePt {
                cancelLongPress()
                smoothedSpeedPtPerSec = 0
                if tapDragCandidate {
                    tapDragCandidate = false
                    state = .drag
                    sendBinary(ProtocolV2.buttonFrame(btn: .left, action: .down, count: 0))
                    onHaptic(.dragStart)
                    onDragChanged(true)
                    onGestureHud("拖拽中")
                } else {
                    state = .move
                }
                // Breakout pickup: carry 50% of dead-zone breakout travel so strokes feel crisp.
                let bx = (p.x - mainAnchorX) * 0.5
                let by = (p.y - mainAnchorY) * 0.5
                let initDx = (hasMainDelta && abs(dxPt) > abs(bx)) ? dxPt : bx
                let initDy = (hasMainDelta && abs(dyPt) > abs(by)) ? dyPt : by
                emitMoveDelta(dxPt: initDx, dyPt: initDy, dtSec: dtSec)
            }
            // Emit ZERO movement while inside PENDING dead zone so clicks never drift.

        case .move, .drag:
            if hasMainDelta {
                emitMoveDelta(dxPt: dxPt, dyPt: dyPt, dtSec: dtSec)
            }

        case .twoFinger:
            updateTwoFinger()
            flushPendingTwoFinger()

        case .threeFinger:
            updateThreeFinger()

        case .appSwitcher:
            updateAppSwitcher(hasMainDelta: hasMainDelta, dxPt: dxPt, dyPt: dyPt)

        case .idle, .freeze:
            break
        }
    }

    private func onPointerUp(pointerId: Int, released: TouchPoint, cancelled: Bool) {
        let now = clockSec()

        switch state {
        case .pending:
            cancelLongPress()
            let dt = now - downTimeSec
            let target = (pointerId == mainId) ? released : (points[mainId] ?? released)
            let moved = Float(hypot(Double(target.x - mainAnchorX), Double(target.y - mainAnchorY)))
            if !cancelled && options.tapToClick && dt <= Self.tapMaxSec && moved <= Self.deadZonePt {
                let withinChain =
                    (now - lastTapEndSec) <= Self.multiTapWindowSec &&
                    hypot(Double(target.x - lastTapX), Double(target.y - lastTapY)) <= Self.multiTapRadiusPt
                tapStreak = withinChain ? min(tapStreak + 1, 3) : 1
                lastTapEndSec = now
                lastTapX = target.x
                lastTapY = target.y
                // Send count=0 (auto-tracked multi-click on server) immediately with zero tap delay.
                sendBinary(ProtocolV2.buttonFrame(btn: .left, action: .click, count: 0))
                onHaptic(.tap)
                onSingleClickCompleted()
            } else {
                tapStreak = 0
            }
            tapDragCandidate = false
            if points.isEmpty {
                maxFingersInGesture = 0
                state = .idle
            } else {
                state = .freeze
            }

        case .move:
            if points.isEmpty {
                onMoveStop()
                state = .idle
            } else if pointerId == mainId, let nextId = pointOrder.first {
                mainId = nextId
            }

        case .drag:
            if points.isEmpty {
                onMoveStop()
                sendBinary(ProtocolV2.buttonFrame(btn: .left, action: .up, count: 0))
                onHaptic(.dragEnd)
                onDragChanged(false)
                state = .idle
            } else if pointerId == mainId, let nextId = pointOrder.first {
                mainId = nextId
            }

        case .twoFinger:
            let wasRightTap =
                !cancelled &&
                !twoScrollStarted &&
                !twoPinchLocked &&
                (now - twoStartSec) <= Self.twoTapMaxSec &&
                twoTotalMovePt <= Self.twoTapDeadZonePt

            if points.isEmpty {
                if wasRightTap {
                    sendBinary(ProtocolV2.scrollFrame(phase: .cancelled, dx: 0, dy: 0))
                    sendBinary(ProtocolV2.buttonFrame(btn: .right, action: .click, count: 1))
                    onHaptic(.rightClick)
                    onSingleClickCompleted()
                } else if twoPinchLocked {
                    sendBinary(ProtocolV2.pinchFrame(phase: .ended, deltaPermille: 0))
                } else if twoScrollStarted {
                    sendBinary(ProtocolV2.scrollFrame(phase: .ended, dx: 0, dy: 0))
                    if !cancelled { startInertia() }
                } else {
                    sendBinary(ProtocolV2.scrollFrame(phase: .cancelled, dx: 0, dy: 0))
                }
                state = .idle
            } else {
                if twoPinchLocked {
                    sendBinary(ProtocolV2.pinchFrame(phase: .ended, deltaPermille: 0))
                    state = .freeze
                } else if twoScrollStarted {
                    sendBinary(ProtocolV2.scrollFrame(phase: .ended, dx: 0, dy: 0))
                    if !cancelled { startInertia() }
                    state = .freeze
                }
                // Otherwise stay in .twoFinger until second finger lifts so two-finger tap works cleanly.
            }

        case .threeFinger:
            if threeAppSwitchActive {
                finishThreeFingerAppSwitch(cancel: cancelled)
                state = points.isEmpty ? .idle : .freeze
            } else if points.isEmpty {
                let wasThreeTap =
                    !cancelled &&
                    !threeFired &&
                    (now - threeStartSec) <= Self.threeTapMaxSec &&
                    threeTotalMovePt <= Self.threeTapDeadZonePt
                if wasThreeTap {
                    switch options.threeFingerTapAction {
                    case .lookUp:
                        if !isAppSwitcherActive() {
                            onHaptic(.tap)
                            onThreeFingerLookUp()
                        }
                    case .middleClick:
                        if !isAppSwitcherActive() {
                            sendBinary(ProtocolV2.buttonFrame(btn: .middle, action: .click, count: 1))
                            onHaptic(.middleClick)
                            onGestureHud("中键点击")
                            onSingleClickCompleted()
                        }
                    case .appSwitcher:
                        onHaptic(.threeFinger)
                        onThreeFingerOpenSwitcher()
                    case .off:
                        break
                    }
                }
                state = .idle
            } else if threeFired {
                state = .freeze
            }

        case .appSwitcher:
            if !isAppSwitcherActive() {
                state = points.isEmpty ? .idle : .freeze
            } else if points.isEmpty {
                if !cancelled && !switcherMoved {
                    let target = (pointerId == mainId) ? released : (points[mainId] ?? released)
                    if switcherMaxFingers == 1 {
                        let dt = now - downTimeSec
                        let moved = Float(hypot(Double(target.x - mainAnchorX), Double(target.y - mainAnchorY)))
                        if dt <= Self.switcherTapMaxSec && moved <= Self.switcherTapDeadZonePt {
                            onHaptic(.tap)
                            onAppSwitcherEnd(false)
                        }
                    } else if switcherMaxFingers == 2 {
                        let dt = now - switcherTwoStartSec
                        if dt <= Self.twoTapMaxSec && switcherTotalMovePt <= Self.switcherTapDeadZonePt {
                            onHaptic(.rightClick)
                            onAppSwitcherEnd(true)
                        }
                    }
                }
                state = .idle
            } else if pointerId == mainId, let nextId = pointOrder.first {
                mainId = nextId
            }

        case .freeze:
            if points.isEmpty {
                state = .idle
            }

        case .idle:
            break
        }

        if points.isEmpty {
            maxFingersInGesture = 0
        }
    }

    // MARK: - Two-Finger Scroll & Pinch

    private func enterTwoFinger() {
        onMoveStop()
        state = .twoFinger
        tapDragCandidate = false
        smoothedSpeedPtPerSec = 0
        scrollAccX = 0
        scrollAccY = 0
        scrollRemX = 0
        scrollRemY = 0
        pinchAccPermille = 0
        twoScrollStarted = false
        twoPinchLocked = false
        twoTotalMovePt = 0

        guard pointOrder.count >= 2,
              let a = points[pointOrder[0]],
              let b = points[pointOrder[1]] else {
            return
        }
        twoIds = [pointOrder[0], pointOrder[1]]
        twoStartAX = a.x
        twoStartAY = a.y
        twoStartBX = b.x
        twoStartBY = b.y
        twoCenterX = (a.x + b.x) * 0.5
        twoCenterY = (a.y + b.y) * 0.5
        twoDistPrev = Float(hypot(Double(a.x - b.x), Double(a.y - b.y)))
        twoStartSec = clockSec()
        velocitySamples.removeAll(keepingCapacity: true)
        velocitySamples.append(VelocitySample(tSec: twoStartSec, x: twoCenterX, y: twoCenterY))
        sendBinary(ProtocolV2.scrollFrame(phase: .mayBegin, dx: 0, dy: 0))
    }

    private func cancelActiveTwoFinger() {
        if twoPinchLocked {
            sendBinary(ProtocolV2.pinchFrame(phase: .cancelled, deltaPermille: 0))
        } else {
            sendBinary(ProtocolV2.scrollFrame(phase: .cancelled, dx: 0, dy: 0))
        }
    }

    private func updateTwoFinger() {
        guard twoIds.count >= 2,
              let a = points[twoIds[0]],
              let b = points[twoIds[1]] else {
            return
        }
        let cx = (a.x + b.x) * 0.5
        let cy = (a.y + b.y) * 0.5
        let dist = Float(hypot(Double(a.x - b.x), Double(a.y - b.y)))
        let dx = cx - twoCenterX
        let dy = cy - twoCenterY
        let stepMove = Float(hypot(Double(dx), Double(dy)))
        twoTotalMovePt += stepMove

        if !twoPinchLocked && !twoScrollStarted {
            let intent = GestureMath.classifyTwoFinger(
                startAX: twoStartAX,
                startAY: twoStartAY,
                startBX: twoStartBX,
                startBY: twoStartBY,
                curAX: a.x,
                curAY: a.y,
                curBX: b.x,
                curBY: b.y,
                pinchEnabled: options.pinchToZoom
            )
            switch intent {
            case .pinch:
                twoPinchLocked = true
                sendBinary(ProtocolV2.scrollFrame(phase: .cancelled, dx: 0, dy: 0))
                sendBinary(ProtocolV2.pinchFrame(phase: .began, deltaPermille: 0))
                onHaptic(.pinch)
                onGestureHud("双指缩放")
            case .scroll:
                twoScrollStarted = true
                sendBinary(ProtocolV2.scrollFrame(phase: .began, dx: 0, dy: 0))
            case .undecided:
                break
            }
        }

        if twoPinchLocked {
            pinchAccPermille += GestureMath.pinchDeltaPermille(prevDist: twoDistPrev, curDist: dist)
        } else if twoScrollStarted {
            let (bx, by) = GestureMath.applyScrollAxisBias(dx: dx, dy: dy)
            scrollAccX += bx
            scrollAccY += by
        }

        twoCenterX = cx
        twoCenterY = cy
        twoDistPrev = dist

        let now = clockSec()
        velocitySamples.append(VelocitySample(tSec: now, x: cx, y: cy))
        while velocitySamples.count > 2, let first = velocitySamples.first, (now - first.tSec) > 0.09 {
            velocitySamples.removeFirst()
        }
    }

    // MARK: - Three-Finger Gestures

    private func enterThreeFinger() {
        onMoveStop()
        state = .threeFinger
        threeFired = false
        threeAppSwitchActive = false
        threeAppSwitchAccX = 0
        threeTotalMovePt = 0
        threeStartSec = clockSec()
        let list = orderedPoints()
        guard !list.isEmpty else { return }
        let count = Float(list.count)
        threeAnchorX = list.reduce(0) { $0 + $1.x } / count
        threeAnchorY = list.reduce(0) { $0 + $1.y } / count
        threePrevX = threeAnchorX
        threePrevY = threeAnchorY
    }

    private func updateThreeFinger() {
        guard points.count == 3 else { return }
        let list = orderedPoints()
        let cx = list.reduce(0) { $0 + $1.x } / 3.0
        let cy = list.reduce(0) { $0 + $1.y } / 3.0
        let stepDx = cx - threePrevX
        let stepDy = cy - threePrevY
        threePrevX = cx
        threePrevY = cy
        threeTotalMovePt += Float(hypot(Double(stepDx), Double(stepDy)))

        if threeAppSwitchActive {
            threeAppSwitchAccX += stepDx
            while threeAppSwitchAccX >= Self.threeAppSwitchStepPt {
                threeAppSwitchAccX -= Self.threeAppSwitchStepPt
                onHaptic(.tap)
                onThreeFingerAppSwitchStep(true)
            }
            while threeAppSwitchAccX <= -Self.threeAppSwitchStepPt {
                threeAppSwitchAccX += Self.threeAppSwitchStepPt
                onHaptic(.tap)
                onThreeFingerAppSwitchStep(false)
            }
            return
        }

        if threeFired { return }
        let dx = cx - threeAnchorX
        let dy = cy - threeAnchorY
        guard let dir = GestureMath.classifySwipeDirection(dx: dx, dy: dy, threshold: Self.threeFingerThreshPt) else {
            return
        }
        threeFired = true

        if shouldThreeFingerOpenSwitcher?(dir) == true {
            onHaptic(.threeFinger)
            onThreeFingerOpenSwitcher()
            return
        }

        let appSwitchForward: Bool?
        if dir == .left || dir == .right {
            appSwitchForward = shouldThreeFingerAppSwitch?(dir)
        } else {
            appSwitchForward = nil
        }

        if let forward = appSwitchForward {
            threeAppSwitchActive = true
            threeAppSwitchAccX = 0
            onHaptic(.threeFinger)
            onThreeFingerAppSwitchStart(forward)
            onGestureHud("切换应用")
            return
        }

        if isAppSwitcherActive() {
            onAppSwitcherEnd(true)
        }

        sendBinary(ProtocolV2.gestureFrame(fingers: 3, dir: dir))
        onHaptic(.threeFinger)
        if let swipeHook = onThreeFingerSwipe {
            swipeHook(dir)
        } else {
            let label: String
            switch dir {
            case .right: label = "三指右滑"
            case .left: label = "三指左滑"
            case .up: label = "三指上滑"
            case .down: label = "三指下滑"
            }
            onGestureHud(label)
        }
    }

    private func finishThreeFingerAppSwitch(cancel: Bool) {
        guard threeAppSwitchActive else { return }
        threeAppSwitchActive = false
        threeAppSwitchAccX = 0
        onThreeFingerAppSwitchEnd(cancel)
    }

    // MARK: - Inline Persistent App Switcher

    private func updateAppSwitcher(hasMainDelta: Bool, dxPt: Float, dyPt: Float) {
        guard isAppSwitcherActive() else {
            state = points.isEmpty ? .idle : .freeze
            return
        }
        if points.count == 1 && hasMainDelta {
            guard let p = points[mainId] else { return }
            let dist = Float(hypot(Double(p.x - mainAnchorX), Double(p.y - mainAnchorY)))
            if dist > Self.switcherTapDeadZonePt {
                switcherMoved = true
            }
            switcherTotalMovePt += Float(hypot(Double(dxPt), Double(dyPt)))
            switcherAccX += dxPt
            while switcherAccX >= Self.threeAppSwitchStepPt {
                switcherAccX -= Self.threeAppSwitchStepPt
                switcherMoved = true
                onHaptic(.tap)
                onAppSwitcherStep(true)
            }
            while switcherAccX <= -Self.threeAppSwitchStepPt {
                switcherAccX += Self.threeAppSwitchStepPt
                switcherMoved = true
                onHaptic(.tap)
                onAppSwitcherStep(false)
            }
        } else if points.count == 2 {
            let vals = orderedPoints()
            let cx = vals.reduce(0) { $0 + $1.x } / 2.0
            let cy = vals.reduce(0) { $0 + $1.y } / 2.0
            switcherTotalMovePt += Float(hypot(Double(cx - switcherCentroidX), Double(cy - switcherCentroidY)))
            switcherCentroidX = cx
            switcherCentroidY = cy
            if switcherTotalMovePt > Self.switcherTapDeadZonePt {
                switcherMoved = true
            }
        }
    }

    // MARK: - Long-Press Drag Timer

    private func scheduleLongPress() {
        cancelLongPress()
        let delaySec = Double(max(100, options.longPressMs)) / 1000.0
        longPressToken = scheduleDelay(delaySec) { [weak self] in
            guard let self else { return }
            if self.state == .pending && self.points.count == 1 {
                self.state = .drag
                self.sendBinary(ProtocolV2.buttonFrame(btn: .left, action: .down, count: 0))
                self.onHaptic(.dragStart)
                self.onDragChanged(true)
                self.onGestureHud("拖拽中")
                self.emitVisualState()
            }
        }
    }

    private func cancelLongPress() {
        if let token = longPressToken {
            cancelDelay(token)
            longPressToken = nil
        }
    }

    // MARK: - Sub-Pixel Q4 Emissions

    private func emitMoveDelta(dxPt: Float, dyPt: Float, dtSec: Float) {
        if dxPt == 0 && dyPt == 0 { return }
        let dist = Float(hypot(Double(dxPt), Double(dyPt)))
        let instSpeed = dist / dtSec
        if smoothedSpeedPtPerSec <= 0 {
            smoothedSpeedPtPerSec = instSpeed
        } else if instSpeed > smoothedSpeedPtPerSec {
            smoothedSpeedPtPerSec = smoothedSpeedPtPerSec * 0.28 + instSpeed * 0.72
        } else {
            smoothedSpeedPtPerSec = smoothedSpeedPtPerSec * 0.45 + instSpeed * 0.55
        }

        let gain = GestureMath.accelGain(
            speedPtPerSec: smoothedSpeedPtPerSec,
            sensitivity: options.sensitivity,
            accelerated: options.acceleration
        )
        let scaledX = dxPt * gain + moveRemX
        let scaledY = dyPt * gain + moveRemY

        let qx = ProtocolV2.toQ4(scaledX)
        let qy = ProtocolV2.toQ4(scaledY)
        if qx != 0 || qy != 0 {
            if let fast = sendMoveQ4 {
                fast(Int(qx), Int(qy))
            } else {
                sendBinary(ProtocolV2.moveFrameQ4(dxQ4: Int(qx), dyQ4: Int(qy)))
            }
            moveRemX = scaledX - (Float(qx) / ProtocolV2.q4Scale)
            moveRemY = scaledY - (Float(qy) / ProtocolV2.q4Scale)
        } else {
            moveRemX = scaledX
            moveRemY = scaledY
        }
    }

    private func flushPendingTwoFinger() {
        if twoPinchLocked {
            let pInt = Int(pinchAccPermille)
            if pInt != 0 {
                sendBinary(ProtocolV2.pinchFrame(phase: .changed, deltaPermille: pInt))
                pinchAccPermille -= Float(pInt)
            }
        } else if twoScrollStarted {
            if scrollAccX == 0 && scrollAccY == 0 { return }
            let scale = options.scrollSpeed * Self.scrollBaseGain
            let sx = scrollAccX * scale + scrollRemX
            let sy = scrollAccY * scale + scrollRemY
            scrollAccX = 0
            scrollAccY = 0

            let qx = ProtocolV2.toQ4(sx)
            let qy = ProtocolV2.toQ4(sy)
            if qx != 0 || qy != 0 {
                sendBinary(ProtocolV2.scrollFrameQ4(phase: .changed, dxQ4: Int(qx), dyQ4: Int(qy)))
                scrollRemX = sx - (Float(qx) / ProtocolV2.q4Scale)
                scrollRemY = sy - (Float(qy) / ProtocolV2.q4Scale)
            } else {
                scrollRemX = sx
                scrollRemY = sy
            }
        }
    }

    // MARK: - Smooth Inertial Scroll

    private func startInertia() {
        guard velocitySamples.count >= 2,
              let first = velocitySamples.first,
              let last = velocitySamples.last else {
            return
        }
        let dtSec = Float(last.tSec - first.tSec)
        guard dtSec >= 0.006 else { return }

        let scale = options.scrollSpeed * Self.scrollBaseGain
        let rawVx = ((last.x - first.x) / dtSec) * scale
        let rawVy = ((last.y - first.y) / dtSec) * scale
        let (vx, vy) = GestureMath.applyScrollAxisBias(dx: rawVx, dy: rawVy)
        guard hypot(Double(vx), Double(vy)) >= Self.inertiaMinStartPtPerSec else { return }

        inertiaVx = vx
        inertiaVy = vy
        inertiaRemX = 0
        inertiaRemY = 0
        inertiaLastSec = clockSec()
        inertiaActive = true
        sendBinary(ProtocolV2.scrollFrame(phase: .momentumBegin, dx: 0, dy: 0))
    }

    private func stepInertia(nowSec: Double) {
        let rawDt = nowSec - inertiaLastSec
        let dtSec = Float(min(max(rawDt, 0.001), 0.05))
        inertiaLastSec = nowSec

        let dx = inertiaVx * dtSec + inertiaRemX
        let dy = inertiaVy * dtSec + inertiaRemY
        let qx = ProtocolV2.toQ4(dx)
        let qy = ProtocolV2.toQ4(dy)
        if qx != 0 || qy != 0 {
            sendBinary(ProtocolV2.scrollFrameQ4(phase: .momentumChanged, dxQ4: Int(qx), dyQ4: Int(qy)))
            inertiaRemX = dx - (Float(qx) / ProtocolV2.q4Scale)
            inertiaRemY = dy - (Float(qy) / ProtocolV2.q4Scale)
        } else {
            inertiaRemX = dx
            inertiaRemY = dy
        }

        let decay = powf(Self.inertiaDecay60Hz, dtSec * 60.0)
        inertiaVx *= decay
        inertiaVy *= decay

        if hypot(Double(inertiaVx), Double(inertiaVy)) < Self.inertiaStopPtPerSec {
            inertiaActive = false
            inertiaVx = 0
            inertiaVy = 0
            sendBinary(ProtocolV2.scrollFrame(phase: .momentumEnd, dx: 0, dy: 0))
        }
    }

    private func cancelInertia(sendCancelFrame: Bool) {
        guard inertiaActive else { return }
        inertiaActive = false
        inertiaVx = 0
        inertiaVy = 0
        if sendCancelFrame {
            sendBinary(ProtocolV2.scrollFrame(phase: .cancelled, dx: 0, dy: 0))
        }
    }

    // MARK: - Helpers

    private func orderedPoints() -> [TouchPoint] {
        pointOrder.compactMap { points[$0] }
    }

    private func emitVisualState() {
        guard let hook = onVisualFrame else { return }
        var list: [VisualTouch] = []
        list.reserveCapacity(min(5, pointOrder.count))
        for id in pointOrder {
            if list.count >= 5 { break }
            if let pt = points[id] {
                list.append(VisualTouch(x: pt.x, y: pt.y))
            }
        }
        hook(list, state == .drag)
    }
}
