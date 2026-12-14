package io.palm.android.ui

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RadialGradient
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Shader
import android.os.Build
import android.view.MotionEvent
import android.view.View
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import io.palm.android.core.GestureEngine
import io.palm.android.core.ProtocolV2
import io.palm.android.ui.theme.LocalPalmPalette
import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.roundToInt

/**
 * Ultra-low-latency raw MotionEvent touchpad surface with cached matte micro-grid
 * and zero-allocation 120Hz fingertip aura rendering (never recomposes Compose on move).
 */
@Composable
fun TouchpadSurface(
    engine: GestureEngine,
    isDragging: Boolean,
    modifier: Modifier = Modifier,
    cornerRadius: Dp = 22.dp,
) {
    val p = LocalPalmPalette.current
    val shape = RoundedCornerShape(cornerRadius)
    val borderColor = if (isDragging) p.accent else p.hairline
    val borderWidth = if (isDragging) 1.75.dp else 1.dp
    val dotArgb = p.trackpadDot.toArgb()
    val accentArgb = p.accent.toArgb()

    Box(
        modifier = modifier
            .clip(shape)
            .background(p.trackpad)
            .border(borderWidth, borderColor, shape),
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                RawTouchpadView(ctx).apply {
                    bindEngine(engine)
                    updateStyle(dotColor = dotArgb, accentColor = accentArgb)
                }
            },
            update = { view ->
                view.bindEngine(engine)
                view.updateStyle(dotColor = dotArgb, accentColor = accentArgb)
            },
        )
    }
}

private class RawTouchpadView(context: Context) : View(context) {
    private var boundEngine: GestureEngine? = null

    private var fingerCount = 0
    private val fingerX = FloatArray(5)
    private val fingerY = FloatArray(5)
    private var fingerDragging = false

    private var dotColorArgb: Int = 0
    private var accentColorArgb: Int = 0
    private var dotBitmap: Bitmap? = null
    private val dotPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val normalAuraPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val dragAuraPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val density = context.resources.displayMetrics.density
    private val normalGlowRadius = 38f * density
    private val dragGlowRadius = 52f * density

    private val visualHook: (Int, FloatArray, FloatArray, Boolean) -> Unit = { count, xs, ys, dragging ->
        val n = count.coerceAtMost(fingerX.size)
        fingerCount = n
        for (i in 0 until n) {
            fingerX[i] = xs[i]
            fingerY[i] = ys[i]
        }
        fingerDragging = dragging
        postInvalidateOnAnimation()
    }

    fun bindEngine(engine: GestureEngine) {
        if (boundEngine === engine) return
        boundEngine?.let { prev ->
            if (prev.onVisualFrame === visualHook) prev.onVisualFrame = null
        }
        boundEngine = engine
        engine.onVisualFrame = visualHook
    }

    fun updateStyle(dotColor: Int, accentColor: Int) {
        var changed = false
        if (dotColorArgb != dotColor) {
            dotColorArgb = dotColor
            dotPaint.color = dotColor
            rebuildDotBitmap(width, height)
            changed = true
        }
        if (accentColorArgb != accentColor) {
            accentColorArgb = accentColor
            rebuildAuraShaders(accentColor)
            changed = true
        }
        if (changed) invalidate()
    }

    private fun rebuildAuraShaders(accent: Int) {
        val edge = accent and 0x00FFFFFF
        normalAuraPaint.shader = RadialGradient(
            0f, 0f, normalGlowRadius,
            (0x26 shl 24) or edge,
            edge,
            Shader.TileMode.CLAMP,
        )
        dragAuraPaint.shader = RadialGradient(
            0f, 0f, dragGlowRadius,
            (0x44 shl 24) or edge,
            edge,
            Shader.TileMode.CLAMP,
        )
    }

    private fun rebuildDotBitmap(w: Int, h: Int) {
        dotBitmap?.recycle()
        dotBitmap = null
        if (w <= 0 || h <= 0) return
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        val step = 24f * density
        val radius = 1.05f * density
        var y = step
        while (y < h - step * 0.5f) {
            var x = step
            while (x < w - step * 0.5f) {
                c.drawCircle(x, y, radius, dotPaint)
                x += step
            }
            y += step
        }
        dotBitmap = bmp
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        rebuildDotBitmap(w, h)
        updateSystemGestureExclusion(w, h)
    }

