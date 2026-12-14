package io.palm.android.ui

import android.content.res.Configuration
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Undo
import androidx.compose.material.icons.automirrored.rounded.VolumeDown
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.Apps
import androidx.compose.material.icons.rounded.BrightnessHigh
import androidx.compose.material.icons.rounded.BrightnessLow
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.ContentPaste
import androidx.compose.material.icons.rounded.ContentPasteGo
import androidx.compose.material.icons.rounded.Crop
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.LightMode
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.ScreenRotation
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.SelectAll
import androidx.compose.material.icons.rounded.SkipNext
import androidx.compose.material.icons.rounded.SkipPrevious
import androidx.compose.material.icons.rounded.SwapVert
import androidx.compose.material.icons.rounded.Upload
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.palm.android.core.MediaPlaybackState
import io.palm.android.ui.theme.LocalPalmPalette

private data class ShortcutItem(
    val title: String,
    val badge: String,
    val icon: ImageVector,
    val keys: List<String>,
    val isAppSwitcher: Boolean = false,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun RemoteSheet(
    hostOs: String,
    clipboardEnabled: Boolean,
    media: MediaPlaybackState,
    onCombo: (List<String>) -> Unit,
    onStartAppSwitcher: () -> Unit,
    onKeyTap: (String) -> Unit,
    onMedia: (String) -> Unit,
    onPushClipboard: () -> Unit,
    onPushAndPasteClipboard: () -> Unit,
    onPullClipboard: () -> Unit,
    pendingFileCount: Int = 0,
    onOpenFileTransfer: () -> Unit,
    onToggleOrientation: () -> Unit = {},
    onDismiss: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var showFnKeys by remember { mutableStateOf(false) }

    val config = LocalConfiguration.current
    val isLandscape = config.orientation == Configuration.ORIENTATION_LANDSCAPE && config.screenHeightDp < 600

    val isMac = hostOs.equals("macos", ignoreCase = true)
    val primaryMod = if (isMac) "cmd" else "ctrl"
    val modSym = if (isMac) "⌘" else "Ctrl"

    val shortcuts = remember(isMac) {
        listOf(
            ShortcutItem("复制", "${modSym}C", Icons.Rounded.ContentCopy, listOf(primaryMod, "c")),
            ShortcutItem("粘贴", "${modSym}V", Icons.Rounded.ContentPaste, listOf(primaryMod, "v")),
            ShortcutItem("撤销", "${modSym}Z", Icons.AutoMirrored.Rounded.Undo, listOf(primaryMod, "z")),
            ShortcutItem("全选", "${modSym}A", Icons.Rounded.SelectAll, listOf(primaryMod, "a")),
            ShortcutItem(
                "聚焦搜索",
                if (isMac) "⌘Space" else "Win",
                Icons.Rounded.Search,
                if (isMac) listOf("cmd", "space") else listOf("cmd"),
            ),
            ShortcutItem(
                "切换应用",
                if (isMac) "⌘Tab" else "Alt+Tab",
                Icons.Rounded.Apps,
                if (isMac) listOf("cmd", "tab") else listOf("alt", "tab"),
                isAppSwitcher = true,
            ),
            ShortcutItem(
                "截屏",
                if (isMac) "⇧⌘4" else "Win+⇧S",
                Icons.Rounded.Crop,
                if (isMac) listOf("cmd", "shift", "4") else listOf("cmd", "shift", "s"),
            ),
            ShortcutItem(
                "锁屏",
                if (isMac) "⌃⌘Q" else "Win+L",
                Icons.Rounded.Lock,
                if (isMac) listOf("ctrl", "cmd", "q") else listOf("cmd", "l"),
            ),
        )
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = p.surface,
        contentColor = p.textPrimary,
    ) {
        if (isLandscape) {
            LandscapeRemoteSheetContent(
                shortcuts = shortcuts,
                clipboardEnabled = clipboardEnabled,
                media = media,
                showFnKeys = showFnKeys,
                onToggleFnKeys = { showFnKeys = !showFnKeys },
                onCombo = onCombo,
                onStartAppSwitcher = {
                    onDismiss()
                    onStartAppSwitcher()
                },
                onKeyTap = onKeyTap,
                onMedia = onMedia,
                onPushAndPasteClipboard = onPushAndPasteClipboard,
                onPullClipboard = onPullClipboard,
                onToggleOrientation = {
                    onDismiss()
                    onToggleOrientation()
                },
            )
        } else {
            PortraitRemoteSheetContent(
                shortcuts = shortcuts,
                clipboardEnabled = clipboardEnabled,
                media = media,
                pendingFileCount = pendingFileCount,
                showFnKeys = showFnKeys,
                onToggleFnKeys = { showFnKeys = !showFnKeys },
                onCombo = onCombo,
                onStartAppSwitcher = {
                    onDismiss()
                    onStartAppSwitcher()
                },
                onKeyTap = onKeyTap,
                onMedia = onMedia,
                onPushClipboard = onPushClipboard,
                onPushAndPasteClipboard = onPushAndPasteClipboard,
                onPullClipboard = onPullClipboard,
                onOpenFileTransfer = {
                    onDismiss()
                    onOpenFileTransfer()
                },
                onToggleOrientation = {
                    onDismiss()
                    onToggleOrientation()
                },
            )
        }
    }
}

@Composable
private fun LandscapeRemoteSheetContent(
    shortcuts: List<ShortcutItem>,
    clipboardEnabled: Boolean,
    media: MediaPlaybackState,
    showFnKeys: Boolean,
    onToggleFnKeys: () -> Unit,
    onCombo: (List<String>) -> Unit,
    onStartAppSwitcher: () -> Unit,
    onKeyTap: (String) -> Unit,
    onMedia: (String) -> Unit,
    onPushAndPasteClipboard: () -> Unit,
    onPullClipboard: () -> Unit,
    onToggleOrientation: () -> Unit,
) {
    val p = LocalPalmPalette.current

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .navigationBarsPadding()
            .padding(horizontal = 16.dp)
            .padding(bottom = 14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        // Compact header with Orientation toggle & optional F1-F12 drawer chip
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = "快捷与遥控",
                fontSize = 15.5.sp,
                fontWeight = FontWeight.SemiBold,
                color = p.textPrimary,
            )
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                HeaderChip(
                    icon = Icons.Rounded.ScreenRotation,
                    label = "切竖屏",
                    onClick = onToggleOrientation,
                )
                HeaderChip(
                    label = if (showFnKeys) "收起 F 键" else "F1–F12",
                    active = showFnKeys,
                    onClick = onToggleFnKeys,
                )
            }
        }

        // Streamlined 2-column dashboard: fits completely without scrolling in landscape!
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(10.dp),
            verticalAlignment = Alignment.Top,
        ) {
            // Left: 2 x 4 compact core shortcuts
            Column(
                modifier = Modifier.weight(1.12f),
                verticalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                shortcuts.chunked(4).forEach { row ->
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(7.dp),
                    ) {
                        row.forEach { item ->
                            Column(
                                modifier = Modifier
                                    .weight(1f)
                                    .height(58.dp)
                                    .clip(RoundedCornerShape(12.dp))
                                    .background(p.surfaceElevated)
                                    .border(1.dp, p.hairline, RoundedCornerShape(12.dp))
                                    .clickable {
                                        if (item.isAppSwitcher) {
                                            onStartAppSwitcher()
                                        } else {
                                            onCombo(item.keys)
                                        }
                                    }
                                    .padding(horizontal = 4.dp, vertical = 6.dp),
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.Center,
                            ) {
                                Icon(
                                    imageVector = item.icon,
                                    contentDescription = item.title,
                                    tint = p.textPrimary,
                                    modifier = Modifier.size(18.dp),
                                )
                                Spacer(Modifier.height(3.dp))
                                Text(
                                    text = item.title,
                                    fontSize = 11.5.sp,
                                    color = p.textPrimary,
                                    fontWeight = FontWeight.Medium,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                }
            }

            // Right: Compact Media + Volume/Brightness + Streamlined Clipboard
            Column(
                modifier = Modifier.weight(0.88f),
                verticalArrangement = Arrangement.spacedBy(7.dp),
            ) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(13.dp))
                        .background(p.surfaceElevated)
                        .border(1.dp, p.hairline, RoundedCornerShape(13.dp))
                        .padding(8.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    val mediaTitle = media.title?.takeIf { it.isNotBlank() }
                    val statusLine = buildString {
                        if (mediaTitle != null) {
                            append(mediaTitle)
                        } else if (media.isPlaying) {
                            append(media.appName?.takeIf { it.isNotBlank() } ?: "正在播放")
                        } else {
                            append("媒体与音量")
                        }
                        if (media.muted) {
                            append(" · 静音")
                        } else if (media.volume != null) {
                            append(" · ${media.volume}%")
                        }
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(6.dp)
                                .clip(CircleShape)
                                .background(if (media.isPlaying) p.success else p.textMuted),
                        )
                        Text(
                            text = statusLine,
                            fontSize = 11.sp,
                            color = if (media.isPlaying) p.textPrimary else p.textSecondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        MediaPill(Icons.Rounded.SkipPrevious, "上一曲", Modifier.weight(1f), height = 34.dp) { onMedia("prev") }
                        MediaPill(
                            icon = if (media.isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                            desc = if (media.isPlaying) "暂停" else "播放",
                            modifier = Modifier.weight(1.3f),
                            height = 34.dp,
                            emphasized = true,
                            active = media.isPlaying,
                        ) { onMedia("play_pause") }
                        MediaPill(Icons.Rounded.SkipNext, "下一曲", Modifier.weight(1f), height = 34.dp) { onMedia("next") }
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        MediaPill(Icons.AutoMirrored.Rounded.VolumeDown, "音量-", Modifier.weight(1f), height = 34.dp) { onMedia("vol_down") }
                        MediaPill(
                            icon = Icons.AutoMirrored.Rounded.VolumeOff,
                            desc = if (media.muted) "取消静音" else "静音",
                            modifier = Modifier.weight(1f),
                            height = 34.dp,
                            active = media.muted,
                            activeBg = p.warning.copy(alpha = 0.22f),
                            activeTint = p.warning,
                        ) { onMedia("mute") }
                        MediaPill(Icons.AutoMirrored.Rounded.VolumeUp, "音量+", Modifier.weight(1f), height = 34.dp) { onMedia("vol_up") }
                        MediaPill(Icons.Rounded.BrightnessLow, "亮度-", Modifier.weight(1f), height = 34.dp) { onMedia("bright_down") }
                        MediaPill(Icons.Rounded.BrightnessHigh, "亮度+", Modifier.weight(1f), height = 34.dp) { onMedia("bright_up") }
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        MediaPill(
                            icon = Icons.Rounded.PowerSettingsNew,
                            desc = "关闭显示器",
                            modifier = Modifier.weight(1.15f),
                            height = 34.dp,
                            label = "关闭显示器",
                        ) { onMedia("display_sleep") }
                        MediaPill(
                            icon = Icons.Rounded.LightMode,
                            desc = "唤醒屏幕",
                            modifier = Modifier.weight(0.85f),
                            height = 34.dp,
                            label = "唤醒",
                        ) { onMedia("display_wake") }
                    }
                }

                if (clipboardEnabled) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(7.dp),
                    ) {
                        ClipboardActionPill(
                            icon = Icons.Rounded.ContentPasteGo,
                            label = "粘贴到电脑",
                            emphasized = true,
                            height = 38.dp,
                            modifier = Modifier.weight(1.35f),
                            onClick = onPushAndPasteClipboard,
                        )
                        ClipboardActionPill(
                            icon = Icons.Rounded.Download,
                            label = "获取",
                            height = 38.dp,
                            modifier = Modifier.weight(0.85f),
                            onClick = onPullClipboard,
                        )
                    }
                }
            }
        }

        // Optional expandable F1-F12 & Nav keys strip
        if (showFnKeys) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(p.surfaceElevated)
                    .border(1.dp, p.hairline, RoundedCornerShape(12.dp))
                    .padding(8.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                val navKeys = listOf("home" to "Home", "end" to "End", "pgup" to "PgUp", "pgdn" to "PgDn", "del" to "Del")
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                    navKeys.forEach { (k, lbl) ->
                        FnPill(lbl, Modifier.weight(1f), height = 32.dp) { onKeyTap(k) }
                    }
                }
                (1..12).chunked(6).forEach { group ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(5.dp)) {
                        group.forEach { n ->
                            FnPill("F$n", Modifier.weight(1f), height = 32.dp) { onKeyTap("f$n") }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PortraitRemoteSheetContent(
    shortcuts: List<ShortcutItem>,
    clipboardEnabled: Boolean,
    media: MediaPlaybackState,
    pendingFileCount: Int,
    showFnKeys: Boolean,
    onToggleFnKeys: () -> Unit,
    onCombo: (List<String>) -> Unit,
    onStartAppSwitcher: () -> Unit,
    onKeyTap: (String) -> Unit,
    onMedia: (String) -> Unit,
    onPushClipboard: () -> Unit,
    onPushAndPasteClipboard: () -> Unit,
    onPullClipboard: () -> Unit,
    onOpenFileTransfer: () -> Unit,
    onToggleOrientation: () -> Unit,
) {
    val p = LocalPalmPalette.current

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState())
            .navigationBarsPadding()
            .padding(horizontal = 16.dp)
            .padding(bottom = 20.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = "快捷与遥控",
                fontSize = 17.sp,
                fontWeight = FontWeight.SemiBold,
                color = p.textPrimary,
            )
            HeaderChip(
                icon = Icons.Rounded.ScreenRotation,
                label = "横屏触控",
                onClick = onToggleOrientation,
            )
        }

        // 2 x 4 High-frequency shortcut cards
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            shortcuts.chunked(4).forEach { row ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    row.forEach { item ->
                        Column(
                            modifier = Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(14.dp))
                                .background(p.surfaceElevated)
                                .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
                                .clickable {
                                    if (item.isAppSwitcher) {
                                        onStartAppSwitcher()
                                    } else {
                                        onCombo(item.keys)
                                    }
                                }
                                .padding(vertical = 12.dp, horizontal = 6.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Icon(
                                imageVector = item.icon,
                                contentDescription = item.title,
                                tint = p.textPrimary,
                                modifier = Modifier.size(20.dp),
                            )
                            Text(item.title, fontSize = 12.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
                            Text(item.badge, fontSize = 10.sp, color = p.textMuted)
                        }
                    }
                }
            }
        }

        // Media & Display Control Deck
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(16.dp))
                .background(p.surfaceElevated)
                .border(1.dp, p.hairline, RoundedCornerShape(16.dp))
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            val hasTrack = !media.title.isNullOrBlank()
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("媒体与显示", fontSize = 12.sp, color = p.textSecondary, fontWeight = FontWeight.Medium)
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(6.dp)
                            .clip(CircleShape)
                            .background(if (media.isPlaying) p.success else p.textMuted),
                    )
                    val statusLabel = buildString {
                        if (media.isPlaying) {
                            append("正在播放")
                            if (!hasTrack && !media.appName.isNullOrBlank()) {
                                append(" · ")
                                append(media.appName)
                            }
                        } else {
                            append("已暂停")
                        }
                        if (media.muted) {
                            append(" · 已静音")
                        } else if (media.volume != null) {
                            append(" · ")
                            append(media.volume)
                            append("%")
                        }
                    }
                    Text(
                        text = statusLabel,
                        fontSize = 11.sp,
                        color = if (media.isPlaying) p.textPrimary else p.textMuted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            if (hasTrack) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(p.surface)
                        .border(1.dp, p.hairline, RoundedCornerShape(10.dp))
                        .padding(horizontal = 10.dp, vertical = 7.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Icon(
                        imageVector = Icons.Rounded.MusicNote,
                        contentDescription = null,
                        tint = if (media.isPlaying) p.accent else p.textMuted,
                        modifier = Modifier.size(16.dp),
                    )
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = media.title.orEmpty(),
                            fontSize = 12.5.sp,
                            fontWeight = FontWeight.Medium,
                            color = p.textPrimary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        val metaLine = listOfNotNull(
                            media.artist?.takeIf { it.isNotBlank() },
                            media.appName?.takeIf { it.isNotBlank() },
                        ).joinToString(" · ")
                        if (metaLine.isNotEmpty()) {
                            Text(
                                text = metaLine,
                                fontSize = 10.5.sp,
                                color = p.textMuted,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                MediaPill(Icons.Rounded.SkipPrevious, "上一曲", Modifier.weight(1f)) { onMedia("prev") }
                MediaPill(
                    icon = if (media.isPlaying) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                    desc = if (media.isPlaying) "暂停" else "播放",
                    modifier = Modifier.weight(1.3f),
                    emphasized = true,
                    active = media.isPlaying,
                    label = if (media.isPlaying) "暂停" else "播放",
                ) { onMedia("play_pause") }
                MediaPill(Icons.Rounded.SkipNext, "下一曲", Modifier.weight(1f)) { onMedia("next") }
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                MediaPill(Icons.AutoMirrored.Rounded.VolumeDown, "音量-", Modifier.weight(1f)) { onMedia("vol_down") }
                MediaPill(
                    icon = Icons.AutoMirrored.Rounded.VolumeOff,
                    desc = if (media.muted) "取消静音" else "静音",
                    modifier = Modifier.weight(1f),
                    active = media.muted,
                    activeBg = p.warning.copy(alpha = 0.22f),
                    activeTint = p.warning,
                ) { onMedia("mute") }
                MediaPill(Icons.AutoMirrored.Rounded.VolumeUp, "音量+", Modifier.weight(1f)) { onMedia("vol_up") }
                MediaPill(Icons.Rounded.BrightnessLow, "亮度-", Modifier.weight(1f)) { onMedia("bright_down") }
                MediaPill(Icons.Rounded.BrightnessHigh, "亮度+", Modifier.weight(1f)) { onMedia("bright_up") }
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                MediaPill(
                    icon = Icons.Rounded.PowerSettingsNew,
                    desc = "关闭显示器",
                    modifier = Modifier.weight(1.25f),
                    height = 42.dp,
                    label = "关闭显示器",
                ) { onMedia("display_sleep") }
                MediaPill(
                    icon = Icons.Rounded.LightMode,
                    desc = "唤醒屏幕",
                    modifier = Modifier.weight(0.95f),
                    height = 42.dp,
                    label = "唤醒屏幕",
                ) { onMedia("display_wake") }
            }
        }

        // Quick Bidirectional File Transfer entry
        ClipboardActionPill(
            icon = Icons.Rounded.SwapVert,
            label = if (pendingFileCount > 0) "文件互传（电脑发来 $pendingFileCount 个文件）" else "文件互传（手机 ↔ 电脑）",
            emphasized = pendingFileCount > 0,
            modifier = Modifier.fillMaxWidth(),
            onClick = onOpenFileTransfer,
        )

        // Clipboard Sync Deck
        if (clipboardEnabled) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                ClipboardActionPill(
                    icon = Icons.Rounded.ContentPasteGo,
                    label = "发送手机剪贴板并直接粘贴",
                    emphasized = true,
                    modifier = Modifier.fillMaxWidth(),
                    onClick = onPushAndPasteClipboard,
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    ClipboardActionPill(
                        icon = Icons.Rounded.Upload,
                        label = "仅发送剪贴板",
                        modifier = Modifier.weight(1f),
                        onClick = onPushClipboard,
                    )
                    ClipboardActionPill(
                        icon = Icons.Rounded.Download,
                        label = "获取电脑剪贴板",
                        modifier = Modifier.weight(1f),
                        onClick = onPullClipboard,
                    )
                }
            }
        }

        // Expandable Function & Navigation Keys
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(14.dp))
                .background(p.surfaceElevated)
                .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable(onClick = onToggleFnKeys),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text("功能键与导航 (F1–F12 / Home / Del)", fontSize = 12.5.sp, color = p.textSecondary, fontWeight = FontWeight.Medium)
                Icon(
                    imageVector = if (showFnKeys) Icons.Rounded.ExpandLess else Icons.Rounded.ExpandMore,
                    contentDescription = null,
                    tint = p.textSecondary,
                    modifier = Modifier.size(18.dp),
                )
            }
            if (showFnKeys) {
                val navKeys = listOf("home" to "Home", "end" to "End", "pgup" to "PgUp", "pgdn" to "PgDn", "del" to "Del")
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    navKeys.forEach { (k, lbl) ->
                        FnPill(lbl, Modifier.weight(1f)) { onKeyTap(k) }
                    }
                }
                (1..12).chunked(6).forEach { group ->
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        group.forEach { n ->
                            FnPill("F$n", Modifier.weight(1f)) { onKeyTap("f$n") }
                        }
                    }
                }
            }
        }

        Spacer(Modifier.height(4.dp))
    }
}

