// Palm iOS 手势状态机（§5.2，与 web/src/gesture.ts 逻辑一致）
// UIKit touches + CADisplayLink 合帧/惯性。

import UIKit

final class GestureEngine: NSObject {
    struct Opts {
        var sens: Double = 1.0
        var accelK: Double = 1.8       // 0 = 精确模式
        var scrollSpeed: Double = 1.0
        var tapEnabled: Bool = true
        var longPressMs: Double = 450
    }

    var opts = Opts()
    var send: (Data) -> Void = { _ in }
    var haptic: () -> Void = {}

    private enum State { case idle, pending, move, drag, scroll, three, freeze }
    private var state: State = .idle

    /// UITouch 按身份哈希（NSObject 语义），值为该触点当前位置
    private var pts: [UITouch: CGPoint] = [:]
    private var mainTouch: UITouch?
    private var mainAnchor: CGPoint = .zero
    private var downT: TimeInterval = 0
    private var acc = CGPoint.zero
    private var sacc = CGPoint.zero
    private var pacc: Double = 0
    private var longTimer: Timer?

    private var scrollTouches: [UITouch] = []
    private var twoCenter: CGPoint = .zero
    private var twoDist: CGFloat = 0
    private var twoDistStart: CGFloat = 0     // 双指起始间距（捏合判定基准）
    private var twoStartT: TimeInterval = 0
    private var twoMoved: CGFloat = 0
    private var pinchMode = false
    private var scrollArmed = false           // 起步死区已越过
    private var scrollArmedDist: CGFloat = 0
    private var samples: [(t: TimeInterval, x: CGFloat, y: CGFloat)] = []

    private var threeAnchor: CGPoint = .zero
    private var threeFired = false

    private var displayLink: CADisplayLink?
    private var lastRafT: TimeInterval = 0
    private var inertiaLink: CADisplayLink?
    private var inertiaV = CGPoint.zero
    private var inertiaLastT: TimeInterval = 0

    private static let tapMs: TimeInterval = 0.2
    private static let deadZone: CGFloat = 8
    private static let pinchRatio: CGFloat = 0.25 // 双指间距相对变化超过 25% 才算捏合
    private static let threeThresh: CGFloat = 30
    private static let inertiaLambda = 0.92
    private static let inertiaStopPx: CGFloat = 2
    private static let vMax: CGFloat = 2.0 // px/ms

    // ---- 触摸入口（TouchpadView 转发）----

    func touchesBegan(_ touches: Set<UITouch>) {
        for t in touches {
            pts[t] = t.location(in: t.view)
        }
        let n = pts.count
        guard n <= 3 else { return } // 4+ 忽略（防误触）
        switch state {
        case .idle:
            state = .pending
            let t = touches.first!
            mainTouch = t
            mainAnchor = pts[t]!
            downT = CACurrentMediaTime()
            acc = .zero
            scheduleLongPress()
        case .pending, .move:
            cancelLongPress()
            if n >= 2 { enterScroll() }
        case .scroll:
            if n >= 3 { enterThree() }
        default:
            break
        }
        ensureRaf()
    }

    func touchesMoved(_ touches: Set<UITouch>) {
        // 先把这一批触点的位置全部更新，再统一算一次位移：
        // 逐指"更新—计算"会拿另一指的上一个时刻位置算中心，
        // 中心在两步之间来回跳（一上一下时尤其明显），并把位移重复累加。
        var deltas: [(touch: UITouch, old: CGPoint, new: CGPoint)] = []
        for t in touches {
            guard let old = pts[t] else { continue }
            let p = t.location(in: t.view)
            deltas.append((touch: t, old: old, new: p))
            pts[t] = p
        }
        applyMoves(deltas)
        ensureRaf()
    }

    func touchesEnded(_ touches: Set<UITouch>, cancelled: Bool) {
        let now = CACurrentMediaTime()
        // 先取抬手位置再移除：tap 距离判定要用它（移除后查不到 = 永远不成 tap）
        var released: [UITouch: CGPoint] = [:]
        for t in touches {
            released[t] = t.location(in: t.view)
            pts.removeValue(forKey: t)
        }
        switch state {
        case .pending:
            cancelLongPress()
            let dt = now - downT
            let end = mainTouch.flatMap { released[$0] ?? pts[$0] }
            let moved = end.map { hypot($0.x - mainAnchor.x, $0.y - mainAnchor.y) } ?? .greatestFiniteMagnitude
            if !cancelled && opts.tapEnabled && dt < Self.tapMs && moved <= Self.deadZone {
                handleTap()
            }
            if pts.count == 1, let (t, p) = pts.first {
                state = .pending
                mainTouch = t
                mainAnchor = p
                downT = now
                scheduleLongPress()
            } else {
                state = .idle
            }
        case .move:
            if pts.count >= 2 { enterScroll() }
            else if pts.isEmpty { state = .idle }
        case .drag:
            if pts.isEmpty {
                send(Protocol.buttonFrame(Protocol.btnLeft, down: false))
                state = .idle
            }
        case .scroll:
            if pts.isEmpty {
                if !cancelled && (now - twoStartT) < Self.tapMs && twoMoved < Self.deadZone {
                    send(Protocol.tapFrame(Protocol.btnRight, count: 1)) // 双指点按=右键
                } else {
                    startInertia()
                }
                state = .idle
            } else {
                if !cancelled { startInertia() }
                state = .freeze
            }
        case .three, .freeze:
            if pts.isEmpty { state = .idle }
        default:
            break
        }
        ensureRaf()
    }

