package io.palm.android.ui

import android.content.res.Configuration
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.Apps
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Swipe
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.palm.android.ui.theme.LocalPalmPalette

/**
 * Interactive floating OS App Switcher overlay (`⌘+Tab` on macOS, `Alt+Tab` on Windows/Linux).
 *
 * Keeps the host modifier key held while the user scrubs horizontally across the pad or taps
 * Previous / Next; tapping Confirm (or tapping the pad) releases the modifier to switch immediately.
 */
@Composable
fun AppSwitcherOverlay(
    hostOs: String,
    onStep: (forward: Boolean) -> Unit,
    onConfirm: () -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    val config = LocalConfiguration.current
    val isLandscape = config.orientation == Configuration.ORIENTATION_LANDSCAPE && config.screenHeightDp < 600
    val isMac = hostOs.equals("macos", ignoreCase = true)
    val badgeText = if (isMac) "⌘ 按住中" else "Alt 按住中"
    val stepPx = with(LocalDensity.current) { 38.dp.toPx() }
    var dragAccumulator by remember { mutableFloatStateOf(0f) }

    Box(
        modifier = modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.45f))
            .clickable(onClick = onConfirm)
            .padding(if (isLandscape) 12.dp else 16.dp),
        contentAlignment = Alignment.Center,
    ) {
        Column(
            modifier = Modifier
                .widthIn(max = 500.dp)
                .fillMaxWidth()
                .clip(RoundedCornerShape(if (isLandscape) 20.dp else 24.dp))
                .background(p.surface)
                .border(1.dp, p.accent.copy(alpha = 0.45f), RoundedCornerShape(if (isLandscape) 20.dp else 24.dp))
                .clickable(enabled = false) {}
                .padding(if (isLandscape) 14.dp else 18.dp),
            verticalArrangement = Arrangement.spacedBy(if (isLandscape) 10.dp else 14.dp),
        ) {
            // Header
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(32.dp)
                            .clip(CircleShape)
                            .background(p.accentSoft),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.Apps,
                            contentDescription = null,
                            tint = p.accent,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                    Column {
                        Text(
                            text = "交互式切换应用",
                            fontSize = 15.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = p.textPrimary,
                        )
                        Text(
                            text = badgeText,
                            fontSize = 11.5.sp,
                            color = p.accent,
                            fontWeight = FontWeight.Medium,
                        )
                    }
                }

                Box(
                    modifier = Modifier
                        .size(32.dp)
                        .clip(CircleShape)
                        .background(p.surfaceElevated)
                        .clickable(onClick = onCancel),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        Icons.Rounded.Close,
                        contentDescription = "取消切换",
                        tint = p.textSecondary,
                        modifier = Modifier.size(17.dp),
                    )
                }
            }

            // Horizontal scrub strip (swipe left/right to step apps; tap to confirm)
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(if (isLandscape) 84.dp else 116.dp)
                    .clip(RoundedCornerShape(18.dp))
                    .background(p.trackpad)
                    .border(1.dp, p.hairline, RoundedCornerShape(18.dp))
                    .pointerInput(stepPx) {
                        detectTapGestures(onTap = { onConfirm() })
                    }
                    .pointerInput(stepPx) {
                        detectHorizontalDragGestures(
                            onDragStart = { dragAccumulator = 0f },
                            onDragEnd = { dragAccumulator = 0f },
                            onDragCancel = { dragAccumulator = 0f },
                        ) { change, dragAmount ->
                            change.consume()
                            dragAccumulator += dragAmount
                            while (dragAccumulator >= stepPx) {
                                dragAccumulator -= stepPx
                                onStep(true)
                            }
                            while (dragAccumulator <= -stepPx) {
                                dragAccumulator += stepPx
                                onStep(false)
                            }
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Icon(
                        Icons.Rounded.Swipe,
                        contentDescription = null,
                        tint = p.accent,
                        modifier = Modifier.size(26.dp),
                    )
                    Text(
                        text = "左右滑动步进选择窗口",
                        fontSize = 14.sp,
                        fontWeight = FontWeight.Medium,
                        color = p.textPrimary,
                    )
                    Text(
                        text = "轻点此区域或下方「确认」立即切入",
                        fontSize = 11.5.sp,
                        color = p.textSecondary,
                    )
                }
            }

            // Action bar
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(
                    modifier = Modifier
                        .weight(1f)
                        .height(46.dp)
                        .clip(RoundedCornerShape(14.dp))
                        .background(p.surfaceElevated)
                        .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
                        .clickable { onStep(false) },
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.Center,
                ) {
                    Icon(
                        Icons.AutoMirrored.Rounded.KeyboardArrowLeft,
                        contentDescription = "上一个",
                        tint = p.textPrimary,
                        modifier = Modifier.size(20.dp),
                    )
                    Text("上一个", fontSize = 13.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
                }

                Row(
                    modifier = Modifier
                        .weight(1.25f)
                        .height(46.dp)
                        .clip(RoundedCornerShape(14.dp))
                        .background(p.accent)
                        .clickable(onClick = onConfirm),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.Center,
                ) {
                    Icon(
                        Icons.Rounded.Check,
                        contentDescription = "确认切换",
                        tint = Color.White,
                        modifier = Modifier.size(18.dp),
                    )
                    Spacer(Modifier.width(4.dp))
                    Text("确认切换", fontSize = 13.5.sp, color = Color.White, fontWeight = FontWeight.SemiBold)
                }

                Row(
                    modifier = Modifier
                        .weight(1f)
                        .height(46.dp)
                        .clip(RoundedCornerShape(14.dp))
                        .background(p.surfaceElevated)
                        .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
                        .clickable { onStep(true) },
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.Center,
                ) {
                    Text("下一个", fontSize = 13.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
                    Icon(
                        Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                        contentDescription = "下一个",
                        tint = p.textPrimary,
                        modifier = Modifier.size(20.dp),
                    )
                }
            }
        }
    }
}