    /**
     * Exclude a centered 200dp vertical band along left & right touchpad edges (Android API 29+ max budget)
     * so strokes near the screen border don't accidentally trigger Android's edge Back gesture.
     */
    private fun updateSystemGestureExclusion(w: Int, h: Int) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q || w <= 0 || h <= 0) return
        val edgeW = (28f * density).roundToInt().coerceAtMost(w / 4)
        val bandH = (200f * density).roundToInt().coerceAtMost(h)
        val top = ((h - bandH) / 2).coerceAtLeast(0)
        val bottom = (top + bandH).coerceAtMost(h)
        systemGestureExclusionRects = listOf(
            Rect(0, top, edgeW, bottom),
            Rect((w - edgeW).coerceAtLeast(0), top, w, bottom),
        )
    }

    override fun onDetachedFromWindow() {
        boundEngine?.let { prev ->
            if (prev.onVisualFrame === visualHook) prev.onVisualFrame = null
        }
        dotBitmap?.recycle()
        dotBitmap = null
        super.onDetachedFromWindow()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN || event.actionMasked == MotionEvent.ACTION_POINTER_DOWN) {
            parent?.requestDisallowInterceptTouchEvent(true)
        }
        val eng = boundEngine ?: return false
        eng.density = density
        return eng.onTouchEvent(event)
    }

    override fun onDraw(canvas: Canvas) {
        dotBitmap?.let { canvas.drawBitmap(it, 0f, 0f, null) }
        if (fingerCount <= 0) return

        val paint = if (fingerDragging) dragAuraPaint else normalAuraPaint
        val radius = if (fingerDragging) dragGlowRadius else normalGlowRadius
        for (i in 0 until fingerCount) {
            canvas.save()
            canvas.translate(fingerX[i], fingerY[i])
            canvas.drawCircle(0f, 0f, radius, paint)
            canvas.restore()
        }
    }
}

/**
 * Optional compact 48dp hardware-style segmented click bar supporting true multi-touch
 * (hold Left with one thumb while dragging on the touchpad with the other).
 *
 * Automatically hides the Middle segment when `AntiConflictGestureBar` is already visible
 * so the screen never displays duplicate Middle buttons.
 */
@Composable
fun CompactClickBar(
    showMiddle: Boolean = true,
    onButton: (btn: Byte, down: Boolean) -> Unit,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
) {
    val p = LocalPalmPalette.current
    val shape = RoundedCornerShape(if (compact) 12.dp else 16.dp)

    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(if (compact) 46.dp else 48.dp)
            .clip(shape)
            .background(p.surface)
            .border(1.dp, p.hairline, shape),
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                RawClickBarView(ctx).apply {
                    this.onButton = onButton
                    updateStyle(
                        showMiddle = showMiddle,
                        divider = p.hairline.toArgb(),
                        highlight = p.accentSoft.toArgb(),
                        label = p.textSecondary.toArgb(),
                    )
                }
            },
            update = { view ->
                view.onButton = onButton
                view.updateStyle(
                    showMiddle = showMiddle,
                    divider = p.hairline.toArgb(),
                    highlight = p.accentSoft.toArgb(),
                    label = p.textSecondary.toArgb(),
                )
            },
        )
    }
}

private class RawClickBarView(context: Context) : View(context) {
    var onButton: ((Byte, Boolean) -> Unit)? = null

