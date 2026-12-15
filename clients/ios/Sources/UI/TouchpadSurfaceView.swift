import SwiftUI
import UIKit

// MARK: - TouchpadSurfaceView

struct TouchpadSurfaceView: View {
    let engine: GestureEngine
    let isHighlighted: Bool
    var cornerRadius: CGFloat = 22

    @Environment(\.palmPalette) private var palette

    var body: some View {
        RawTouchpadRepresentable(
            engine: engine,
            dotColor: palette.trackpadDotUI,
            accentColor: palette.accentUI
        )
        .background(palette.trackpad)
        .clipShape(RoundedRectangle(cornerRadius: cornerRadius, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: cornerRadius, style: .continuous)
                .strokeBorder(
                    isHighlighted ? palette.accent : palette.hairline,
                    lineWidth: isHighlighted ? 1.75 : 1.0
                )
        )
    }
}

private struct RawTouchpadRepresentable: UIViewRepresentable {
    let engine: GestureEngine
    let dotColor: UIColor
    let accentColor: UIColor

    func makeUIView(context: Context) -> RawTouchpadUIView {
        let view = RawTouchpadUIView()
        view.bind(engine: engine)
        view.updateStyle(dotColor: dotColor, accentColor: accentColor)
        return view
    }

    func updateUIView(_ uiView: RawTouchpadUIView, context: Context) {
        uiView.bind(engine: engine)
        uiView.updateStyle(dotColor: dotColor, accentColor: accentColor)
    }
}

private final class RawTouchpadUIView: UIView {
    private weak var engine: GestureEngine?
    private var displayLink: CADisplayLink?

    private var touchIdMap: [ObjectIdentifier: Int] = [:]
    private var nextTouchId: Int = 1

    private var activeTouches: [VisualTouch] = []
    private var isDraggingVisual: Bool = false

    private var dotColor: UIColor = UIColor(argb: 0x11FFFFFF)
    private var accentColor: UIColor = UIColor(argb: 0xFF3B82F6)
    private var cachedGridImage: UIImage?
    private var cachedGridSize: CGSize = .zero
    private var cachedGridScale: CGFloat = 0

    private let normalGlowRadius: CGFloat = 38.0
    private let dragGlowRadius: CGFloat = 52.0

    override init(frame: CGRect) {
        super.init(frame: frame)
        isMultipleTouchEnabled = true
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        displayLink?.invalidate()
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window == nil {
            stopDisplayLink()
        } else if engine?.hasActiveInertia == true {
            startDisplayLink()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if bounds.size != cachedGridSize {
            cachedGridImage = nil
            setNeedsDisplay()
        }
    }

    func bind(engine: GestureEngine) {
        guard self.engine !== engine else { return }
        self.engine = engine
        engine.onVisualFrame = { [weak self] touches, dragging in
            guard let self else { return }
            self.activeTouches = touches
            self.isDraggingVisual = dragging
            self.setNeedsDisplay()
        }
        engine.onInertiaActiveChanged = { [weak self] active in
            guard let self else { return }
            if active {
                self.startDisplayLink()
            } else {
                self.stopDisplayLink()
            }
        }
        if engine.hasActiveInertia && window != nil {
            startDisplayLink()
        }
    }

    func updateStyle(dotColor: UIColor, accentColor: UIColor) {
        var needsRedraw = false
        if !self.dotColor.isEqual(dotColor) {
            self.dotColor = dotColor
            self.cachedGridImage = nil
            needsRedraw = true
        }
        if !self.accentColor.isEqual(accentColor) {
            self.accentColor = accentColor
            needsRedraw = true
        }
        if needsRedraw {
            setNeedsDisplay()
        }
    }

    // MARK: - CADisplayLink

    private func startDisplayLink() {
        guard displayLink == nil, window != nil else { return }
        let link = CADisplayLink(target: self, selector: #selector(onDisplayLinkTick(_:)))
        if #available(iOS 15.0, *) {
            link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 120, preferred: 120)
        }
        link.add(to: .main, forMode: .common)
        displayLink = link
    }

    private func stopDisplayLink() {
        displayLink?.invalidate()
        displayLink = nil
    }

    @objc private func onDisplayLinkTick(_ link: CADisplayLink) {
        guard let engine else {
            stopDisplayLink()
            return
        }
        engine.tick(nowSec: link.timestamp)
        if !engine.hasActiveInertia {
            stopDisplayLink()
        }
    }

    // MARK: - Multi-Touch Handling

