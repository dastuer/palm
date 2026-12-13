package io.palm.android.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ContentPasteGo
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.GridView
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.PauseCircleOutline
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.WarningAmber
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.palm.android.core.AppPrefs
import io.palm.android.core.ConnPhase
import io.palm.android.core.ConnectionUiState
import io.palm.android.core.GestureEngine
import io.palm.android.ui.theme.LocalPalmPalette

/**
 * Primary Palm v2 workspace:
 * - Floating minimalist top capsule (connection status + RTT -> opens discovery/switch sheet)
 * - 85%+ matte precision touchpad surface (portrait & landscape)
 * - Optional compact 48dp click bar
 * - Collapsible single-row bottom action dock (⌘ ⌥ ⌃ ⇧ + Clipboard + Native Keyboard)
 */
@Composable
fun TouchpadScreen(
    connState: ConnectionUiState,
    prefs: AppPrefs,
    engine: GestureEngine,
    isDragging: Boolean,
    hudMessage: String?,
    imeOpen: Boolean,
    hasUpdateBadge: Boolean = false,
    onOpenConnect: () -> Unit,
    onOpenRemote: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenIme: () -> Unit,
    onCloseIme: () -> Unit,
    onToggleLiveMode: (Boolean) -> Unit,
    onTapModifier: (String, Boolean) -> Unit,
    onClickBarButton: (Byte, Boolean) -> Unit,
    onKeyTap: (String) -> Unit,
    onSendText: (String) -> Unit,
    onBackspace: () -> Unit,
    onPushClipboard: () -> Unit,
    onPullClipboard: () -> Unit,
    onDismissOnboarding: () -> Unit,
) {
    val p = LocalPalmPalette.current
    var dockCollapsed by remember { mutableStateOf(false) }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(p.canvas),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .statusBarsPadding()
                .then(if (imeOpen) Modifier else Modifier.navigationBarsPadding())
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            // 1. Minimalist Floating Top Bar
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Box(
                    modifier = Modifier.weight(1f),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    ConnectionStatusPill(
                        phase = connState.phase,
                        hostTrusted = connState.hostTrusted,
                        hostPaused = connState.hostPaused,
                        onClick = onOpenConnect,
                    )
                }

                TopIconButton(
                    icon = Icons.Rounded.GridView,
                    desc = "快捷与遥控",
                    onClick = onOpenRemote,
                )
                TopIconButton(
                    icon = Icons.Rounded.Tune,
                    desc = "设置",
                    showBadge = hasUpdateBadge,
                    onClick = onOpenSettings,
                )
            }

            // 2. Conditional inline warning banner (Accessibility / Paused)
            if (connState.phase is ConnPhase.Connected && (!connState.hostTrusted || connState.hostPaused)) {
                val isPause = connState.hostPaused && connState.hostTrusted
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.warning.copy(alpha = 0.14f))
                        .border(1.dp, p.warning.copy(alpha = 0.35f), RoundedCornerShape(12.dp))
                        .padding(horizontal = 12.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Icon(
                        imageVector = if (isPause) Icons.Rounded.PauseCircleOutline else Icons.Rounded.WarningAmber,
                        contentDescription = null,
                        tint = p.warning,
                        modifier = Modifier.size(16.dp),
                    )
                    Text(
                        text = if (isPause) {
                            "电脑端已暂停接收控制，可在 Mac 菜单栏恢复"
                        } else {
                            "电脑端尚未授予辅助功能权限，请在 Mac 菜单栏点「打开辅助功能设置」"
                        },
                        fontSize = 12.sp,
                        color = p.textPrimary,
                    )
                }
            }

            // 3. Expansive Matte Touchpad Surface
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            ) {
                TouchpadSurface(
                    engine = engine,
                    isDragging = isDragging,
                    modifier = Modifier.fillMaxSize(),
                )

                // Ephemeral gesture HUD pill at top-center of touchpad
                androidx.compose.animation.AnimatedVisibility(
                    visible = hudMessage != null,
                    enter = fadeIn(),
                    exit = fadeOut(),
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .padding(top = 14.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(p.surface.copy(alpha = 0.92f))
                            .border(1.dp, p.hairline, RoundedCornerShape(999.dp))
                            .padding(horizontal = 14.dp, vertical = 6.dp),
                    ) {
                        Text(
                            text = hudMessage.orEmpty(),
                            fontSize = 12.5.sp,
                            fontWeight = FontWeight.Medium,
                            color = p.textPrimary,
                        )
                    }
                }

                // Dismissible first-time gesture guide (disappears cleanly once user touches or dismisses)
                if (!prefs.onboardingDismissed) {
                    Column(
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .padding(16.dp)
                            .clip(RoundedCornerShape(16.dp))
                            .background(p.surface.copy(alpha = 0.86f))
                            .border(1.dp, p.hairline, RoundedCornerShape(16.dp))
                            .clickable(onClick = onDismissOnboarding)
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Text(
                            text = "轻点左键 · 双指滚动 / 轻点右键 · 双击按住拖拽 · 三指切桌面",
                            fontSize = 12.sp,
                            color = p.textSecondary,
                        )
                        Text(
                            text = "轻触即可隐藏提示",
                            fontSize = 11.sp,
                            color = p.textMuted,
                        )
                    }
                }

                // Floating expand pill when dock is collapsed in Zen mode
                if (dockCollapsed && !imeOpen) {
                    Box(
                        modifier = Modifier
                            .align(Alignment.BottomEnd)
                            .padding(12.dp)
                            .size(36.dp)
                            .clip(CircleShape)
                            .background(p.surface.copy(alpha = 0.9f))
                            .border(1.dp, p.hairline, CircleShape)
                            .clickable { dockCollapsed = false },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.ExpandLess,
                            contentDescription = "展开工具栏",
                            tint = p.textSecondary,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                }
            }

            // 4. Optional Compact 48dp Hardware Click Bar
            if (prefs.showClickBar && !imeOpen) {
                CompactClickBar(onButton = onClickBarButton)
            }

            // 5. Compact Bottom Action Dock (single sleek row, collapsible)
            if (!dockCollapsed && !imeOpen) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(18.dp))
                        .background(p.surface)
                        .border(1.dp, p.hairline, RoundedCornerShape(18.dp))
                        .padding(horizontal = 8.dp, vertical = 7.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    ModChip("⌘", connState.modifiers.cmd, { onTapModifier("cmd", it) }, Modifier.weight(1f))
                    ModChip("⌥", connState.modifiers.alt, { onTapModifier("alt", it) }, Modifier.weight(1f))
                    ModChip("⌃", connState.modifiers.ctrl, { onTapModifier("ctrl", it) }, Modifier.weight(1f))
                    ModChip("⇧", connState.modifiers.shift, { onTapModifier("shift", it) }, Modifier.weight(1f))

                    // Clipboard sync (tap = push to Mac, long-press = pull from Mac)
                    if (connState.clipboardEnabled) {
                        Box(
                            modifier = Modifier
                                .size(width = 40.dp, height = 34.dp)
                                .clip(RoundedCornerShape(9.dp))
                                .background(p.surfaceElevated)
                                .pointerInput(Unit) {
                                    detectTapGestures(
                                        onTap = { onPushClipboard() },
                                        onLongPress = { onPullClipboard() },
                                    )
                                },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                Icons.Rounded.ContentPasteGo,
                                contentDescription = "剪贴板同步（点按发送，长按获取）",
                                tint = p.textPrimary,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                    }

                    // Native IME keyboard launcher
                    Box(
                        modifier = Modifier
                            .height(34.dp)
                            .clip(RoundedCornerShape(9.dp))
                            .background(p.accent)
                            .clickable(onClick = onOpenIme)
                            .padding(horizontal = 12.dp),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.Keyboard,
                            contentDescription = "输入法",
                            tint = Color.White,
                            modifier = Modifier.size(18.dp),
                        )
                    }

                    // Collapse dock into Zen mode
                    Box(
                        modifier = Modifier
                            .size(width = 30.dp, height = 34.dp)
                            .clip(RoundedCornerShape(9.dp))
                            .clickable { dockCollapsed = true },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.ExpandMore,
                            contentDescription = "收起工具栏",
                            tint = p.textMuted,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                }
            }
        }

        // 6. Native IME Input Overlay (floats seamlessly directly above system keyboard)
        if (imeOpen) {
            ImeInputOverlay(
                liveMode = prefs.imeLiveMode,
                modifiers = connState.modifiers,
                onToggleLiveMode = onToggleLiveMode,
                onTapModifier = onTapModifier,
                onKeyTap = onKeyTap,
                onSendText = onSendText,
                onBackspace = onBackspace,
                onClose = onCloseIme,
                modifier = Modifier.align(Alignment.BottomCenter),
            )
        }
    }
}