    private var showMiddle = true
    private val activePointers = LinkedHashMap<Int, Byte>()
    private val density = context.resources.displayMetrics.density
    private val dividerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { strokeWidth = 1f * density }
    private val highlightPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val labelPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 13f * density
        textAlign = Paint.Align.CENTER
    }

    fun updateStyle(showMiddle: Boolean, divider: Int, highlight: Int, label: Int) {
        this.showMiddle = showMiddle
        dividerPaint.color = divider
        highlightPaint.color = highlight
        labelPaint.color = label
        invalidate()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                parent?.requestDisallowInterceptTouchEvent(true)
                val idx = e.actionIndex
                val id = e.getPointerId(idx)
                val x = e.getX(idx)
                val btn = if (showMiddle) {
                    val leftEnd = width * 0.40f
                    val midEnd = width * 0.60f
                    when {
                        x < leftEnd -> ProtocolV2.BTN_LEFT
                        x < midEnd -> ProtocolV2.BTN_MIDDLE
                        else -> ProtocolV2.BTN_RIGHT
                    }
                } else {
                    if (x < width * 0.5f) ProtocolV2.BTN_LEFT else ProtocolV2.BTN_RIGHT
                }
                val wasHeld = activePointers.values.contains(btn)
                activePointers[id] = btn
                if (!wasHeld) onButton?.invoke(btn, true)
                invalidate()
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val idx = e.actionIndex
                val id = e.getPointerId(idx)
                val btn = activePointers.remove(id)
                if (btn != null && !activePointers.values.contains(btn)) {
                    onButton?.invoke(btn, false)
                }
                invalidate()
            }
            MotionEvent.ACTION_CANCEL -> {
                val held = activePointers.values.toSet()
                activePointers.clear()
                held.forEach { onButton?.invoke(it, false) }
                invalidate()
            }
        }
        return true
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val textY = height / 2f - (labelPaint.descent() + labelPaint.ascent()) / 2f
        if (showMiddle) {
            val leftEnd = width * 0.40f
            val midEnd = width * 0.60f
            if (activePointers.values.contains(ProtocolV2.BTN_LEFT)) {
                canvas.drawRect(0f, 0f, leftEnd, height.toFloat(), highlightPaint)
            }
            if (activePointers.values.contains(ProtocolV2.BTN_MIDDLE)) {
                canvas.drawRect(leftEnd, 0f, midEnd, height.toFloat(), highlightPaint)
            }
            if (activePointers.values.contains(ProtocolV2.BTN_RIGHT)) {
                canvas.drawRect(midEnd, 0f, width.toFloat(), height.toFloat(), highlightPaint)
            }
            canvas.drawLine(leftEnd, 10f * density, leftEnd, height - 10f * density, dividerPaint)
            canvas.drawLine(midEnd, 10f * density, midEnd, height - 10f * density, dividerPaint)
            canvas.drawText("左键", leftEnd * 0.5f, textY, labelPaint)
            canvas.drawText("中键", (leftEnd + midEnd) * 0.5f, textY, labelPaint)
            canvas.drawText("右键", (midEnd + width) * 0.5f, textY, labelPaint)
        } else {
            val half = width * 0.5f
            if (activePointers.values.contains(ProtocolV2.BTN_LEFT)) {
                canvas.drawRect(0f, 0f, half, height.toFloat(), highlightPaint)
            }
            if (activePointers.values.contains(ProtocolV2.BTN_RIGHT)) {
                canvas.drawRect(half, 0f, width.toFloat(), height.toFloat(), highlightPaint)
            }
            canvas.drawLine(half, 10f * density, half, height - 10f * density, dividerPaint)
            canvas.drawText("左键", half * 0.5f, textY, labelPaint)
            canvas.drawText("右键", half * 1.5f, textY, labelPaint)
        }
    }
}

/**
 * Zero-conflict single-finger gesture bar designed for Android ROMs (ColorOS/Realme UI, MIUI/HyperOS,
 * OriginOS, HarmonyOS) whose system-level 3-finger screenshot / split-screen interceptors steal multi-touch.
 *
 * Layout (single sleek 40dp strip directly beneath the touchpad):
 * - Left  (22%): Drag button — hold with thumb to drag with another finger, or quick-tap to toggle 1-handed Drag Lock
 * - Center(56%): Single-finger 4-way Desktop Gesture Rail (swipe L/R/U/D for spaces & Mission Control; tap for ⌘Tab switcher)
 * - Right (22%): Middle button — tap for middle-click, hold for middle-button pan/drag
 */