    private func id(for touch: UITouch) -> Int {
        let key = ObjectIdentifier(touch)
        if let existing = touchIdMap[key] {
            return existing
        }
        let assigned = nextTouchId
        nextTouchId &+= 1
        if nextTouchId == 0 { nextTouchId = 1 }
        touchIdMap[key] = assigned
        return assigned
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let engine else { return }
        for touch in touches {
            let tid = id(for: touch)
            let loc = touch.location(in: self)
            engine.handleTouchDown(id: tid, x: Float(loc.x), y: Float(loc.y))
        }
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let engine else { return }

        // If a single touch moved and iOS provided coalesced high-frequency samples, replay each slice cleanly.
        if touches.count == 1,
           let only = touches.first,
           let coalesced = event?.coalescedTouches(for: only),
           coalesced.count > 1 {
            let tid = id(for: only)
            for sample in coalesced {
                let loc = sample.location(in: self)
                engine.handleTouchesMoved(
                    [(id: tid, x: Float(loc.x), y: Float(loc.y))],
                    timestampSec: sample.timestamp
                )
            }
            return
        }

        var batch: [(id: Int, x: Float, y: Float)] = []
        batch.reserveCapacity(touches.count)
        var latestTimestamp: Double?
        for touch in touches {
            let tid = id(for: touch)
            let loc = touch.location(in: self)
            batch.append((id: tid, x: Float(loc.x), y: Float(loc.y)))
            if latestTimestamp == nil || touch.timestamp > latestTimestamp! {
                latestTimestamp = touch.timestamp
            }
        }
        engine.handleTouchesMoved(batch, timestampSec: latestTimestamp)
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let engine else { return }
        for touch in touches {
            let key = ObjectIdentifier(touch)
            let tid = touchIdMap.removeValue(forKey: key) ?? id(for: touch)
            let loc = touch.location(in: self)
            engine.handleTouchUp(id: tid, x: Float(loc.x), y: Float(loc.y))
        }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        touchIdMap.removeAll()
        engine?.cancel()
    }

    // MARK: - Rendering (Cached 24pt Dot Grid + Radial Fingertip Auras)

    private func ensureGridImage() -> UIImage? {
        let size = bounds.size
        guard size.width > 1, size.height > 1 else { return nil }
        let scale = window?.screen.scale ?? UIScreen.main.scale
        if let cached = cachedGridImage, cachedGridSize == size, cachedGridScale == scale {
            return cached
        }
        let format = UIGraphicsImageRendererFormat()
        format.scale = scale
        format.opaque = false
        let renderer = UIGraphicsImageRenderer(size: size, format: format)
        let img = renderer.image { ctx in
            let cg = ctx.cgContext
            cg.setFillColor(dotColor.cgColor)
            let step: CGFloat = 24.0
            let radius: CGFloat = 1.05
            var y: CGFloat = step * 0.5
            while y < size.height {
                var x: CGFloat = step * 0.5
                while x < size.width {
                    let rect = CGRect(x: x - radius, y: y - radius, width: radius * 2, height: radius * 2)
                    cg.fillEllipse(in: rect)
                    x += step
                }
                y += step
            }
        }
        cachedGridImage = img
        cachedGridSize = size
        cachedGridScale = scale
        return img
    }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        if let grid = ensureGridImage() {
            grid.draw(in: bounds)
        }
        guard !activeTouches.isEmpty else { return }

        let radius = isDraggingVisual ? dragGlowRadius : normalGlowRadius
        let centerAlpha: CGFloat = isDraggingVisual ? 0.34 : 0.20
        let colors = [
            accentColor.withAlphaComponent(centerAlpha).cgColor,
            accentColor.withAlphaComponent(0.0).cgColor,
        ] as CFArray
        let locations: [CGFloat] = [0.0, 1.0]
        guard let gradient = CGGradient(
            colorsSpace: CGColorSpaceCreateDeviceRGB(),
            colors: colors,
            locations: locations
        ) else {
            return
        }

        for touch in activeTouches {
            let pt = CGPoint(x: CGFloat(touch.x), y: CGFloat(touch.y))
            cg.drawRadialGradient(
                gradient,
                startCenter: pt,
                startRadius: 0,
                endCenter: pt,
                endRadius: radius,
                options: []
            )
        }
    }
}

// MARK: - CompactClickBarView (48pt, 50/50 Left | Right)

struct CompactClickBarView: View {
    let onButton: (MouseBtn, Bool) -> Void
    var height: CGFloat = 48

    @Environment(\.palmPalette) private var palette

