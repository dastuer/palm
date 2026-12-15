package io.palm.android.core

import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import android.view.MotionEvent
import io.palm.android.core.ProtocolV2.ScrollPhase
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow

enum class TwoFingerIntent {
    Undecided,
    Scroll,
    Pinch,
}

/**
 * Pure gesture math verified against `spec/gesture-vectors.json`.
 */
object GestureMath {
    internal const val SCROLL_START_DEAD_ZONE_DP = 7f
    private const val SCROLL_PINCH_GUARD_DP = 13f
    private const val PINCH_MIN_START_DIST_DP = 16f
    private const val PINCH_MIN_DELTA_DP = 16f
    private const val PINCH_MAX_START_DELTA_DP = 28f
    private const val PINCH_RATIO_THRESH = 0.24f
    private const val PINCH_MIN_PER_FINGER_DP = 4.5f
    private const val PINCH_GUARD_PER_FINGER_DP = 3.0f
    private const val PINCH_DOMINANCE_RATIO = 1.8f
    private const val PINCH_MAX_COS_ANGLE = -0.25f
    private const val PINCH_MIN_DENOM_DP = 48f

    /**
     * Phone-to-desktop smoothstep pointer acceleration curve (matches `spec/gesture-vectors.json`).
     * - Slow micro-aiming (<35 dp/s): 0.90x precision floor
     * - Fast flick across 1080p/4K/multi-monitor (>=1100 dp/s): 4.20x ceiling
     */
    fun accelerationGain(speedDpPerSec: Float, sensitivity: Float, accelerated: Boolean): Float {
        if (!accelerated) return sensitivity
        val t = ((speedDpPerSec - 35f) / 1065f).coerceIn(0f, 1f)
        val smooth = t * t * (3f - 2f * t)
        return sensitivity * (0.90f + 3.30f * smooth)
    }

    /**
     * Soft dominant-axis lock for two-finger scrolling: suppresses micro horizontal drift
     * while scrolling vertically (and vice versa), without blocking intentional diagonal panning.
     */
    fun applyScrollAxisBias(dx: Float, dy: Float): Pair<Float, Float> {
        val ax = abs(dx)
        val ay = abs(dy)
        return when {
            ay > ax * 2.5f && ax < 1.8f -> (dx * 0.15f) to dy
            ax > ay * 2.5f && ay < 1.8f -> dx to (dy * 0.15f)
            else -> dx to dy
        }
    }

    /**
     * Classify initial two-finger motion into Scroll vs Pinch without false-triggering zoom
     * during staggered, uneven-speed, or slightly splaying two-finger scrolls.
     *
     * Pinch requires BOTH fingers to travel radially in opposite directions along the midpoint axis,
     * with an obtuse angle between finger displacements and spacing delta dominating center translation.
     */
    fun classifyTwoFinger(
        startAX: Float,
        startAY: Float,
        startBX: Float,
        startBY: Float,
        curAX: Float,
        curAY: Float,
        curBX: Float,
        curBY: Float,
        pinchEnabled: Boolean = true,
    ): TwoFingerIntent {
        val dax = curAX - startAX
        val day = curAY - startAY
        val dbx = curBX - startBX
        val dby = curBY - startBY

        val centerMove = hypot(((dax + dbx) * 0.5f).toDouble(), ((day + dby) * 0.5f).toDouble()).toFloat()
        if (!pinchEnabled) {
            return if (centerMove >= SCROLL_START_DEAD_ZONE_DP) TwoFingerIntent.Scroll else TwoFingerIntent.Undecided
        }

        val r0x = startBX - startAX
        val r0y = startBY - startAY
        val startDist = hypot(r0x.toDouble(), r0y.toDouble()).toFloat()
        val rx = curBX - curAX
        val ry = curBY - curAY
        val curDist = hypot(rx.toDouble(), ry.toDouble()).toFloat()
        val distDelta = curDist - startDist
        val absDistDelta = abs(distDelta)

        var looksLikePinch = false
        if (startDist >= PINCH_MIN_START_DIST_DP && absDistDelta > 0f) {
            // Bisector of start & current inter-finger vectors cancels pure two-finger rotation.
            val midX = r0x + rx
            val midY = r0y + ry
            val midLen = hypot(midX.toDouble(), midY.toDouble()).toFloat()
            val ux = if (midLen > 1e-3f) midX / midLen else r0x / startDist
            val uy = if (midLen > 1e-3f) midY / midLen else r0y / startDist

            val radA = -(dax * ux + day * uy)
            val radB = dbx * ux + dby * uy
            val pinchSign = if (distDelta >= 0f) 1f else -1f
            val alignedA = radA * pinchSign
            val alignedB = radB * pinchSign

            val dot = dax * dbx + day * dby
            val magA = hypot(dax.toDouble(), day.toDouble()).toFloat()
            val magB = hypot(dbx.toDouble(), dby.toDouble()).toFloat()
            val requiredDelta = max(
                PINCH_MIN_DELTA_DP,
                min(startDist * PINCH_RATIO_THRESH, PINCH_MAX_START_DELTA_DP),
            )

            if (
                absDistDelta >= requiredDelta &&
                alignedA >= PINCH_MIN_PER_FINGER_DP &&
                alignedB >= PINCH_MIN_PER_FINGER_DP &&
                magA > 0f &&
                magB > 0f &&
                dot <= PINCH_MAX_COS_ANGLE * magA * magB &&
                absDistDelta >= centerMove * PINCH_DOMINANCE_RATIO
            ) {
                return TwoFingerIntent.Pinch
            }

            looksLikePinch = alignedA >= PINCH_GUARD_PER_FINGER_DP &&
                alignedB >= PINCH_GUARD_PER_FINGER_DP &&
                dot < 0f &&
                absDistDelta > centerMove * 1.4f
        }

        val scrollThresh = if (looksLikePinch) SCROLL_PINCH_GUARD_DP else SCROLL_START_DEAD_ZONE_DP
        return if (centerMove >= scrollThresh) TwoFingerIntent.Scroll else TwoFingerIntent.Undecided
    }

    /**
     * Converts frame-to-frame finger spacing change into permille scale delta.
     * Clamps the denominator floor so zooming out with closely-spaced fingers stays smooth
     * instead of exploding into multiple Cmd+- steps on tiny jitter.
     */
    fun pinchDeltaPermille(prevDistDp: Float, curDistDp: Float): Float {
        if (prevDistDp <= 4f) return 0f
        val denom = prevDistDp.coerceAtLeast(PINCH_MIN_DENOM_DP)
        return ((curDistDp - prevDistDp) / denom) * 1000f
    }