@Composable
fun AntiConflictGestureBar(
    dragLocked: Boolean,
    lastTouchpadMoveMs: () -> Long,
    onDragHoldDown: () -> Unit,
    onDragHoldUp: () -> Unit,
    onDragLockToggle: (Boolean) -> Unit,
    onGestureSwipe: (dir: Byte) -> Unit,
    onRailTap: () -> Unit,
    onMiddleButton: (down: Boolean) -> Unit,
    modifier: Modifier = Modifier,
    compact: Boolean = false,
    showLeftRightButtons: Boolean = false,
    onLeftRightButton: ((btn: Byte, down: Boolean) -> Unit)? = null,
) {
    val p = LocalPalmPalette.current
    val shape = RoundedCornerShape(if (compact) 12.dp else 15.dp)
    val borderColor = if (dragLocked) p.accent.copy(alpha = 0.65f) else p.hairline

    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(if (compact) 34.dp else 40.dp)
            .clip(shape)
            .background(p.surface)
            .border(1.dp, borderColor, shape),
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                RawGestureBarView(ctx).apply {
                    this.lastTouchpadMoveMs = lastTouchpadMoveMs
                    this.onDragHoldDown = onDragHoldDown
                    this.onDragHoldUp = onDragHoldUp
                    this.onDragLockToggle = onDragLockToggle
                    this.onGestureSwipe = onGestureSwipe
                    this.onRailTap = onRailTap
                    this.onMiddleButton = onMiddleButton
                    this.onLeftRightButton = onLeftRightButton
                    updateState(
                        dragLocked = dragLocked,
                        compact = compact,
                        showLeftRightButtons = showLeftRightButtons,
                        divider = p.hairline.toArgb(),
                        highlight = p.accentSoft.toArgb(),
                        accent = p.accent.toArgb(),
                        label = p.textSecondary.toArgb(),
                        muted = p.textMuted.toArgb(),
                    )
                }
            },
            update = { view ->
                view.lastTouchpadMoveMs = lastTouchpadMoveMs
                view.onDragHoldDown = onDragHoldDown
                view.onDragHoldUp = onDragHoldUp
                view.onDragLockToggle = onDragLockToggle
                view.onGestureSwipe = onGestureSwipe
                view.onRailTap = onRailTap
                view.onMiddleButton = onMiddleButton
                view.onLeftRightButton = onLeftRightButton
                view.updateState(
                    dragLocked = dragLocked,
                    compact = compact,
                    showLeftRightButtons = showLeftRightButtons,
                    divider = p.hairline.toArgb(),
                    highlight = p.accentSoft.toArgb(),
                    accent = p.accent.toArgb(),
                    label = p.textSecondary.toArgb(),
                    muted = p.textMuted.toArgb(),
                )
            },
        )
    }
}

private class RawGestureBarView(context: Context) : View(context) {
    var lastTouchpadMoveMs: (() -> Long)? = null
    var onDragHoldDown: (() -> Unit)? = null
    var onDragHoldUp: (() -> Unit)? = null
    var onDragLockToggle: ((Boolean) -> Unit)? = null
    var onGestureSwipe: ((Byte) -> Unit)? = null
    var onRailTap: (() -> Unit)? = null
    var onMiddleButton: ((Boolean) -> Unit)? = null
    var onLeftRightButton: ((Byte, Boolean) -> Unit)? = null

    private var dragLocked = false
    private var compact = false
    private var showLeftRightButtons = false
    private var leftBtnPointerId = -1
    private var rightBtnPointerId = -1
    private var dragPointerId = -1
    private var dragDownWallMs = 0L
    private var dragUnlockPending = false

    private var railPointerId = -1
    private var railStartX = 0f
    private var railStartY = 0f
    private var railDownMs = 0L
    private var railFired = false
    private var railFeedbackDir: Byte? = null

    private var midPointerId = -1