@Composable
private fun ConnectionStatusPill(
    phase: ConnPhase,
    hostTrusted: Boolean,
    hostPaused: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    val (dotColor, title, suffix) = when (phase) {
        is ConnPhase.Connected -> {
            val c = when {
                !hostTrusted -> p.warning
                hostPaused -> p.warning
                else -> p.success
            }
            val rtt = if (phase.rttMs > 0) "${phase.rttMs}ms" else "已连"
            Triple(c, phase.hostName, rtt)
        }
        is ConnPhase.Connecting -> Triple(p.accent, phase.label, "连接中")
        is ConnPhase.PendingApproval -> Triple(p.accent, phase.hostName, "待确认")
        is ConnPhase.Busy -> Triple(p.danger, "电脑被占用", "")
        is ConnPhase.Offline -> Triple(p.danger, "未连接", "重试")
        ConnPhase.Idle -> Triple(p.textMuted, "选择电脑", "")
    }

    Row(
        modifier = modifier
            .height(38.dp)
            .clip(RoundedCornerShape(999.dp))
            .background(p.surface)
            .border(1.dp, p.hairline, RoundedCornerShape(999.dp))
            .clickable(onClick = onClick)
            .padding(start = 12.dp, end = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Box(
            modifier = Modifier
                .size(8.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
        Text(
            text = title,
            fontSize = 13.5.sp,
            fontWeight = FontWeight.SemiBold,
            color = p.textPrimary,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false),
        )
        if (suffix.isNotEmpty()) {
            Text(
                text = suffix,
                fontSize = 11.5.sp,
                color = p.textSecondary,
                maxLines = 1,
            )
        }
        Icon(
            imageVector = Icons.Rounded.KeyboardArrowDown,
            contentDescription = "切换电脑",
            tint = p.textMuted,
            modifier = Modifier.size(16.dp),
        )
    }
}

@Composable
private fun TopIconButton(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    desc: String,
    showBadge: Boolean = false,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    Box(
        modifier = Modifier
            .size(38.dp)
            .clip(CircleShape)
            .background(p.surface)
            .border(1.dp, p.hairline, CircleShape)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(icon, contentDescription = desc, tint = p.textPrimary, modifier = Modifier.size(19.dp))
        if (showBadge) {
            Box(
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(top = 6.dp, end = 6.dp)
                    .size(7.dp)
                    .clip(CircleShape)
                    .background(p.accent),
            )
        }
    }
}
