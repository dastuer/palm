package io.palm.android.ui

import android.content.Context
import android.content.res.Configuration
import android.text.Editable
import android.text.InputType
import android.text.Spanned
import android.text.TextWatcher
import android.util.TypedValue
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Backspace
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.rounded.Send
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.KeyboardArrowUp
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import io.palm.android.core.ModMode
import io.palm.android.core.ModifierBarState
import io.palm.android.ui.theme.LocalPalmPalette
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Native IME Input Overlay docked seamlessly above the Android system keyboard.
 *
 * Replaces v1's broken fake QWERTY + blind off-screen input box:
 * - Accessory strip with Esc / Tab / ⌘ ⌥ ⌃ ⇧ / Arrows / hold-to-repeat Backspace
 * - Live mode: commits Chinese IME phrases & English text directly to Mac with visible last-sent echo + empty backspace passthrough
 * - Draft mode: compose/dictate/edit freely in a visible box, then tap Send
 */
@Composable
fun ImeInputOverlay(
    liveMode: Boolean,
    clipboardEnabled: Boolean,
    modifiers: ModifierBarState,
    onToggleLiveMode: (Boolean) -> Unit,
    onTapModifier: (String, Boolean) -> Unit,
    onKeyTap: (String) -> Unit,
    onSendText: (String) -> Unit,
    onBackspace: () -> Unit,
    onPastePhoneClipboard: () -> Unit,
    onClose: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    val config = LocalConfiguration.current
    val isLandscape = config.orientation == Configuration.ORIENTATION_LANDSCAPE && config.screenHeightDp < 600
    var draftText by remember { mutableStateOf("") }
    var lastLiveEcho by remember { mutableStateOf("") }
    var isLiveComposing by remember { mutableStateOf(false) }
    val draftFocus = remember { FocusRequester() }

    LaunchedEffect(liveMode) {
        if (!liveMode) {
            delay(80)
            runCatching { draftFocus.requestFocus() }
        }
    }

    Column(
        modifier = modifier
            .fillMaxWidth()
            .background(p.surface)
            .border(1.dp, p.hairline)
            .displayCutoutPadding()
            .navigationBarsPadding()
            .imePadding()
            .padding(horizontal = 10.dp, vertical = if (isLandscape) 5.dp else 8.dp),
        verticalArrangement = Arrangement.spacedBy(if (isLandscape) 5.dp else 8.dp),
    ) {
        // Row 1: Compact professional accessory strip
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            AccessoryKey("Esc") { onKeyTap("esc") }
            AccessoryKey("Tab") { onKeyTap("tab") }
            if (clipboardEnabled) {
                AccessoryKey("粘贴") { onPastePhoneClipboard() }
            }

            ModChip("⌘", modifiers.cmd, onAction = { lock -> onTapModifier("cmd", lock) })
            ModChip("⌥", modifiers.alt, onAction = { lock -> onTapModifier("alt", lock) })
            ModChip("⌃", modifiers.ctrl, onAction = { lock -> onTapModifier("ctrl", lock) })
            ModChip("⇧", modifiers.shift, onAction = { lock -> onTapModifier("shift", lock) })

            AccessoryIconKey(Icons.AutoMirrored.Rounded.KeyboardArrowLeft, "左") { onKeyTap("left") }
            AccessoryIconKey(Icons.Rounded.KeyboardArrowUp, "上") { onKeyTap("up") }
            AccessoryIconKey(Icons.Rounded.KeyboardArrowDown, "下") { onKeyTap("down") }
            AccessoryIconKey(Icons.AutoMirrored.Rounded.KeyboardArrowRight, "右") { onKeyTap("right") }
            HoldRepeatBackspaceKey(onBackspace = onBackspace)
        }

        // Row 2: Visible input row + [直出 | 草稿] mode pill
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            // Mode pill
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(if (liveMode) p.accentSoft else p.surfaceElevated)
                    .clickable { onToggleLiveMode(!liveMode) }
                    .padding(horizontal = 10.dp, vertical = 9.dp),
            ) {
                Text(
                    text = if (liveMode) "直出" else "草稿",
                    color = if (liveMode) p.accent else p.textSecondary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }

            if (liveMode) {
                // Live native IME input with visible composing text + Compose placeholder/echo
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.surfaceElevated)
                        .border(1.dp, p.hairline, RoundedCornerShape(12.dp))
                        .padding(horizontal = 12.dp, vertical = 4.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    if (!isLiveComposing) {
                        Text(
                            text = if (lastLiveEcho.isNotEmpty()) "已发：$lastLiveEcho" else "直接打字或语音输入（自动上屏）",
                            color = p.textMuted,
                            fontSize = 13.5.sp,
                            maxLines = 1,
                        )
                    }
                    AndroidView(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(if (isLandscape) 30.dp else 36.dp),
                        factory = { ctx ->
                            LiveImeEditText(ctx).apply {
                                applyColors(p.textPrimary.toArgb(), p.textMuted.toArgb())
                                onComposingChanged = { composing -> isLiveComposing = composing }
                                onCommit = { committed ->
                                    isLiveComposing = false
                                    lastLiveEcho = committed.takeLast(18)
                                    onSendText(committed)
                                }
                                onBackspaceEmpty = {
                                    isLiveComposing = false
                                    if (lastLiveEcho.isNotEmpty()) {
                                        lastLiveEcho = lastLiveEcho.dropLast(1)
                                    }
                                    onBackspace()
                                }
                                onEnter = {
                                    isLiveComposing = false
                                    lastLiveEcho = ""
                                    onKeyTap("enter")
                                }
                                post {
                                    requestFocus()
                                    val imm = ctx.getSystemService(Context.INPUT_METHOD_SERVICE) as InputMethodManager
                                    imm.showSoftInput(this, InputMethodManager.SHOW_IMPLICIT)
                                }
                            }
                        },
                        update = { view ->
                            view.applyColors(p.textPrimary.toArgb(), p.textMuted.toArgb())
                        },
                    )
                }
            } else {
                // Draft mode: visible Compose text box + explicit Send button
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.surfaceElevated)
                        .border(1.dp, p.hairline, RoundedCornerShape(12.dp))
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                ) {
                    if (draftText.isEmpty()) {
                        Text("编辑整段文字后点发送…", color = p.textMuted, fontSize = 14.sp)
                    }
                    BasicTextField(
                        value = draftText,
                        onValueChange = { draftText = it },
                        modifier = Modifier
                            .fillMaxWidth()
                            .focusRequester(draftFocus),
                        textStyle = TextStyle(color = p.textPrimary, fontSize = 14.sp),
                        cursorBrush = SolidColor(p.accent),
                        maxLines = if (isLandscape) 1 else 3,
                    )
                }

                Box(
                    modifier = Modifier
                        .size(40.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(if (draftText.isNotEmpty()) p.accent else p.surfaceElevated)
                        .clickable(enabled = draftText.isNotEmpty()) {
                            onSendText(draftText)
                            draftText = ""
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Rounded.Send,
                        contentDescription = "发送",
                        tint = if (draftText.isNotEmpty()) Color.White else p.textMuted,
                        modifier = Modifier.size(18.dp),
                    )
                }
            }

            IconButton(
                onClick = onClose,
                modifier = Modifier.size(36.dp),
            ) {
                Icon(
                    imageVector = Icons.Rounded.Close,
                    contentDescription = "收起键盘",
                    tint = p.textSecondary,
                    modifier = Modifier.size(20.dp),
                )
            }
        }
    }
}