    func releaseAll() {
        cancelLongPress()
        displayLink?.invalidate(); displayLink = nil
        inertiaLink?.invalidate(); inertiaLink = nil
        if state == .drag { send(Protocol.buttonFrame(Protocol.btnLeft, down: false)) }
        pts.removeAll()
        state = .idle
    }

    // ---- 内部 ----

    private func center(_ values: [CGPoint]) -> CGPoint {
        guard !values.isEmpty else { return .zero }
        let sx = values.reduce(0.0) { $0 + $1.x }
        let sy = values.reduce(0.0) { $0 + $1.y }
        return CGPoint(x: sx / CGFloat(values.count), y: sy / CGFloat(values.count))
    }

    private func scheduleLongPress() {
        longTimer = Timer.scheduledTimer(withTimeInterval: opts.longPressMs / 1000, repeats: false) { [weak self] _ in
            guard let self, self.state == .pending else { return }
            self.state = .drag
            self.send(Protocol.buttonFrame(Protocol.btnLeft, down: true))
            self.haptic()
            self.acc = .zero
        }
    }

    private func cancelLongPress() {
        longTimer?.invalidate()
        longTimer = nil
    }

    /// 触控区轻点 = 鼠标左键，抬手立即发送
    private func handleTap() {
        send(Protocol.tapFrame(Protocol.btnLeft, count: 1))
    }

    private func enterScroll() {
        state = .scroll
        acc = .zero; sacc = .zero; pacc = 0
        pinchMode = false
        scrollArmed = false
        scrollArmedDist = 0
        scrollTouches = Array(pts.keys.prefix(2))
        let a = pts[scrollTouches[0]] ?? .zero
        let b = pts[scrollTouches[1]] ?? .zero
        twoCenter = CGPoint(x: (a.x + b.x) / 2, y: (a.y + b.y) / 2)
        twoDist = hypot(a.x - b.x, a.y - b.y)
        twoDistStart = twoDist
        twoStartT = CACurrentMediaTime()
        twoMoved = 0
        samples = [(twoStartT, twoCenter.x, twoCenter.y)]
    }

    private func enterThree() {
        state = .three
        threeAnchor = center(Array(pts.values))
        threeFired = false
    }

    /// 处理一批触点位移（位置已全部更新完毕）
    private func applyMoves(_ deltas: [(touch: UITouch, old: CGPoint, new: CGPoint)]) {
        switch state {
        case .pending:
            for d in deltas {
                acc.x += d.new.x - d.old.x
                acc.y += d.new.y - d.old.y
            }
            if let m = mainTouch, let p = pts[m],
               hypot(p.x - mainAnchor.x, p.y - mainAnchor.y) > Self.deadZone {
                cancelLongPress()
                state = .move
            }
        case .move, .drag:
            for d in deltas {
                acc.x += d.new.x - d.old.x
                acc.y += d.new.y - d.old.y
            }
        case .scroll:
            updateScroll()
        case .three:
            guard !threeFired else { return }
            let c = center(Array(pts.values))
            let dx3 = c.x - threeAnchor.x, dy3 = c.y - threeAnchor.y
            if hypot(dx3, dy3) > Self.threeThresh {
                threeFired = true
                let id: UInt8
                if abs(dx3) > abs(dy3) {
                    id = dx3 > 0 ? Protocol.gestureRight : Protocol.gestureLeft
                } else {
                    id = dy3 > 0 ? Protocol.gestureDown : Protocol.gestureUp
                }
                send(Protocol.gestureFrame(id))
            }
        default:
            break
        }
    }