    private val density = context.resources.displayMetrics.density
    private val dividerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { strokeWidth = 1f * density }
    private val highlightPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val accentPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val pillPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val labelPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 12.5f * density
        textAlign = Paint.Align.CENTER
    }
    private val hintPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 11.5f * density
        textAlign = Paint.Align.CENTER
    }
    private val pillRect = RectF()

    fun updateState(
        dragLocked: Boolean,
        compact: Boolean,
        showLeftRightButtons: Boolean,
        divider: Int,
        highlight: Int,
        accent: Int,
        label: Int,
        muted: Int,
    ) {
        this.dragLocked = dragLocked
        this.compact = compact
        this.showLeftRightButtons = showLeftRightButtons
        labelPaint.textSize = (if (compact) 11.5f else 12.5f) * density
        hintPaint.textSize = (if (compact) 11f else 11.5f) * density
        dividerPaint.color = divider
        highlightPaint.color = highlight
        accentPaint.color = accent
        pillPaint.color = muted
        labelPaint.color = label
        hintPaint.color = muted
        invalidate()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        val w = width.toFloat()
        val leftBtnEnd = if (showLeftRightButtons) w * 0.16f else 0f
        val dragEnd = if (showLeftRightButtons) w * 0.29f else w * 0.22f
        val railEnd = if (showLeftRightButtons) w * 0.71f else w * 0.78f
        val midEnd = if (showLeftRightButtons) w * 0.84f else w

        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                parent?.requestDisallowInterceptTouchEvent(true)
                val idx = e.actionIndex
                val id = e.getPointerId(idx)
                val x = e.getX(idx)
                val y = e.getY(idx)
                val nowMs = System.currentTimeMillis()
                when {
                    showLeftRightButtons && x < leftBtnEnd -> {
                        if (leftBtnPointerId == -1) {
                            leftBtnPointerId = id
                            onLeftRightButton?.invoke(ProtocolV2.BTN_LEFT, true)
                        }
                    }
                    x < dragEnd -> {
                        if (dragPointerId == -1) {
                            dragPointerId = id
                            dragDownWallMs = nowMs
                            if (dragLocked) {
                                dragUnlockPending = true
                            } else {
                                dragUnlockPending = false
                                onDragHoldDown?.invoke()
                            }
                        }
                    }
                    x < railEnd -> {
                        if (railPointerId == -1) {
                            railPointerId = id
                            railStartX = x
                            railStartY = y
                            railDownMs = nowMs
                            railFired = false
                            railFeedbackDir = null
                        }
                    }
                    x < midEnd -> {
                        if (midPointerId == -1) {
                            midPointerId = id
                            onMiddleButton?.invoke(true)
                        }
                    }
                    else -> {
                        if (rightBtnPointerId == -1) {
                            rightBtnPointerId = id
                            onLeftRightButton?.invoke(ProtocolV2.BTN_RIGHT, true)
                        }
                    }
                }
                invalidate()
            }

            MotionEvent.ACTION_MOVE -> {
                if (railPointerId != -1 && !railFired) {
                    val idx = e.findPointerIndex(railPointerId)
                    if (idx >= 0) {
                        val dxDp = (e.getX(idx) - railStartX) / density
                        val dyDp = (e.getY(idx) - railStartY) / density
                        val dir = classifyRailSwipe(dxDp, dyDp)
                        if (dir != null) {
                            railFired = true
                            railFeedbackDir = dir
                            onGestureSwipe?.invoke(dir)
                            invalidate()
                        }
                    }
                }
            }

            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val idx = e.actionIndex
                val id = e.getPointerId(idx)
                val nowMs = System.currentTimeMillis()
                when (id) {
                    leftBtnPointerId -> {
                        leftBtnPointerId = -1
                        onLeftRightButton?.invoke(ProtocolV2.BTN_LEFT, false)
                    }
                    rightBtnPointerId -> {
                        rightBtnPointerId = -1
                        onLeftRightButton?.invoke(ProtocolV2.BTN_RIGHT, false)
                    }
                    dragPointerId -> {
                        dragPointerId = -1
                        if (dragUnlockPending) {
                            dragUnlockPending = false
                            onDragLockToggle?.invoke(false)
                        } else {
                            val heldMs = nowMs - dragDownWallMs
                            val movedOnPad = (lastTouchpadMoveMs?.invoke() ?: 0L) >= dragDownWallMs
                            if (heldMs < 240L && !movedOnPad) {
                                // Quick tap without touchpad motion -> engage one-handed Drag Lock!
                                onDragLockToggle?.invoke(true)
                            } else {
                                // Held with thumb while dragging -> release cleanly!
                                onDragHoldUp?.invoke()
                            }
                        }
                    }
                    midPointerId -> {
                        midPointerId = -1
                        onMiddleButton?.invoke(false)
                    }
                    railPointerId -> {
                        val dxDp = (e.getX(idx) - railStartX) / density
                        val dyDp = (e.getY(idx) - railStartY) / density
                        val wasTap = !railFired && (nowMs - railDownMs) <= 240L && hypot(dxDp.toDouble(), dyDp.toDouble()) < 10.0
                        railPointerId = -1
                        railFeedbackDir = null
                        if (wasTap) {
                            onRailTap?.invoke()
                        }
                    }
                }
                invalidate()
            }

            MotionEvent.ACTION_CANCEL -> {
                if (leftBtnPointerId != -1) {
                    leftBtnPointerId = -1
                    onLeftRightButton?.invoke(ProtocolV2.BTN_LEFT, false)
                }
                if (rightBtnPointerId != -1) {
                    rightBtnPointerId = -1
                    onLeftRightButton?.invoke(ProtocolV2.BTN_RIGHT, false)
                }
                if (dragPointerId != -1) {
                    dragPointerId = -1
                    if (!dragUnlockPending) {
                        onDragHoldUp?.invoke()
                    }
                    dragUnlockPending = false
                }
                if (midPointerId != -1) {
                    midPointerId = -1
                    onMiddleButton?.invoke(false)
                }
                railPointerId = -1
                railFeedbackDir = null
                invalidate()
            }
        }
        return true
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val w = width.toFloat()
        val h = height.toFloat()
        val leftBtnEnd = if (showLeftRightButtons) w * 0.16f else 0f
        val dragEnd = if (showLeftRightButtons) w * 0.29f else w * 0.22f
        val railEnd = if (showLeftRightButtons) w * 0.71f else w * 0.78f
        val midEnd = if (showLeftRightButtons) w * 0.84f else w

        // Active zone fills
        if (showLeftRightButtons && leftBtnPointerId != -1) {
            canvas.drawRect(0f, 0f, leftBtnEnd, h, highlightPaint)
        }
        if (dragLocked || dragPointerId != -1) {
            canvas.drawRect(leftBtnEnd, 0f, dragEnd, h, highlightPaint)
        }
        if (railPointerId != -1) {
            canvas.drawRect(dragEnd, 0f, railEnd, h, highlightPaint)
        }
        if (midPointerId != -1) {
            canvas.drawRect(railEnd, 0f, midEnd, h, highlightPaint)
        }
        if (showLeftRightButtons && rightBtnPointerId != -1) {
            canvas.drawRect(midEnd, 0f, w, h, highlightPaint)
        }

        // Dividers
        val divInset = (if (compact) 7f else 9f) * density
        if (showLeftRightButtons) {
            canvas.drawLine(leftBtnEnd, divInset, leftBtnEnd, h - divInset, dividerPaint)
            canvas.drawLine(midEnd, divInset, midEnd, h - divInset, dividerPaint)
        }
        canvas.drawLine(dragEnd, divInset, dragEnd, h - divInset, dividerPaint)
        canvas.drawLine(railEnd, divInset, railEnd, h - divInset, dividerPaint)

        val textY = h / 2f - (labelPaint.descent() + labelPaint.ascent()) / 2f
        val origLabelColor = labelPaint.color

        // Optional Left Mouse Button
        if (showLeftRightButtons) {
            if (leftBtnPointerId != -1) labelPaint.color = accentPaint.color
            canvas.drawText("左键", leftBtnEnd * 0.5f, textY, labelPaint)
            labelPaint.color = origLabelColor
        }

        // Drag hold / lock
        if (dragLocked || dragPointerId != -1) {
            labelPaint.color = accentPaint.color
        }
        canvas.drawText(if (dragLocked) "拖拽中" else "拖拽", (leftBtnEnd + dragEnd) * 0.5f, textY, labelPaint)
        labelPaint.color = origLabelColor

        // Center: subtle home-indicator pill + directional hint
        val centerX = (dragEnd + railEnd) * 0.5f
        val pillW = (if (compact) 28f else 34f) * density
        val pillH = (if (compact) 2.5f else 3f) * density
        val pillTop = (if (compact) 4f else 5.5f) * density
        pillRect.set(centerX - pillW * 0.5f, pillTop, centerX + pillW * 0.5f, pillTop + pillH)
        val origPillAlpha = pillPaint.alpha
        pillPaint.alpha = if (railPointerId != -1) 200 else 95
        canvas.drawRoundRect(pillRect, pillH, pillH, pillPaint)
        pillPaint.alpha = origPillAlpha

        val railText = when (railFeedbackDir) {
            ProtocolV2.DIR_LEFT -> "← 左滑手势"
            ProtocolV2.DIR_RIGHT -> "右滑手势 →"
            ProtocolV2.DIR_UP -> "↑ 上滑手势"
            ProtocolV2.DIR_DOWN -> "↓ 下滑手势"
            else -> if (compact) "← 桌面 · 调度 · 轻点切应用 →" else "← 桌面 · 上滑调度 · 轻点切应用 →"
        }
        val hintY = h * (if (compact) 0.65f else 0.64f) - (hintPaint.descent() + hintPaint.ascent()) / 2f
        val origHintColor = hintPaint.color
        if (railFeedbackDir != null) hintPaint.color = accentPaint.color
        canvas.drawText(railText, centerX, hintY, hintPaint)
        hintPaint.color = origHintColor

        // Middle button
        if (midPointerId != -1) {
            labelPaint.color = accentPaint.color
        }
        canvas.drawText("中键", (railEnd + midEnd) * 0.5f, textY, labelPaint)
        labelPaint.color = origLabelColor

        // Optional Right Mouse Button
        if (showLeftRightButtons) {
            if (rightBtnPointerId != -1) labelPaint.color = accentPaint.color
            canvas.drawText("右键", (midEnd + w) * 0.5f, textY, labelPaint)
            labelPaint.color = origLabelColor
        }
    }
}