    var body: some View {
        RawClickBarRepresentable(
            onButton: onButton,
            dividerColor: palette.hairlineUI,
            highlightColor: palette.accentSoftUI,
            accentColor: palette.accentUI,
            labelColor: palette.textSecondaryUI
        )
        .frame(maxWidth: .infinity)
        .frame(height: height)
        .background(palette.surface)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(palette.hairline, lineWidth: 1)
        )
    }
}

private struct RawClickBarRepresentable: UIViewRepresentable {
    let onButton: (MouseBtn, Bool) -> Void
    let dividerColor: UIColor
    let highlightColor: UIColor
    let accentColor: UIColor
    let labelColor: UIColor

    func makeUIView(context: Context) -> RawClickBarUIView {
        let v = RawClickBarUIView()
        v.onButton = onButton
        v.updateStyle(divider: dividerColor, highlight: highlightColor, accent: accentColor, label: labelColor)
        return v
    }

    func updateUIView(_ uiView: RawClickBarUIView, context: Context) {
        uiView.onButton = onButton
        uiView.updateStyle(divider: dividerColor, highlight: highlightColor, accent: accentColor, label: labelColor)
    }
}

private final class RawClickBarUIView: UIView {
    var onButton: ((MouseBtn, Bool) -> Void)?

    private var activeTouches: [ObjectIdentifier: MouseBtn] = [:]
    private var dividerColor: UIColor = UIColor(argb: 0x16FFFFFF)
    private var highlightColor: UIColor = UIColor(argb: 0x263B82F6)
    private var accentColor: UIColor = UIColor(argb: 0xFF3B82F6)
    private var labelColor: UIColor = UIColor(argb: 0xFF9AA3B5)

    override init(frame: CGRect) {
        super.init(frame: frame)
        isMultipleTouchEnabled = true
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func updateStyle(divider: UIColor, highlight: UIColor, accent: UIColor, label: UIColor) {
        dividerColor = divider
        highlightColor = highlight
        accentColor = accent
        labelColor = label
        setNeedsDisplay()
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        let half = bounds.width * 0.5
        for touch in touches {
            let loc = touch.location(in: self)
            let btn: MouseBtn = loc.x < half ? .left : .right
            let wasHeld = activeTouches.values.contains(btn)
            activeTouches[ObjectIdentifier(touch)] = btn
            if !wasHeld {
                onButton?(btn, true)
            }
        }
        setNeedsDisplay()
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        for touch in touches {
            if let btn = activeTouches.removeValue(forKey: ObjectIdentifier(touch)),
               !activeTouches.values.contains(btn) {
                onButton?(btn, false)
            }
        }
        setNeedsDisplay()
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        let held = Set(activeTouches.values)
        activeTouches.removeAll()
        for btn in held {
            onButton?(btn, false)
        }
        setNeedsDisplay()
    }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        let w = bounds.width
        let h = bounds.height
        let half = w * 0.5

        let leftPressed = activeTouches.values.contains(.left)
        let rightPressed = activeTouches.values.contains(.right)

        cg.setFillColor(highlightColor.cgColor)
        if leftPressed {
            cg.fill(CGRect(x: 0, y: 0, width: half, height: h))
        }
        if rightPressed {
            cg.fill(CGRect(x: half, y: 0, width: w - half, height: h))
        }

        cg.setStrokeColor(dividerColor.cgColor)
        cg.setLineWidth(1.0)
        cg.move(to: CGPoint(x: half, y: 10))
        cg.addLine(to: CGPoint(x: half, y: h - 10))
        cg.strokePath()

        drawCenteredText("左键", center: CGPoint(x: half * 0.5, y: h * 0.5), color: leftPressed ? accentColor : labelColor, fontSize: 13.5)
        drawCenteredText("右键", center: CGPoint(x: half * 1.5, y: h * 0.5), color: rightPressed ? accentColor : labelColor, fontSize: 13.5)
    }

    private func drawCenteredText(_ text: String, center: CGPoint, color: UIColor, fontSize: CGFloat) {
        let attrs: [NSAttributedString.Key: Any] = [
            .font: UIFont.systemFont(ofSize: fontSize, weight: .medium),
            .foregroundColor: color,
        ]
        let ns = text as NSString
        let size = ns.size(withAttributes: attrs)
        ns.draw(
            at: CGPoint(x: center.x - size.width * 0.5, y: center.y - size.height * 0.5),
            withAttributes: attrs
        )
    }
}

