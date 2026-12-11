package io.palm.android.ui

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.RadialGradient
import android.graphics.Shader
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
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import io.palm.android.core.GestureEngine
import io.palm.android.core.ProtocolV2
import io.palm.android.ui.theme.LocalPalmPalette

/**
 * Ultra-low-latency raw MotionEvent touchpad surface with cached matte micro-grid
 * and zero-allocation 120Hz fingertip aura rendering (never recomposes Compose on move).
 */
@Composable
fun TouchpadSurface(
    engine: GestureEngine,
    isDragging: Boolean,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    val shape = RoundedCornerShape(22.dp)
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
 * Optional compact 48dp hardware-style segmented Left | Right click bar supporting
 * true multi-touch (hold Left with one thumb while dragging on the touchpad with the other).
 */
@Composable
fun CompactClickBar(
    onButton: (btn: Byte, down: Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    val shape = RoundedCornerShape(16.dp)

    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(48.dp)
            .clip(shape)
            .background(p.surface)
            .border(1.dp, p.hairline, shape),
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                RawClickBarView(ctx).apply {
                    this.onButton = onButton
                    updateColors(
                        divider = p.hairline.toArgb(),
                        highlight = p.accentSoft.toArgb(),
                        label = p.textSecondary.toArgb(),
                    )
                }
            },
            update = { view ->
                view.onButton = onButton
                view.updateColors(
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

    private val activePointers = LinkedHashMap<Int, Byte>()
    private val density = context.resources.displayMetrics.density
    private val dividerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { strokeWidth = 1f * density }
    private val highlightPaint = Paint(Paint.ANTI_ALIAS_FLAG)
    private val labelPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        textSize = 13f * density
        textAlign = Paint.Align.CENTER
    }

    fun updateColors(divider: Int, highlight: Int, label: Int) {
        dividerPaint.color = divider
        highlightPaint.color = highlight
        labelPaint.color = label
        invalidate()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(e: MotionEvent): Boolean {
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val idx = e.actionIndex
                val id = e.getPointerId(idx)
                val btn = if (e.getX(idx) < width / 2f) ProtocolV2.BTN_LEFT else ProtocolV2.BTN_RIGHT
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
        val half = width / 2f
        if (activePointers.values.contains(ProtocolV2.BTN_LEFT)) {
            canvas.drawRect(0f, 0f, half, height.toFloat(), highlightPaint)
        }
        if (activePointers.values.contains(ProtocolV2.BTN_RIGHT)) {
            canvas.drawRect(half, 0f, width.toFloat(), height.toFloat(), highlightPaint)
        }
        canvas.drawLine(half, 10f * density, half, height - 10f * density, dividerPaint)
        val textY = height / 2f - (labelPaint.descent() + labelPaint.ascent()) / 2f
        canvas.drawText("左键", half * 0.5f, textY, labelPaint)
        canvas.drawText("右键", half * 1.5f, textY, labelPaint)
    }
}