/**
 * Landscape bottom bar: generous wide Left & Right mouse buttons flanking the single-finger
 * desktop gesture rail (Left 30% | Gesture Rail 40% | Right 30%, 46dp tall).
 *
 * Middle and Drag buttons are intentionally omitted for a clean, ergonomic landscape trackpad
 * (holding Left with one thumb while sliding on the touchpad performs hardware drag natively).
 */
@Composable
fun LandscapeBottomBar(
    onButton: (btn: Byte, down: Boolean) -> Unit,
    onGestureSwipe: (dir: Byte) -> Unit,
    onRailTap: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    val shape = RoundedCornerShape(14.dp)

    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(46.dp)
            .clip(shape)
            .background(p.surface)
            .border(1.dp, p.hairline, shape),
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                RawLandscapeBottomBarView(ctx).apply {
                    this.onButton = onButton
                    this.onGestureSwipe = onGestureSwipe
                    this.onRailTap = onRailTap
                    updateStyle(
                        divider = p.hairline.toArgb(),
                        highlight = p.accentSoft.toArgb(),
                        accent = p.accent.toArgb(),
                        label = p.textSecondary.toArgb(),
                        muted = p.textMuted.toArgb(),
                    )
                }
            },
            update = { view ->
                view.onButton = onButton
                view.onGestureSwipe = onGestureSwipe
                view.onRailTap = onRailTap
                view.updateStyle(
                    divider = p.hairline.toArgb(),
                    highlight = p.accentSoft.toArgb(),
                    accent = p.accent.toArgb(),
                    label = p.textSecondary.toArgb(),
                    muted = p.textMuted.toArgb(),
                )
            },
        )
    }
}