// MARK: - LandscapeBottomBarView (46pt, Left 30% | Gesture Rail 40% | Right 30%)

struct LandscapeBottomBarView: View {
    let onButton: (MouseBtn, Bool) -> Void
    let onGestureSwipe: (GestureDir) -> Void
    let onRailTap: () -> Void

    @Environment(\.palmPalette) private var palette

    var body: some View {
        RawLandscapeBottomBarRepresentable(
            onButton: onButton,
            onGestureSwipe: onGestureSwipe,
            onRailTap: onRailTap,
            dividerColor: palette.hairlineUI,
            highlightColor: palette.accentSoftUI,
            accentColor: palette.accentUI,
            labelColor: palette.textSecondaryUI,
            mutedColor: palette.textMutedUI
        )
        .frame(maxWidth: .infinity)
        .frame(height: 46)
        .background(palette.surface)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(palette.hairline, lineWidth: 1)
        )
    }
}

private struct RawLandscapeBottomBarRepresentable: UIViewRepresentable {
    let onButton: (MouseBtn, Bool) -> Void
    let onGestureSwipe: (GestureDir) -> Void
    let onRailTap: () -> Void
    let dividerColor: UIColor
    let highlightColor: UIColor
    let accentColor: UIColor
    let labelColor: UIColor
    let mutedColor: UIColor

    func makeUIView(context: Context) -> RawLandscapeBottomBarUIView {
        let v = RawLandscapeBottomBarUIView()
        v.onButton = onButton
        v.onGestureSwipe = onGestureSwipe
        v.onRailTap = onRailTap
        v.updateStyle(
            divider: dividerColor,
            highlight: highlightColor,
            accent: accentColor,
            label: labelColor,
            muted: mutedColor
        )
        return v
    }

    func updateUIView(_ uiView: RawLandscapeBottomBarUIView, context: Context) {
        uiView.onButton = onButton
        uiView.onGestureSwipe = onGestureSwipe
        uiView.onRailTap = onRailTap
        uiView.updateStyle(
            divider: dividerColor,
            highlight: highlightColor,
            accent: accentColor,
            label: labelColor,
            muted: mutedColor
        )
    }
}

private final class RawLandscapeBottomBarUIView: UIView {
    var onButton: ((MouseBtn, Bool) -> Void)?
    var onGestureSwipe: ((GestureDir) -> Void)?
    var onRailTap: (() -> Void)?

    private var leftTouchKey: ObjectIdentifier?
    private var rightTouchKey: ObjectIdentifier?
    private var railTouchKey: ObjectIdentifier?
    private var railStart: CGPoint = .zero
    private var railDownSec: TimeInterval = 0
    private var railFired: Bool = false
    private var railFeedbackDir: GestureDir?

    private var dividerColor: UIColor = UIColor(argb: 0x16FFFFFF)
    private var highlightColor: UIColor = UIColor(argb: 0x263B82F6)
    private var accentColor: UIColor = UIColor(argb: 0xFF3B82F6)
    private var labelColor: UIColor = UIColor(argb: 0xFF9AA3B5)
    private var mutedColor: UIColor = UIColor(argb: 0xFF5D6677)