    /// 双指滚动/捏合判定（每帧按整批触点算一次，不再逐指）。
    ///
    /// 捏合判据用"相对初始间距的累计变化量"，而不是相邻帧差：
    /// 一上一下竖直分开时初始间距很大，平行滑动时手指间角度微小差异会让帧间
    /// 间距抖动几十像素，用帧间差 + 10pt 阈值会被轻易点亮，滚动随即被吞掉。
    /// 累计量对往复抖动会相互抵消，只有真正捏开/捏合才稳定越过阈值。
    private func updateScroll() {
        guard scrollTouches.count >= 2,
              let a0 = pts[scrollTouches[0]],
              let b0 = pts[scrollTouches[1]] else { return }
        let nc = CGPoint(x: (a0.x + b0.x) / 2, y: (a0.y + b0.y) / 2)
        let nd = hypot(a0.x - b0.x, a0.y - b0.y)

        // 捏合判定用"相对起始间距的比例"，不用绝对点值：
        // 两指一上一下竖直分开时起始间距很大，平行滑动时手指间角度微小差异造成的
        // 间距变化也会达到几十 pt —— 绝对阈值会被轻易越过，pinchMode 一旦点亮
        // 滚动就彻底失效。按比例看 2% 属于纯抖动，真正的捏合缩放通常有 30% 以上。
        let ratio = twoDistStart > 1 ? abs(nd - twoDistStart) / twoDistStart : 0
        if !pinchMode && ratio > Self.pinchRatio && abs(nd - twoDistStart) > Self.deadZone {
            pinchMode = true
        }

        let mcx = nc.x - twoCenter.x
        let mcy = nc.y - twoCenter.y
        twoMoved += hypot(mcx, mcy)

        if pinchMode {
            pacc += Double(nd - twoDist)
        } else if !scrollArmed {
            // 滚动起步死区：吃掉手指刚落下时的轻微晃动
            scrollArmedDist += hypot(mcx, mcy)
            if scrollArmedDist > Self.deadZone { scrollArmed = true }
        } else {
            sacc.x += mcx
            sacc.y += mcy
        }
        twoCenter = nc; twoDist = nd

        let now = CACurrentMediaTime()
        samples.append((now, nc.x, nc.y))
        while samples.count > 2 && now - samples[0].t > 0.1 { samples.removeFirst() }
    }

    // ---- CADisplayLink 合帧（每帧每类最多 1 帧）----

    private func ensureRaf() {
        guard displayLink == nil else { return }
        lastRafT = CACurrentMediaTime()
        let link = CADisplayLink(target: self, selector: #selector(flush))
        link.add(to: .main, forMode: .common)
        displayLink = link
    }

    @objc private func flush() {
        let now = CACurrentMediaTime()
        let dtMs = min(50, max(1, (now - lastRafT) * 1000))
        lastRafT = now
        switch state {
        case .pending, .move, .drag:
            if acc != .zero {
                let v = hypot(acc.x, acc.y) / CGFloat(dtMs)
                let factor = 1.0 + opts.accelK * min(v / Self.vMax, 1.0)
                send(Protocol.moveFrame(dx: Int(acc.x * opts.sens * factor), dy: Int(acc.y * opts.sens * factor)))
                acc = .zero
            }
        case .scroll:
            if pinchMode {
                // 不足 1px 的累计量留到下一帧，避免慢速捏合被截成 0 丢掉
                let di = Int(pacc)
                if di != 0 { send(Protocol.pinchFrame(dscale: di, dx: 0, dy: 0)); pacc -= Double(di) }
            } else {
                // 慢速滚动时每帧不足 1px：取整后把小数留在累计量里，避免位移被丢光
                let wx = sacc.x * opts.scrollSpeed
                let wy = sacc.y * opts.scrollSpeed
                let ix = Int(wx)
                let iy = Int(wy)
                if ix != 0 || iy != 0 {
                    send(Protocol.scrollFrame(dx: ix, dy: iy))
                    sacc.x = (wx - CGFloat(ix)) / opts.scrollSpeed
                    sacc.y = (wy - CGFloat(iy)) / opts.scrollSpeed
                }
            }
        default:
            break
        }
        switch state {
        case .pending, .move, .drag, .scroll, .three:
            break // 继续下一帧
        default:
            displayLink?.invalidate()
            displayLink = nil
        }
    }

    // ---- 惯性（指数衰减）----

    private func startInertia() {
        guard samples.count >= 2 else { return }
        let first = samples[0], last = samples[samples.count - 1]
        let dtMs = (last.t - first.t) * 1000
        guard dtMs >= 5 else { return }
        inertiaV = CGPoint(
            x: (last.x - first.x) / CGFloat(dtMs) * opts.scrollSpeed,
            y: (last.y - first.y) / CGFloat(dtMs) * opts.scrollSpeed
        )
        guard hypot(inertiaV.x, inertiaV.y) >= 0.05 else { return }
        inertiaLastT = CACurrentMediaTime()
        inertiaLink?.invalidate()
        let link = CADisplayLink(target: self, selector: #selector(inertiaStep))
        link.add(to: .main, forMode: .common)
        inertiaLink = link
    }

    @objc private func inertiaStep() {
        let now = CACurrentMediaTime()
        let dtMs = min(50, max(1, (now - inertiaLastT) * 1000))
        inertiaLastT = now
        let dx = inertiaV.x * CGFloat(dtMs), dy = inertiaV.y * CGFloat(dtMs)
        send(Protocol.scrollFrame(dx: Int(dx), dy: Int(dy)))
        let decay = pow(Self.inertiaLambda, dtMs / 16.7)
        inertiaV.x *= CGFloat(decay); inertiaV.y *= CGFloat(decay)
        if hypot(dx, dy) > Self.inertiaStopPx && hypot(inertiaV.x, inertiaV.y) > 0.02 {
            return // 继续
        }
        inertiaLink?.invalidate()
        inertiaLink = nil
    }
}