    /**
     * Classify a 3-finger swipe displacement into cardinal ProtocolV2 direction once threshold is crossed.
     */
    fun classifySwipeDirection(dxDp: Float, dyDp: Float, thresholdDp: Float): Byte? {
        if (hypot(dxDp.toDouble(), dyDp.toDouble()) < thresholdDp) return null
        return if (abs(dxDp) > abs(dyDp)) {
            if (dxDp > 0f) ProtocolV2.DIR_RIGHT else ProtocolV2.DIR_LEFT
        } else {
            if (dyDp < 0f) ProtocolV2.DIR_UP else ProtocolV2.DIR_DOWN
        }
    }
}

enum class HapticCue {
    Tap,
    RightClick,
    MiddleClick,
    DragStart,
    DragEnd,
    Pinch,
    ThreeFinger,
}

/**
 * MacBook-grade touchpad gesture engine for Palm v2.
 *
 * Fixes every flaw from v1:
 * - Normalizes all touch input into density-independent dp immediately
 * - Strict nanosecond-to-second frame delta math (zero Choreographer ns/ms bug)
 * - Zero movement emitted during dead-zone PENDING phase (eliminates click drift)
 * - Full sub-pixel Q4 accumulators across Move, Scroll, Pinch, and Inertia
 * - Zero-latency single click + native multi-click (2x/3x) + MacBook Tap-and-Drag
 * - Two-finger scroll with real ScrollPhase + dominant-axis bias + instant touch-down inertia cancel
 */