@Composable
private fun AccessoryKey(label: String, onClick: () -> Unit) {
    val p = LocalPalmPalette.current
    Box(
        modifier = Modifier
            .height(34.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(p.surfaceElevated)
            .clickable(onClick = onClick)
            .padding(horizontal = 11.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = p.textPrimary, fontSize = 12.5.sp, fontWeight = FontWeight.Medium)
    }
}

@Composable
private fun AccessoryIconKey(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    desc: String,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    Box(
        modifier = Modifier
            .size(width = 36.dp, height = 34.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(p.surfaceElevated)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = desc, tint = p.textPrimary, modifier = Modifier.size(18.dp))
    }
}

@Composable
private fun HoldRepeatBackspaceKey(onBackspace: () -> Unit) {
    val p = LocalPalmPalette.current
    val scope = rememberCoroutineScope()
    Box(
        modifier = Modifier
            .size(width = 40.dp, height = 34.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(p.surfaceElevated)
            .pointerInput(Unit) {
                detectTapGestures(
                    onPress = {
                        onBackspace()
                        val job = scope.launch {
                            // Proper 360ms hold threshold before rapid repeat (fixes v1 accidental multi-delete!)
                            delay(360)
                            while (true) {
                                onBackspace()
                                delay(70)
                            }
                        }
                        tryAwaitRelease()
                        job.cancel()
                    },
                )
            },
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = Icons.AutoMirrored.Rounded.Backspace,
            contentDescription = "退格",
            tint = p.textPrimary,
            modifier = Modifier.size(16.dp),
        )
    }
}

@Composable
fun ModChip(
    label: String,
    mode: ModMode,
    onAction: (doubleTapLock: Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    val bg = when (mode) {
        ModMode.OFF -> p.surfaceElevated
        ModMode.STICKY -> p.accentSoft
        ModMode.LOCKED -> p.accent
    }
    val fg = when (mode) {
        ModMode.OFF -> p.textPrimary
        ModMode.STICKY -> p.accent
        ModMode.LOCKED -> Color.White
    }
    val borderColor = when (mode) {
        ModMode.STICKY -> p.accent.copy(alpha = 0.6f)
        else -> Color.Transparent
    }

    Box(
        modifier = modifier
            .height(34.dp)
            .clip(RoundedCornerShape(9.dp))
            .background(bg)
            .border(1.dp, borderColor, RoundedCornerShape(9.dp))
            .pointerInput(label) {
                detectTapGestures(
                    onTap = { onAction(false) },
                    onDoubleTap = { onAction(true) },
                )
            }
            .padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = fg, fontSize = 15.sp, fontWeight = FontWeight.Medium)
    }
}

/**
 * Visible native EditText for Live IME streaming:
 * - Waits until Chinese IME composing spans finish before committing whole words/phrases
 * - Uses a zero-width sentinel so pressing Backspace on empty reliably deletes on Mac
 */
private class LiveImeEditText(context: Context) : EditText(context) {
    var onCommit: ((String) -> Unit)? = null
    var onBackspaceEmpty: (() -> Unit)? = null
    var onEnter: (() -> Unit)? = null
    var onComposingChanged: ((Boolean) -> Unit)? = null

    private var resetting = false

    init {
        background = null
        setPadding(0, 0, 0, 0)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
        isSingleLine = true
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        imeOptions = EditorInfo.IME_ACTION_SEND or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        resetSentinel()

        setOnEditorActionListener { _, actionId, event ->
            if (event != null && event.action != android.view.KeyEvent.ACTION_DOWN) {
                return@setOnEditorActionListener true
            }
            if (actionId == EditorInfo.IME_ACTION_SEND || actionId == EditorInfo.IME_ACTION_DONE || actionId == EditorInfo.IME_NULL) {
                val pending = text.toString().replace(SENTINEL, "")
                if (pending.isNotEmpty()) {
                    onCommit?.invoke(pending)
                    resetSentinel()
                }
                onEnter?.invoke()
                true
            } else {
                false
            }
        }

        addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable) {
                if (resetting) return
                val isComposing = s.getSpans(0, s.length, Any::class.java)
                    .any { (s.getSpanFlags(it) and Spanned.SPAN_COMPOSING) != 0 }
                val plain = s.toString().replace(SENTINEL, "")
                if (isComposing) {
                    onComposingChanged?.invoke(plain.isNotEmpty())
                    return
                }
                onComposingChanged?.invoke(false)
                if (plain.isEmpty()) {
                    if (s.toString() != SENTINEL) {
                        onBackspaceEmpty?.invoke()
                    }
                    resetSentinel()
                } else {
                    onCommit?.invoke(plain)
                    resetSentinel()
                }
            }
        })
    }

    fun applyColors(fg: Int, hintColor: Int) {
        setTextColor(fg)
        setHintTextColor(hintColor)
    }

    private fun resetSentinel() {
        resetting = true
        setText(SENTINEL)
        setSelection(SENTINEL.length)
        resetting = false
    }

    companion object {
        private const val SENTINEL = "\u200B"
    }
}