@Composable
private fun HeaderChip(
    label: String,
    icon: ImageVector? = null,
    active: Boolean = false,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(999.dp))
            .background(if (active) p.accentSoft else p.surfaceElevated)
            .border(1.dp, if (active) p.accent.copy(alpha = 0.5f) else p.hairline, RoundedCornerShape(999.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        if (icon != null) {
            Icon(
                imageVector = icon,
                contentDescription = label,
                tint = if (active) p.accent else p.textSecondary,
                modifier = Modifier.size(14.dp),
            )
        }
        Text(
            text = label,
            fontSize = 11.5.sp,
            fontWeight = FontWeight.Medium,
            color = if (active) p.accent else p.textSecondary,
        )
    }
}

@Composable
private fun MediaPill(
    icon: ImageVector,
    desc: String,
    modifier: Modifier = Modifier,
    height: Dp = 44.dp,
    emphasized: Boolean = false,
    active: Boolean = false,
    label: String? = null,
    activeBg: Color? = null,
    activeTint: Color? = null,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val bg = when {
        active -> activeBg ?: p.accent
        emphasized -> p.accentSoft
        else -> p.surface
    }
    val tint = when {
        active -> activeTint ?: Color.White
        emphasized -> p.accent
        else -> p.textPrimary
    }
    Row(
        modifier = modifier
            .height(height)
            .clip(RoundedCornerShape(10.dp))
            .background(bg)
            .clickable(onClick = onClick)
            .padding(horizontal = 6.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = desc,
            tint = tint,
            modifier = Modifier.size(if (height < 40.dp) 18.dp else 20.dp),
        )
        if (label != null) {
            Spacer(Modifier.width(4.dp))
            Text(
                text = label,
                fontSize = if (height < 40.dp) 11.5.sp else 12.5.sp,
                fontWeight = FontWeight.SemiBold,
                color = tint,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun ClipboardActionPill(
    icon: ImageVector,
    label: String,
    modifier: Modifier = Modifier,
    height: Dp = 46.dp,
    emphasized: Boolean = false,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val bg = if (emphasized) p.accentSoft else p.surfaceElevated
    val border = if (emphasized) p.accent.copy(alpha = 0.45f) else p.hairline
    val fg = if (emphasized) p.accent else p.textPrimary
    Row(
        modifier = modifier
            .height(height)
            .clip(RoundedCornerShape(12.dp))
            .background(bg)
            .border(1.dp, border, RoundedCornerShape(12.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        Icon(icon, contentDescription = label, tint = p.accent, modifier = Modifier.size(17.dp))
        Spacer(Modifier.size(5.dp))
        Text(
            label,
            fontSize = 12.sp,
            color = fg,
            fontWeight = if (emphasized) FontWeight.SemiBold else FontWeight.Medium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun FnPill(
    label: String,
    modifier: Modifier = Modifier,
    height: Dp = 36.dp,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    Box(
        modifier = modifier
            .height(height)
            .clip(RoundedCornerShape(9.dp))
            .background(p.surface)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, fontSize = 12.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
    }
}