class GestureEngine(
    private val sendBinary: (ByteArray) -> Unit,
    private val sendMoveQ4: ((dxQ4: Int, dyQ4: Int) -> Unit)? = null,
    private val onMoveStop: () -> Unit = {},
    private val onHaptic: (HapticCue) -> Unit,
    private val onDragChanged: (Boolean) -> Unit = {},
    private val onGestureHud: (String) -> Unit = {},
    private val onFirstTouch: () -> Unit = {},
    private val onSingleClickCompleted: () -> Unit = {},
    private val onSystemGestureConflict: (fingers: Int) -> Unit = {},
    private val onThreeFingerLookUp: () -> Unit = {},
    private val onThreeFingerOpenSwitcher: () -> Unit = {},
    private val onThreeFingerSwipe: ((dir: Byte) -> Unit)? = null,
    private val shouldThreeFingerOpenSwitcher: ((dir: Byte) -> Boolean)? = null,
    private val shouldThreeFingerAppSwitch: ((dir: Byte) -> Boolean?)? = null,
    private val onThreeFingerAppSwitchStart: (forward: Boolean) -> Unit = {},
    private val onThreeFingerAppSwitchStep: (forward: Boolean) -> Unit = {},
    private val onThreeFingerAppSwitchEnd: (cancel: Boolean) -> Unit = {},
    private val isAppSwitcherActive: () -> Boolean = { false },
    private val onAppSwitcherStep: (forward: Boolean) -> Unit = {},
    private val onAppSwitcherEnd: (cancel: Boolean) -> Unit = {},
    private val clockNanos: () -> Long = { System.nanoTime() },
    private val postDelayed: ((Runnable, Long) -> Unit)? = null,
    private val cancelDelayed: ((Runnable) -> Unit)? = null,
) {
    /**
     * Direct zero-allocation render hook for RawTouchpadView (bypasses Compose recomposition at 120Hz).
     */
    var onVisualFrame: ((count: Int, xs: FloatArray, ys: FloatArray, dragging: Boolean) -> Unit)? = null

    data class Options(
        var sensitivity: Float = 1.0f,
        var scrollSpeed: Float = 1.0f,
        var acceleration: Boolean = true,
        var tapToClick: Boolean = true,
        var tapAndDrag: Boolean = true,
        var longPressDrag: Boolean = true,
        var longPressMs: Long = 420L,
        var threeFingerTapAction: ThreeFingerTapAction = ThreeFingerTapAction.LOOK_UP,
        var pinchToZoom: Boolean = true,
    )

    val options = Options()
    var density: Float = 1f

    private enum class State {
        IDLE,
        PENDING,
        MOVE,
        DRAG,
        TWO_FINGER,
        THREE_FINGER,
        APP_SWITCHER,
        FREEZE,
    }

    private data class Pt(var xDp: Float, var yDp: Float, var rawX: Float, var rawY: Float)
    private data class VelocitySample(val tSec: Double, val xDp: Float, val yDp: Float)

    private var state = State.IDLE
    private val points = LinkedHashMap<Int, Pt>()
    private var maxFingersInGesture = 0

    // Single-finger tracking
    private var mainId = -1
    private var mainAnchorX = 0f
    private var mainAnchorY = 0f
    private var downTimeSec = 0.0
    private var lastTapEndSec = -10.0
    private var lastTapX = 0f
    private var lastTapY = 0f
    private var tapStreak = 0
    private var tapDragCandidate = false

    // Sub-pixel pending deltas & smoothed velocity (dp)
    private var moveRemX = 0f
    private var moveRemY = 0f
    private var smoothedSpeedDpPerSec = 0f
    private var lastMoveNanos = 0L
    private var firstTouchNotified = false

    // Reusable buffers to avoid per-frame allocations at 120Hz
    private val visXs = FloatArray(5)
    private val visYs = FloatArray(5)

    // Two-finger scroll / pinch tracking
    private var twoIds = IntArray(0)
    private var twoStartAX = 0f
    private var twoStartAY = 0f
    private var twoStartBX = 0f
    private var twoStartBY = 0f
    private var twoCenterX = 0f
    private var twoCenterY = 0f
    private var twoDistPrev = 0f
    private var twoStartSec = 0.0
    private var twoTotalMoveDp = 0f
    private var twoScrollStarted = false
    private var twoPinchLocked = false
    private var scrollAccX = 0f
    private var scrollAccY = 0f
    private var scrollRemX = 0f
    private var scrollRemY = 0f
    private var pinchAccPermille = 0f
    private val velocitySamples = ArrayDeque<VelocitySample>()

    // Three-finger tracking (tap -> look up / middle click / app switcher, or directional swipe)
    private var threeAnchorX = 0f
    private var threeAnchorY = 0f
    private var threePrevX = 0f
    private var threePrevY = 0f
    private var threeStartSec = 0.0
    private var threeTotalMoveDp = 0f
    private var threeFired = false
    private var threeAppSwitchActive = false
    private var threeAppSwitchAccX = 0f

    // Direct inline app-switcher tracking (no modal overlay)
    private var switcherAccX = 0f
    private var switcherMoved = false
    private var switcherMaxFingers = 0
    private var switcherTwoStartSec = 0.0
    private var switcherCentroidX = 0f
    private var switcherCentroidY = 0f
    private var switcherTotalMoveDp = 0f

    // Inertia state (dp/sec)
    private var inertiaActive = false
    private var inertiaVx = 0f
    private var inertiaVy = 0f
    private var inertiaRemX = 0f
    private var inertiaRemY = 0f
    private var inertiaLastNanos = 0L

    // Choreographer (inertia) & timers
    private var rafPosted = false
    private val handler: Handler by lazy { Handler(Looper.getMainLooper()) }
    private var longPressToken: Runnable? = null

    private fun nowSec(): Double = clockNanos() / 1_000_000_000.0

    private fun scheduleTimer(r: Runnable, delayMs: Long) {
        val custom = postDelayed
        if (custom != null) custom.invoke(r, delayMs) else handler.postDelayed(r, delayMs)
    }

    private fun removeTimer(r: Runnable) {
        val custom = cancelDelayed
        if (custom != null) custom.invoke(r) else handler.removeCallbacks(r)
    }

    fun onTouchEvent(e: MotionEvent): Boolean {
        val d = density.coerceAtLeast(0.5f)
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val idx = e.actionIndex
                handlePointerDown(e.getPointerId(idx), e.getX(idx), e.getY(idx))
                return true
            }
            MotionEvent.ACTION_MOVE -> {
                val count = e.pointerCount
                var mainDx = 0f
                var mainDy = 0f
                var hasMainDelta = false
                for (i in 0 until count) {
                    val id = e.getPointerId(i)
                    val rx = e.getX(i)
                    val ry = e.getY(i)
                    val nx = rx / d
                    val ny = ry / d
                    val p = points[id]
                    if (p != null) {
                        val dx = nx - p.xDp
                        val dy = ny - p.yDp
                        p.xDp = nx
                        p.yDp = ny
                        p.rawX = rx
                        p.rawY = ry
                        if (id == mainId) {
                            mainDx = dx
                            mainDy = dy
                            hasMainDelta = true
                        }
                    }
                }
                commitPointerMove(hasMainDelta, mainDx, mainDy)
                emitVisualState()
                return true
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val idx = e.actionIndex
                handlePointerUp(e.getPointerId(idx), e.getX(idx), e.getY(idx))
                return true
            }
            MotionEvent.ACTION_CANCEL -> {
                handleCancel()
                return true
            }
        }
        emitVisualState()
        return true
    }

    internal fun handlePointerDown(id: Int, rx: Float, ry: Float) {
        val d = density.coerceAtLeast(0.5f)
        if (!firstTouchNotified) {
            firstTouchNotified = true
            onFirstTouch()
        }
        points[id] = Pt(rx / d, ry / d, rx, ry)
        if (points.size > maxFingersInGesture) {
            maxFingersInGesture = points.size
        }
        lastMoveNanos = clockNanos()
        onPointerDown(id)
        emitVisualState()
    }

    internal fun handleBatchMove(ids: IntArray, xs: FloatArray, ys: FloatArray) {
        val d = density.coerceAtLeast(0.5f)
        var mainDx = 0f
        var mainDy = 0f
        var hasMainDelta = false
        for (i in ids.indices) {
            val id = ids[i]
            val rx = xs[i]
            val ry = ys[i]
            val nx = rx / d
            val ny = ry / d
            val p = points[id]
            if (p != null) {
                val dx = nx - p.xDp
                val dy = ny - p.yDp
                p.xDp = nx
                p.yDp = ny
                p.rawX = rx
                p.rawY = ry
                if (id == mainId) {
                    mainDx = dx
                    mainDy = dy
                    hasMainDelta = true
                }
            }
        }
        commitPointerMove(hasMainDelta, mainDx, mainDy)
        emitVisualState()
    }

    private fun commitPointerMove(hasMainDelta: Boolean, mainDx: Float, mainDy: Float) {
        val nowNanos = clockNanos()
        val rawDt = (nowNanos - lastMoveNanos) / 1_000_000_000.0
        lastMoveNanos = nowNanos
        val dtSec = if (rawDt in 0.002..0.045) rawDt.toFloat() else 0.00833f
        onPointerMoveImmediate(hasMainDelta, mainDx, mainDy, dtSec)
    }

    internal fun handlePointerUp(id: Int, rx: Float, ry: Float) {
        val d = density.coerceAtLeast(0.5f)
        val released = Pt(rx / d, ry / d, rx, ry)
        val prev = points.remove(id)
        if (prev != null && id == mainId && (state == State.MOVE || state == State.DRAG)) {
            val fdx = released.xDp - prev.xDp
            val fdy = released.yDp - prev.yDp
            if (abs(fdx) > 0.05f || abs(fdy) > 0.05f) {
                val nowNanos = clockNanos()
                val rawDt = (nowNanos - lastMoveNanos) / 1_000_000_000.0
                val dtSec = if (rawDt in 0.002..0.045) rawDt.toFloat() else 0.00833f
                emitMoveDelta(fdx, fdy, dtSec)
            }
        }
        onPointerUp(id, released, cancelled = false)
        emitVisualState()
    }

    internal fun handleCancel() {
        val cancelledFingers = max(maxFingersInGesture, points.size)
        val wasMultiFinger = cancelledFingers >= 3 || state == State.THREE_FINGER
        points.clear()
        releaseAll()
        if (wasMultiFinger) {
            onSystemGestureConflict(cancelledFingers.coerceAtLeast(3))
        }
    }

    fun releaseAll() {
        cancelLongPress()
        finishThreeFingerAppSwitch(cancel = true)
        cancelInertia(sendCancelFrame = inertiaActive)
        if (rafPosted) {
            Choreographer.getInstance().removeFrameCallback(frameCb)
            rafPosted = false
        }
        if (state == State.DRAG) {
            sendBinary(ProtocolV2.buttonFrame(ProtocolV2.BTN_LEFT, ProtocolV2.ACTION_UP, 0))
            onDragChanged(false)
        }
        threeFired = false
        maxFingersInGesture = 0
        if (state == State.TWO_FINGER) {
            cancelActiveTwoFinger()
        }
        points.clear()
        moveRemX = 0f
        moveRemY = 0f
        smoothedSpeedDpPerSec = 0f
        onMoveStop()
        scrollAccX = 0f
        scrollAccY = 0f
        pinchAccPermille = 0f
        tapDragCandidate = false
        state = State.IDLE
        emitVisualState()
    }

    private fun onPointerDown(pointerId: Int) {
        // Touching down ALWAYS stops active scroll inertia immediately (like a real MacBook trackpad!).
        if (inertiaActive) {
            cancelInertia(sendCancelFrame = true)
        }

        val count = points.size
        val now = nowSec()
        when (state) {
            State.IDLE -> {
                if (isAppSwitcherActive()) {
                    val pt = points[pointerId] ?: return
                    state = State.APP_SWITCHER
                    mainId = pointerId
                    mainAnchorX = pt.xDp
                    mainAnchorY = pt.yDp
                    downTimeSec = now
                    switcherAccX = 0f
                    switcherMoved = false
                    switcherMaxFingers = count
                    switcherTwoStartSec = now
                    switcherCentroidX = pt.xDp
                    switcherCentroidY = pt.yDp
                    switcherTotalMoveDp = 0f
                    if (count >= 4) {
                        state = State.FREEZE
                    } else if (count == 3) {
                        enterThreeFinger()
                    }
                    return
                }
                if (count > 3) return
                val pt = points[pointerId] ?: return
                state = State.PENDING
                mainId = pointerId
                mainAnchorX = pt.xDp
                mainAnchorY = pt.yDp
                downTimeSec = now
                moveRemX = 0f
                moveRemY = 0f
                smoothedSpeedDpPerSec = 0f

                // Detect double-tap window for both double-click and MacBook-style Tap-and-Drag.
                val withinWindow = (now - lastTapEndSec) <= MULTI_TAP_WINDOW_SEC &&
                    hypot((pt.xDp - lastTapX).toDouble(), (pt.yDp - lastTapY).toDouble()) <= MULTI_TAP_RADIUS_DP
                tapDragCandidate = withinWindow && options.tapToClick && options.tapAndDrag
                if (!withinWindow) {
                    tapStreak = 0
                }
                if (options.longPressDrag && !tapDragCandidate) {
                    scheduleLongPress()
                }
            }
            State.PENDING, State.MOVE -> {
                cancelLongPress()
                when {
                    count >= 4 -> {
                        onMoveStop()
                        tapDragCandidate = false
                        state = State.FREEZE
                    }
                    count == 3 -> enterThreeFinger()
                    count == 2 -> enterTwoFinger()
                }
            }
            State.TWO_FINGER -> {
                if (count >= 4) {
                    cancelActiveTwoFinger()
                    state = State.FREEZE
                } else if (count == 3) {
                    cancelActiveTwoFinger()
                    enterThreeFinger()
                } else if (
                    count == 2 &&
                    !twoScrollStarted &&
                    !twoPinchLocked &&
                    (twoIds.size < 2 || !points.containsKey(twoIds[0]) || !points.containsKey(twoIds[1]))
                ) {
                    enterTwoFinger()
                }
            }
            State.THREE_FINGER -> {
                if (count >= 4) {
                    finishThreeFingerAppSwitch(cancel = false)
                    state = State.FREEZE
                }
            }
            State.APP_SWITCHER -> {
                if (!isAppSwitcherActive()) {
                    state = if (count == 0) State.IDLE else State.FREEZE
                } else {
                    if (count > switcherMaxFingers) switcherMaxFingers = count
                    when {
                        count >= 4 -> state = State.FREEZE
                        count == 3 && !switcherMoved -> enterThreeFinger()
                        count == 2 -> {
                            switcherTwoStartSec = now
                            val vals = points.values
                            switcherCentroidX = vals.sumOf { it.xDp.toDouble() }.toFloat() / 2f
                            switcherCentroidY = vals.sumOf { it.yDp.toDouble() }.toFloat() / 2f
                        }
                    }
                }
            }
            else -> {}
        }
    }

    private fun onPointerMoveImmediate(hasMainDelta: Boolean, dxDp: Float, dyDp: Float, dtSec: Float) {
        when (state) {
            State.PENDING -> {
                val p = points[mainId] ?: return
                val dist = hypot((p.xDp - mainAnchorX).toDouble(), (p.yDp - mainAnchorY).toDouble()).toFloat()
                if (dist > DEAD_ZONE_DP) {
                    cancelLongPress()
                    smoothedSpeedDpPerSec = 0f
                    if (tapDragCandidate) {
                        // Second tap moved instead of lifting -> instant MacBook Tap-and-Drag!
                        tapDragCandidate = false
                        state = State.DRAG
                        sendBinary(ProtocolV2.buttonFrame(ProtocolV2.BTN_LEFT, ProtocolV2.ACTION_DOWN, 0))
                        onHaptic(HapticCue.DragStart)
                        onDragChanged(true)
                        onGestureHud("拖拽中")
                    } else {
                        state = State.MOVE
                    }
                    // Instantaneous breakout pickup: carry 50% of breakout travel so strokes feel snappy.
                    val bx = (p.xDp - mainAnchorX) * 0.5f
                    val by = (p.yDp - mainAnchorY) * 0.5f
                    val initDx = if (hasMainDelta && abs(dxDp) > abs(bx)) dxDp else bx
                    val initDy = if (hasMainDelta && abs(dyDp) > abs(by)) dyDp else by
                    emitMoveDelta(initDx, initDy, dtSec)
                }
                // CRITICAL: While still inside PENDING dead-zone, emit ZERO motion so taps never drift!
            }
            State.MOVE, State.DRAG -> {
                if (hasMainDelta) {
                    emitMoveDelta(dxDp, dyDp, dtSec)
                }
            }
            State.TWO_FINGER -> {
                updateTwoFinger()
                flushPendingTwoFinger()
            }
            State.THREE_FINGER -> updateThreeFinger(dtSec)
            State.APP_SWITCHER -> updateAppSwitcher(hasMainDelta, dxDp, dyDp)
            else -> {}
        }
    }

    private fun onPointerUp(pointerId: Int, released: Pt, cancelled: Boolean) {
        val now = nowSec()
        when (state) {
            State.PENDING -> {
                cancelLongPress()
                val dt = now - downTimeSec
                val target = if (pointerId == mainId) released else (points[mainId] ?: released)
                val moved = hypot((target.xDp - mainAnchorX).toDouble(), (target.yDp - mainAnchorY).toDouble()).toFloat()
                if (!cancelled && options.tapToClick && dt <= TAP_MAX_SEC && moved <= DEAD_ZONE_DP) {
                    val withinChain = (now - lastTapEndSec) <= MULTI_TAP_WINDOW_SEC &&
                        hypot((target.xDp - lastTapX).toDouble(), (target.yDp - lastTapY).toDouble()) <= MULTI_TAP_RADIUS_DP
                    tapStreak = if (withinChain) (tapStreak + 1).coerceAtMost(3) else 1
                    lastTapEndSec = now
                    lastTapX = target.xDp
                    lastTapY = target.yDp
                    // Send count=1 on first tap (zero delay!), count=2/3 handled natively by server clickState.
                    sendBinary(ProtocolV2.buttonFrame(ProtocolV2.BTN_LEFT, ProtocolV2.ACTION_CLICK, 0))
                    onHaptic(HapticCue.Tap)
                    onSingleClickCompleted()
                } else {
                    tapStreak = 0
                }
                tapDragCandidate = false
                state = if (points.isEmpty()) {
                    maxFingersInGesture = 0
                    State.IDLE
                } else {
                    State.FREEZE
                }
            }
            State.MOVE -> {
                if (points.isEmpty()) {
                    onMoveStop()
                    state = State.IDLE
                } else if (pointerId == mainId) {
                    // Hand off seamlessly to remaining finger if present.
                    val next = points.entries.first()
                    mainId = next.key
                }
            }
            State.DRAG -> {
                if (points.isEmpty()) {
                    onMoveStop()
                    sendBinary(ProtocolV2.buttonFrame(ProtocolV2.BTN_LEFT, ProtocolV2.ACTION_UP, 0))
                    onHaptic(HapticCue.DragEnd)
                    onDragChanged(false)
                    state = State.IDLE
                } else if (pointerId == mainId) {
                    mainId = points.keys.first()
                }
            }
            State.TWO_FINGER -> {
                val wasRightTap = !cancelled &&
                    !twoScrollStarted &&
                    !twoPinchLocked &&
                    (now - twoStartSec) <= TWO_TAP_MAX_SEC &&
                    twoTotalMoveDp <= TWO_TAP_DEAD_ZONE_DP

                if (points.isEmpty()) {
                    if (wasRightTap) {
                        sendBinary(ProtocolV2.scrollFrame(ScrollPhase.Cancelled, 0f, 0f))
                        sendBinary(ProtocolV2.buttonFrame(ProtocolV2.BTN_RIGHT, ProtocolV2.ACTION_CLICK, 1))
                        onHaptic(HapticCue.RightClick)
                        onSingleClickCompleted()
                    } else if (twoPinchLocked) {
                        sendBinary(ProtocolV2.pinchFrame(ScrollPhase.Ended, 0))
                    } else if (twoScrollStarted) {
                        sendBinary(ProtocolV2.scrollFrame(ScrollPhase.Ended, 0f, 0f))
                        if (!cancelled) startInertia()
                    } else {
                        sendBinary(ProtocolV2.scrollFrame(ScrollPhase.Cancelled, 0f, 0f))
                    }
                    state = State.IDLE
                } else {
                    // One of two fingers lifted; wait for quick second finger lift if it could still be a two-finger tap!
                    if (twoPinchLocked) {
                        sendBinary(ProtocolV2.pinchFrame(ScrollPhase.Ended, 0))
                        state = State.FREEZE
                    } else if (twoScrollStarted) {
                        sendBinary(ProtocolV2.scrollFrame(ScrollPhase.Ended, 0f, 0f))
                        if (!cancelled) startInertia()
                        state = State.FREEZE
                    }
                    // Otherwise stay in TWO_FINGER briefly until second finger lifts so two-finger right-click feels effortless!
                }
            }
            State.THREE_FINGER -> {
                if (threeAppSwitchActive) {
                    finishThreeFingerAppSwitch(cancel = cancelled)
                    state = if (points.isEmpty()) State.IDLE else State.FREEZE
                } else if (points.isEmpty()) {
                    val wasThreeTap = !cancelled &&
                        !threeFired &&
                        (now - threeStartSec) <= THREE_TAP_MAX_SEC &&
                        threeTotalMoveDp <= THREE_TAP_DEAD_ZONE_DP
                    if (wasThreeTap) {
                        when (options.threeFingerTapAction) {
                            ThreeFingerTapAction.LOOK_UP -> if (!isAppSwitcherActive()) {
                                onHaptic(HapticCue.Tap)
                                onThreeFingerLookUp()
                            }
                            ThreeFingerTapAction.MIDDLE_CLICK -> if (!isAppSwitcherActive()) {
                                sendBinary(ProtocolV2.buttonFrame(ProtocolV2.BTN_MIDDLE, ProtocolV2.ACTION_CLICK, 1))
                                onHaptic(HapticCue.MiddleClick)
                                onGestureHud("中键点击")
                                onSingleClickCompleted()
                            }
                            ThreeFingerTapAction.APP_SWITCHER -> {
                                onHaptic(HapticCue.ThreeFinger)
                                onThreeFingerOpenSwitcher()
                            }
                            ThreeFingerTapAction.OFF -> {}
                        }
                    }
                    state = State.IDLE
                } else if (threeFired) {
                    state = State.FREEZE
                }
            }
            State.APP_SWITCHER -> {
                if (!isAppSwitcherActive()) {
                    state = if (points.isEmpty()) State.IDLE else State.FREEZE
                } else if (points.isEmpty()) {
                    if (!cancelled && !switcherMoved) {
                        val target = if (pointerId == mainId) released else (points[mainId] ?: released)
                        if (switcherMaxFingers == 1) {
                            val dt = now - downTimeSec
                            val moved = hypot((target.xDp - mainAnchorX).toDouble(), (target.yDp - mainAnchorY).toDouble()).toFloat()
                            if (dt <= SWITCHER_TAP_MAX_SEC && moved <= SWITCHER_TAP_DEAD_ZONE_DP) {
                                onHaptic(HapticCue.Tap)
                                onAppSwitcherEnd(false)
                            }
                        } else if (switcherMaxFingers == 2) {
                            val dt = now - switcherTwoStartSec
                            if (dt <= TWO_TAP_MAX_SEC && switcherTotalMoveDp <= SWITCHER_TAP_DEAD_ZONE_DP) {
                                onHaptic(HapticCue.RightClick)
                                onAppSwitcherEnd(true)
                            }
                        }
                    }
                    state = State.IDLE
                } else if (pointerId == mainId) {
                    mainId = points.keys.first()
                }
            }
            State.FREEZE -> {
                if (points.isEmpty()) state = State.IDLE
            }
            State.IDLE -> {}
        }
        if (points.isEmpty()) {
            maxFingersInGesture = 0
        }
    }

    private fun enterTwoFinger() {
        onMoveStop()
        state = State.TWO_FINGER
        tapDragCandidate = false
        smoothedSpeedDpPerSec = 0f
        scrollAccX = 0f
        scrollAccY = 0f
        scrollRemX = 0f
        scrollRemY = 0f
        pinchAccPermille = 0f
        twoScrollStarted = false
        twoPinchLocked = false
        twoTotalMoveDp = 0f

        val entries = points.entries.take(2)
        twoIds = intArrayOf(entries[0].key, entries[1].key)
        val a = entries[0].value
        val b = entries[1].value
        twoStartAX = a.xDp
        twoStartAY = a.yDp
        twoStartBX = b.xDp
        twoStartBY = b.yDp
        twoCenterX = (a.xDp + b.xDp) * 0.5f
        twoCenterY = (a.yDp + b.yDp) * 0.5f
        twoDistPrev = hypot((a.xDp - b.xDp).toDouble(), (a.yDp - b.yDp).toDouble()).toFloat()
        twoStartSec = nowSec()
        velocitySamples.clear()
        velocitySamples.addLast(VelocitySample(twoStartSec, twoCenterX, twoCenterY))
        sendBinary(ProtocolV2.scrollFrame(ScrollPhase.MayBegin, 0f, 0f))
    }

    private fun cancelActiveTwoFinger() {
        if (twoPinchLocked) {
            sendBinary(ProtocolV2.pinchFrame(ScrollPhase.Cancelled, 0))
        } else {
            sendBinary(ProtocolV2.scrollFrame(ScrollPhase.Cancelled, 0f, 0f))
        }
    }

    private fun updateTwoFinger() {
        if (twoIds.size < 2) return
        val a = points[twoIds[0]] ?: return
        val b = points[twoIds[1]] ?: return
        val cx = (a.xDp + b.xDp) * 0.5f
        val cy = (a.yDp + b.yDp) * 0.5f
        val dist = hypot((a.xDp - b.xDp).toDouble(), (a.yDp - b.yDp).toDouble()).toFloat()
        val dx = cx - twoCenterX
        val dy = cy - twoCenterY
        val stepMove = hypot(dx.toDouble(), dy.toDouble()).toFloat()
        twoTotalMoveDp += stepMove

        // Decide mutual-exclusion between Scroll and Pinch once movement crosses threshold.
        if (!twoPinchLocked && !twoScrollStarted) {
            when (
                GestureMath.classifyTwoFinger(
                    startAX = twoStartAX,
                    startAY = twoStartAY,
                    startBX = twoStartBX,
                    startBY = twoStartBY,
                    curAX = a.xDp,
                    curAY = a.yDp,
                    curBX = b.xDp,
                    curBY = b.yDp,
                    pinchEnabled = options.pinchToZoom,
                )
            ) {
                TwoFingerIntent.Pinch -> {
                    twoPinchLocked = true
                    sendBinary(ProtocolV2.scrollFrame(ScrollPhase.Cancelled, 0f, 0f))
                    sendBinary(ProtocolV2.pinchFrame(ScrollPhase.Began, 0))
                    onHaptic(HapticCue.Pinch)
                    onGestureHud("双指缩放")
                }
                TwoFingerIntent.Scroll -> {
                    twoScrollStarted = true
                    sendBinary(ProtocolV2.scrollFrame(ScrollPhase.Began, 0f, 0f))
                }
                TwoFingerIntent.Undecided -> {}
            }
        }

        if (twoPinchLocked) {
            pinchAccPermille += GestureMath.pinchDeltaPermille(twoDistPrev, dist)
        } else if (twoScrollStarted) {
            val (bx, by) = GestureMath.applyScrollAxisBias(dx, dy)
            scrollAccX += bx
            scrollAccY += by
        }

        twoCenterX = cx
        twoCenterY = cy
        twoDistPrev = dist

        val now = nowSec()
        velocitySamples.addLast(VelocitySample(now, cx, cy))
        while (velocitySamples.size > 2 && (now - velocitySamples.first().tSec) > 0.09) {
            velocitySamples.removeFirst()
        }
    }

    private fun enterThreeFinger() {
        onMoveStop()
        state = State.THREE_FINGER
        threeFired = false
        threeAppSwitchActive = false
        threeAppSwitchAccX = 0f
        threeTotalMoveDp = 0f
        threeStartSec = nowSec()
        val list = points.values
        threeAnchorX = list.sumOf { it.xDp.toDouble() }.toFloat() / list.size
        threeAnchorY = list.sumOf { it.yDp.toDouble() }.toFloat() / list.size
        threePrevX = threeAnchorX
        threePrevY = threeAnchorY
    }

    private fun updateThreeFinger(dtSec: Float) {
        if (points.size != 3) return
        val list = points.values
        val cx = list.sumOf { it.xDp.toDouble() }.toFloat() / 3f
        val cy = list.sumOf { it.yDp.toDouble() }.toFloat() / 3f
        val stepDx = cx - threePrevX
        val stepDy = cy - threePrevY
        threePrevX = cx
        threePrevY = cy
        threeTotalMoveDp += hypot(stepDx.toDouble(), stepDy.toDouble()).toFloat()

        if (threeAppSwitchActive) {
            threeAppSwitchAccX += stepDx
            while (threeAppSwitchAccX >= THREE_APP_SWITCH_STEP_DP) {
                threeAppSwitchAccX -= THREE_APP_SWITCH_STEP_DP
                onHaptic(HapticCue.Tap)
                onThreeFingerAppSwitchStep(true)
            }
            while (threeAppSwitchAccX <= -THREE_APP_SWITCH_STEP_DP) {
                threeAppSwitchAccX += THREE_APP_SWITCH_STEP_DP
                onHaptic(HapticCue.Tap)
                onThreeFingerAppSwitchStep(false)
            }
            return
        }

        if (threeFired) return
        val dx = cx - threeAnchorX
        val dy = cy - threeAnchorY
        val dir = GestureMath.classifySwipeDirection(dx, dy, THREE_FINGER_THRESH_DP) ?: return
        threeFired = true
        if (shouldThreeFingerOpenSwitcher?.invoke(dir) == true) {
            onHaptic(HapticCue.ThreeFinger)
            onThreeFingerOpenSwitcher()
            return
        }
        val appSwitchForward = if (dir == ProtocolV2.DIR_LEFT || dir == ProtocolV2.DIR_RIGHT) {
            shouldThreeFingerAppSwitch?.invoke(dir)
        } else {
            null
        }
        if (appSwitchForward != null) {
            threeAppSwitchActive = true
            threeAppSwitchAccX = 0f
            onHaptic(HapticCue.ThreeFinger)
            onThreeFingerAppSwitchStart(appSwitchForward)
            onGestureHud("切换应用")
            return
        }
        if (isAppSwitcherActive()) {
            onAppSwitcherEnd(true)
        }
        sendBinary(ProtocolV2.gestureFrame(3, dir))
        onHaptic(HapticCue.ThreeFinger)
        val swipeHook = onThreeFingerSwipe
        if (swipeHook != null) {
            swipeHook.invoke(dir)
        } else {
            val label = when (dir) {
                ProtocolV2.DIR_RIGHT -> "三指右滑"
                ProtocolV2.DIR_LEFT -> "三指左滑"
                ProtocolV2.DIR_UP -> "三指上滑"
                else -> "三指下滑"
            }
            onGestureHud(label)
        }
    }

    private fun finishThreeFingerAppSwitch(cancel: Boolean) {
        if (!threeAppSwitchActive) return
        threeAppSwitchActive = false
        threeAppSwitchAccX = 0f
        onThreeFingerAppSwitchEnd(cancel)
    }

    private fun updateAppSwitcher(hasMainDelta: Boolean, dxDp: Float, dyDp: Float) {
        if (!isAppSwitcherActive()) {
            state = if (points.isEmpty()) State.IDLE else State.FREEZE
            return
        }
        if (points.size == 1 && hasMainDelta) {
            val p = points[mainId] ?: return
            val dist = hypot((p.xDp - mainAnchorX).toDouble(), (p.yDp - mainAnchorY).toDouble()).toFloat()
            if (dist > SWITCHER_TAP_DEAD_ZONE_DP) {
                switcherMoved = true
            }
            switcherTotalMoveDp += hypot(dxDp.toDouble(), dyDp.toDouble()).toFloat()
            switcherAccX += dxDp
            while (switcherAccX >= THREE_APP_SWITCH_STEP_DP) {
                switcherAccX -= THREE_APP_SWITCH_STEP_DP
                switcherMoved = true
                onHaptic(HapticCue.Tap)
                onAppSwitcherStep(true)
            }
            while (switcherAccX <= -THREE_APP_SWITCH_STEP_DP) {
                switcherAccX += THREE_APP_SWITCH_STEP_DP
                switcherMoved = true
                onHaptic(HapticCue.Tap)
                onAppSwitcherStep(false)
            }
        } else if (points.size == 2) {
            val vals = points.values
            val cx = vals.sumOf { it.xDp.toDouble() }.toFloat() / 2f
            val cy = vals.sumOf { it.yDp.toDouble() }.toFloat() / 2f
            switcherTotalMoveDp += hypot((cx - switcherCentroidX).toDouble(), (cy - switcherCentroidY).toDouble()).toFloat()
            switcherCentroidX = cx
            switcherCentroidY = cy
            if (switcherTotalMoveDp > SWITCHER_TAP_DEAD_ZONE_DP) {
                switcherMoved = true
            }
        }
    }

    private fun scheduleLongPress() {
        cancelLongPress()
        val r = Runnable {
            if (state == State.PENDING && points.size == 1) {
                state = State.DRAG
                sendBinary(ProtocolV2.buttonFrame(ProtocolV2.BTN_LEFT, ProtocolV2.ACTION_DOWN, 0))
                onHaptic(HapticCue.DragStart)
                onDragChanged(true)
                onGestureHud("拖拽中")
                emitVisualState()
            }
        }
        longPressToken = r
        scheduleTimer(r, options.longPressMs)
    }

    private fun cancelLongPress() {
        longPressToken?.let { removeTimer(it) }
        longPressToken = null
    }

    // ---- Choreographer 120Hz loop (used exclusively for smooth scroll inertia) ----

    private fun ensureFrameLoop() {
        if (rafPosted || !inertiaActive) return
        rafPosted = true
        Choreographer.getInstance().postFrameCallback(frameCb)
    }

    private val frameCb: Choreographer.FrameCallback = Choreographer.FrameCallback { frameTimeNanos ->
        rafPosted = false
        if (inertiaActive) {
            stepInertia(frameTimeNanos)
        }
        if (inertiaActive) {
            rafPosted = true
            Choreographer.getInstance().postFrameCallback(frameCb)
        }
    }

    private fun emitMoveDelta(dxDp: Float, dyDp: Float, dtSec: Float) {
        if (dxDp == 0f && dyDp == 0f) return
        val dist = hypot(dxDp.toDouble(), dyDp.toDouble()).toFloat()
        val instSpeed = dist / dtSec
        // Fast asymmetric smoothing: ramps up immediately on flicks, gently damps micro-jitter.
        smoothedSpeedDpPerSec = when {
            smoothedSpeedDpPerSec <= 0f -> instSpeed
            instSpeed > smoothedSpeedDpPerSec -> smoothedSpeedDpPerSec * 0.28f + instSpeed * 0.72f
            else -> smoothedSpeedDpPerSec * 0.45f + instSpeed * 0.55f
        }
        val gain = GestureMath.accelerationGain(smoothedSpeedDpPerSec, options.sensitivity, options.acceleration)
        val scaledX = dxDp * gain + moveRemX
        val scaledY = dyDp * gain + moveRemY

        val qx = ProtocolV2.toQ4(scaledX)
        val qy = ProtocolV2.toQ4(scaledY)
        if (qx.toInt() != 0 || qy.toInt() != 0) {
            val fast = sendMoveQ4
            if (fast != null) {
                fast.invoke(qx.toInt(), qy.toInt())
            } else {
                sendBinary(ProtocolV2.moveFrameQ4(qx.toInt(), qy.toInt()))
            }
            moveRemX = scaledX - (qx / ProtocolV2.Q4_SCALE)
            moveRemY = scaledY - (qy / ProtocolV2.Q4_SCALE)
        } else {
            moveRemX = scaledX
            moveRemY = scaledY
        }
    }

    private fun flushPendingTwoFinger() {
        if (twoPinchLocked) {
            val pInt = pinchAccPermille.toInt()
            if (pInt != 0) {
                sendBinary(ProtocolV2.pinchFrame(ScrollPhase.Changed, pInt))
                pinchAccPermille -= pInt
            }
        } else if (twoScrollStarted) {
            if (scrollAccX == 0f && scrollAccY == 0f) return
            val scale = options.scrollSpeed * SCROLL_BASE_GAIN
            val sx = scrollAccX * scale + scrollRemX
            val sy = scrollAccY * scale + scrollRemY
            scrollAccX = 0f
            scrollAccY = 0f

            val qx = ProtocolV2.toQ4(sx)
            val qy = ProtocolV2.toQ4(sy)
            if (qx.toInt() != 0 || qy.toInt() != 0) {
                sendBinary(
                    ProtocolV2.scrollFrame(
                        ScrollPhase.Changed,
                        qx / ProtocolV2.Q4_SCALE,
                        qy / ProtocolV2.Q4_SCALE,
                    ),
                )
                scrollRemX = sx - (qx / ProtocolV2.Q4_SCALE)
                scrollRemY = sy - (qy / ProtocolV2.Q4_SCALE)
            } else {
                scrollRemX = sx
                scrollRemY = sy
            }
        }
    }

    // ---- Smooth inertial scroll with real Momentum phases ----

    private fun startInertia() {
        if (velocitySamples.size < 2) return
        val first = velocitySamples.first()
        val last = velocitySamples.last()
        val dtSec = (last.tSec - first.tSec).toFloat()
        if (dtSec < 0.006f) return

        val scale = options.scrollSpeed * SCROLL_BASE_GAIN
        val rawVx = ((last.xDp - first.xDp) / dtSec) * scale
        val rawVy = ((last.yDp - first.yDp) / dtSec) * scale
        val (vx, vy) = GestureMath.applyScrollAxisBias(rawVx, rawVy)
        if (hypot(vx.toDouble(), vy.toDouble()) < INERTIA_MIN_START_DP_PER_SEC) return

        inertiaVx = vx
        inertiaVy = vy
        inertiaRemX = 0f
        inertiaRemY = 0f
        inertiaActive = true
        inertiaLastNanos = clockNanos()
        sendBinary(ProtocolV2.scrollFrame(ScrollPhase.MomentumBegin, 0f, 0f))
        ensureFrameLoop()
    }

    private fun stepInertia(frameTimeNanos: Long) {
        val dtSec = ((frameTimeNanos - inertiaLastNanos) / 1_000_000_000.0)
            .coerceIn(0.001, 0.05)
            .toFloat()
        inertiaLastNanos = frameTimeNanos

        val dx = inertiaVx * dtSec + inertiaRemX
        val dy = inertiaVy * dtSec + inertiaRemY
        val qx = ProtocolV2.toQ4(dx)
        val qy = ProtocolV2.toQ4(dy)
        if (qx.toInt() != 0 || qy.toInt() != 0) {
            sendBinary(
                ProtocolV2.scrollFrame(
                    ScrollPhase.MomentumChanged,
                    qx / ProtocolV2.Q4_SCALE,
                    qy / ProtocolV2.Q4_SCALE,
                ),
            )
            inertiaRemX = dx - (qx / ProtocolV2.Q4_SCALE)
            inertiaRemY = dy - (qy / ProtocolV2.Q4_SCALE)
        } else {
            inertiaRemX = dx
            inertiaRemY = dy
        }

        // Frame-rate-independent exponential decay (~0.945 per 60Hz frame, glides naturally to zero).
        val decay = INERTIA_DECAY_60HZ.pow(dtSec * 60f)
        inertiaVx *= decay
        inertiaVy *= decay

        if (hypot(inertiaVx.toDouble(), inertiaVy.toDouble()) < INERTIA_STOP_DP_PER_SEC) {
            inertiaActive = false
            sendBinary(ProtocolV2.scrollFrame(ScrollPhase.MomentumEnd, 0f, 0f))
        }
    }

    private fun cancelInertia(sendCancelFrame: Boolean) {
        if (!inertiaActive) return
        inertiaActive = false
        inertiaVx = 0f
        inertiaVy = 0f
        if (sendCancelFrame) {
            sendBinary(ProtocolV2.scrollFrame(ScrollPhase.Cancelled, 0f, 0f))
        }
    }

    private fun emitVisualState() {
        val hook = onVisualFrame ?: return
        var n = 0
        for (pt in points.values) {
            if (n >= visXs.size) break
            visXs[n] = pt.rawX
            visYs[n] = pt.rawY
            n++
        }
        hook.invoke(
            n,
            visXs,
            visYs,
            state == State.DRAG,
        )
    }

    companion object {
        private const val DEAD_ZONE_DP = 3.2f
        private const val TAP_MAX_SEC = 0.21
        private const val TWO_TAP_MAX_SEC = 0.23
        private const val TWO_TAP_DEAD_ZONE_DP = 9f
        private const val THREE_TAP_MAX_SEC = 0.26
        private const val THREE_TAP_DEAD_ZONE_DP = 10f
        private const val MULTI_TAP_WINDOW_SEC = 0.27
        private const val MULTI_TAP_RADIUS_DP = 18.0
        private const val THREE_FINGER_THRESH_DP = 34f
        internal const val THREE_APP_SWITCH_STEP_DP = 38f
        private const val SWITCHER_TAP_MAX_SEC = 0.35
        private const val SWITCHER_TAP_DEAD_ZONE_DP = 10f
        private const val SCROLL_BASE_GAIN = 1.65f
        private const val INERTIA_DECAY_60HZ = 0.942f
        private const val INERTIA_MIN_START_DP_PER_SEC = 85.0
        private const val INERTIA_STOP_DP_PER_SEC = 18.0
    }
}