    override init(frame: CGRect) {
        super.init(frame: frame)
        isMultipleTouchEnabled = true
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func updateStyle(divider: UIColor, highlight: UIColor, accent: UIColor, label: UIColor, muted: UIColor) {
        dividerColor = divider
        highlightColor = highlight
        accentColor = accent
        labelColor = label
        mutedColor = muted
        setNeedsDisplay()
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        let w = bounds.width
        let leftEnd = w * 0.30
        let rightStart = w * 0.70

        for touch in touches {
            let key = ObjectIdentifier(touch)
            let loc = touch.location(in: self)
            if loc.x < leftEnd {
                if leftTouchKey == nil {
                    leftTouchKey = key
                    onButton?(.left, true)
                }
            } else if loc.x >= rightStart {
                if rightTouchKey == nil {
                    rightTouchKey = key
                    onButton?(.right, true)
                }
            } else {
                if railTouchKey == nil {
                    railTouchKey = key
                    railStart = loc
                    railDownSec = ProcessInfo.processInfo.systemUptime
                    railFired = false
                    railFeedbackDir = nil
                }
            }
        }
        setNeedsDisplay()
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let rKey = railTouchKey, !railFired else { return }
        for touch in touches where ObjectIdentifier(touch) == rKey {
            let loc = touch.location(in: self)
            let dx = Float(loc.x - railStart.x)
            let dy = Float(loc.y - railStart.y)
            if let dir = GestureEngine.classifyRailSwipe(dx: dx, dy: dy) {
                railFired = true
                railFeedbackDir = dir
                onGestureSwipe?(dir)
                setNeedsDisplay()
            }
        }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        let now = ProcessInfo.processInfo.systemUptime
        for touch in touches {
            let key = ObjectIdentifier(touch)
            if key == leftTouchKey {
                leftTouchKey = nil
                onButton?(.left, false)
            } else if key == rightTouchKey {
                rightTouchKey = nil
                onButton?(.right, false)
            } else if key == railTouchKey {
                let loc = touch.location(in: self)
                let dist = hypot(loc.x - railStart.x, loc.y - railStart.y)
                let wasTap = !railFired && (now - railDownSec) <= 0.24 && dist < 10.0
                railTouchKey = nil
                railFeedbackDir = nil
                if wasTap {
                    onRailTap?()
                }
            }
        }
        setNeedsDisplay()
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        if leftTouchKey != nil {
            leftTouchKey = nil
            onButton?(.left, false)
        }
        if rightTouchKey != nil {
            rightTouchKey = nil
            onButton?(.right, false)
        }
        railTouchKey = nil
        railFeedbackDir = nil
        setNeedsDisplay()
    }

    override func draw(_ rect: CGRect) {
        guard let cg = UIGraphicsGetCurrentContext() else { return }
        let w = bounds.width
        let h = bounds.height
        let leftEnd = w * 0.30
        let rightStart = w * 0.70

        cg.setFillColor(highlightColor.cgColor)
        if leftTouchKey != nil {
            cg.fill(CGRect(x: 0, y: 0, width: leftEnd, height: h))
        }
        if railTouchKey != nil {
            cg.fill(CGRect(x: leftEnd, y: 0, width: rightStart - leftEnd, height: h))
        }
        if rightTouchKey != nil {
            cg.fill(CGRect(x: rightStart, y: 0, width: w - rightStart, height: h))
        }

        cg.setStrokeColor(dividerColor.cgColor)
        cg.setLineWidth(1.0)
        cg.move(to: CGPoint(x: leftEnd, y: 10))
        cg.addLine(to: CGPoint(x: leftEnd, y: h - 10))
        cg.move(to: CGPoint(x: rightStart, y: 10))
        cg.addLine(to: CGPoint(x: rightStart, y: h - 10))
        cg.strokePath()

        drawCenteredText(
            "左键",
            center: CGPoint(x: leftEnd * 0.5, y: h * 0.5),
            color: leftTouchKey != nil ? accentColor : labelColor,
            fontSize: 13.5
        )
        drawCenteredText(
            "右键",
            center: CGPoint(x: (rightStart + w) * 0.5, y: h * 0.5),
            color: rightTouchKey != nil ? accentColor : labelColor,
            fontSize: 13.5
        )

        // Center gesture rail grabber pill
        let centerX = (leftEnd + rightStart) * 0.5
        let pillRect = CGRect(x: centerX - 17, y: 7, width: 34, height: 3)
        let pillAlpha: CGFloat = railTouchKey != nil ? 0.78 : 0.37
        cg.setFillColor(mutedColor.withAlphaComponent(pillAlpha).cgColor)
        let pillPath = UIBezierPath(roundedRect: pillRect, cornerRadius: 1.5)
        cg.addPath(pillPath.cgPath)
        cg.fillPath()

        let railText: String
        switch railFeedbackDir {
        case .left: railText = "← 左滑手势"
        case .right: railText = "右滑手势 →"
        case .up: railText = "↑ 上滑手势"
        case .down: railText = "↓ 下滑手势"
        case nil: railText = "← 切应用 · ↑调度 · 轻点选应用 →"
        }

        drawCenteredText(
            railText,
            center: CGPoint(x: centerX, y: h * 0.65),
            color: railFeedbackDir != nil ? accentColor : mutedColor,
            fontSize: 11.5
        )
    }

    private func drawCenteredText(_ text: String, center: CGPoint, color: UIColor, fontSize: CGFloat) {
        let attrs: [NSAttributedString.Key: Any] = [
            .font: UIFont.systemFont(ofSize: fontSize, weight: .medium),
            .foregroundColor: color,
        ]
        let ns = text as NSString
        let size = ns.size(withAttributes: attrs)
        ns.draw(
            at: CGPoint(x: center.x - size.width * 0.5, y: center.y - size.height * 0.5),
            withAttributes: attrs
        )
    }
}