private class RawLandscapeBottomBarView(context: Context) : View(context) {
    var onButton: ((Byte, Boolean) -> Unit)? = null
    var onGestureSwipe: ((Byte) -> Unit)? = null
    var onRailTap: (() -> Unit)? = null

    private var leftPointerId = -1
    private var rightPointerId = -1
    private var railPointerId = -1
    private var railStartX = 0f
    private var railStartY = 0f
    private var railDownMs = 0L
    private var railFired = false
    private var railFeedbackDir: Byte? = null

    private val density = context.resources.displayMetrics.density
    private val dividerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { strokeWidth = 1f * density }
    private val highlightPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val accentPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val pillPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val labelPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 13.5f * density
        textAlign = Paint.Align.CENTER
    }
    private val hintPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 11.5f * density
        textAlign = Paint.Align.CENTER
    }
    private val pillRect = RectF()

    fun updateStyle(divider: Int, highlight: Int, accent: Int, label: Int, muted: Int) {
        dividerPaint.color = divider
        highlightPaint.color = highlight
        accentPaint.color = accent
        pillPaint.color = muted
        labelPaint.color = label
        hintPaint.color = muted
        invalidate()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        val w = width.toFloat()
        val leftEnd = w * 0.30f
        val rightStart = w * 0.70f

        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                parent?.requestDisallowInterceptTouchEvent(true)
                val idx = e.actionIndex
                val id = e.getPointerId(idx)
                val x = e.getX(idx)
                val y = e.getY(idx)
                when {
                    x < leftEnd -> {
                        if (leftPointerId == -1) {
                            leftPointerId = id
                            onButton?.invoke(ProtocolV2.BTN_LEFT, true)
                        }
                    }
                    x >= rightStart -> {
                        if (rightPointerId == -1) {
                            rightPointerId = id
                            onButton?.invoke(ProtocolV2.BTN_RIGHT, true)
                        }
                    }
                    else -> {
                        if (railPointerId == -1) {
                            railPointerId = id
                            railStartX = x
                            railStartY = y
                            railDownMs = System.currentTimeMillis()
                            railFired = false
                            railFeedbackDir = null
                        }
                    }
                }
                invalidate()
            }

            MotionEvent.ACTION_MOVE -> {
                if (railPointerId != -1 && !railFired) {
                    val idx = e.findPointerIndex(railPointerId)
                    if (idx >= 0) {
                        val dxDp = (e.getX(idx) - railStartX) / density
                        val dyDp = (e.getY(idx) - railStartY) / density
                        val dir = classifyRailSwipe(dxDp, dyDp)
                        if (dir != null) {
                            railFired = true
                            railFeedbackDir = dir
                            onGestureSwipe?.invoke(dir)
                            invalidate()
                        }
                    }
                }
            }

            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> {
                val idx = e.actionIndex
                val id = e.getPointerId(idx)
                val nowMs = System.currentTimeMillis()
                when (id) {
                    leftPointerId -> {
                        leftPointerId = -1
                        onButton?.invoke(ProtocolV2.BTN_LEFT, false)
                    }
                    rightPointerId -> {
                        rightPointerId = -1
                        onButton?.invoke(ProtocolV2.BTN_RIGHT, false)
                    }
                    railPointerId -> {
                        val dxDp = (e.getX(idx) - railStartX) / density
                        val dyDp = (e.getY(idx) - railStartY) / density
                        val wasTap = !railFired && (nowMs - railDownMs) <= 240L && hypot(dxDp.toDouble(), dyDp.toDouble()) < 10.0
                        railPointerId = -1
                        railFeedbackDir = null
                        if (wasTap) {
                            onRailTap?.invoke()
                        }
                    }
                }
                invalidate()
            }

            MotionEvent.ACTION_CANCEL -> {
                if (leftPointerId != -1) {
                    leftPointerId = -1
                    onButton?.invoke(ProtocolV2.BTN_LEFT, false)
                }
                if (rightPointerId != -1) {
                    rightPointerId = -1
                    onButton?.invoke(ProtocolV2.BTN_RIGHT, false)
                }
                railPointerId = -1
                railFeedbackDir = null
                invalidate()
            }
        }
        return true
    }

    override fun onDraw(canvas: Canvas) {
        super.onDraw(canvas)
        val w = width.toFloat()
        val h = height.toFloat()
        val leftEnd = w * 0.30f
        val rightStart = w * 0.70f

        if (leftPointerId != -1) {
            canvas.drawRect(0f, 0f, leftEnd, h, highlightPaint)
        }
        if (railPointerId != -1) {
            canvas.drawRect(leftEnd, 0f, rightStart, h, highlightPaint)
        }
        if (rightPointerId != -1) {
            canvas.drawRect(rightStart, 0f, w, h, highlightPaint)
        }

        val divInset = 10f * density
        canvas.drawLine(leftEnd, divInset, leftEnd, h - divInset, dividerPaint)
        canvas.drawLine(rightStart, divInset, rightStart, h - divInset, dividerPaint)

        val textY = h / 2f - (labelPaint.descent() + labelPaint.ascent()) / 2f
        val origLabelColor = labelPaint.color

        if (leftPointerId != -1) labelPaint.color = accentPaint.color
        canvas.drawText("左键", leftEnd * 0.5f, textY, labelPaint)
        labelPaint.color = origLabelColor

        // Center gesture rail indicator + hint
        val centerX = (leftEnd + rightStart) * 0.5f
        val pillW = 34f * density
        val pillH = 3f * density
        pillRect.set(centerX - pillW * 0.5f, 7f * density, centerX + pillW * 0.5f, 7f * density + pillH)
        val origPillAlpha = pillPaint.alpha
        pillPaint.alpha = if (railPointerId != -1) 200 else 95
        canvas.drawRoundRect(pillRect, pillH, pillH, pillPaint)
        pillPaint.alpha = origPillAlpha

        val railText = when (railFeedbackDir) {
            ProtocolV2.DIR_LEFT -> "← 左滑手势"
            ProtocolV2.DIR_RIGHT -> "右滑手势 →"
            ProtocolV2.DIR_UP -> "↑ 上滑手势"
            ProtocolV2.DIR_DOWN -> "↓ 下滑手势"
            else -> "← 桌面 · 调度 · 轻点切应用 →"
        }
        val hintY = h * 0.65f - (hintPaint.descent() + hintPaint.ascent()) / 2f
        val origHintColor = hintPaint.color
        if (railFeedbackDir != null) hintPaint.color = accentPaint.color
        canvas.drawText(railText, centerX, hintY, hintPaint)
        hintPaint.color = origHintColor

        if (rightPointerId != -1) labelPaint.color = accentPaint.color
        canvas.drawText("右键", (rightStart + w) * 0.5f, textY, labelPaint)
        labelPaint.color = origLabelColor
    }
}

internal fun classifyRailSwipe(dxDp: Float, dyDp: Float): Byte? {
    val ax = abs(dxDp)
    val ay = abs(dyDp)
    if (ax < 28f && ay < 22f) return null
    return if (ax >= ay * 1.15f) {
        if (dxDp > 0f) ProtocolV2.DIR_RIGHT else ProtocolV2.DIR_LEFT
    } else {
        if (dyDp < 0f) ProtocolV2.DIR_UP else ProtocolV2.DIR_DOWN
    }
}
