package io.palm.android.ui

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
import androidx.compose.material.icons.rounded.Lock
import androidx.compose.material.icons.rounded.MusicNote
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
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
    onDismiss: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var showFnKeys by remember { mutableStateOf(false) }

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
                if (isMac) "⌘Tab 步进" else "Alt+Tab",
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
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .navigationBarsPadding()
                .padding(horizontal = 16.dp)
                .padding(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Text(
                text = "快捷与遥控",
                fontSize = 17.sp,
                fontWeight = FontWeight.SemiBold,
                color = p.textPrimary,
            )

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
                                            onDismiss()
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
                    Text("媒体与亮度", fontSize = 12.sp, color = p.textSecondary, fontWeight = FontWeight.Medium)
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
            }

            // Quick Bidirectional File Transfer entry
            ClipboardActionPill(
                icon = Icons.Rounded.SwapVert,
                label = if (pendingFileCount > 0) "文件互传（电脑发来 $pendingFileCount 个文件）" else "文件互传（手机 ↔ 电脑）",
                emphasized = pendingFileCount > 0,
                modifier = Modifier.fillMaxWidth(),
                onClick = {
                    onDismiss()
                    onOpenFileTransfer()
                },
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
                        .clickable { showFnKeys = !showFnKeys },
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
}

@Composable
private fun MediaPill(
    icon: ImageVector,
    desc: String,
    modifier: Modifier = Modifier,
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
            .height(44.dp)
            .clip(RoundedCornerShape(12.dp))
            .background(bg)
            .clickable(onClick = onClick)
            .padding(horizontal = 8.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = desc,
            tint = tint,
            modifier = Modifier.size(20.dp),
        )
        if (label != null) {
            Spacer(Modifier.width(4.dp))
            Text(
                text = label,
                fontSize = 12.5.sp,
                fontWeight = FontWeight.SemiBold,
                color = tint,
            )
        }
    }
}

@Composable
private fun ClipboardActionPill(
    icon: ImageVector,
    label: String,
    modifier: Modifier = Modifier,
    emphasized: Boolean = false,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val bg = if (emphasized) p.accentSoft else p.surfaceElevated
    val border = if (emphasized) p.accent.copy(alpha = 0.45f) else p.hairline
    val fg = if (emphasized) p.accent else p.textPrimary
    Row(
        modifier = modifier
            .height(46.dp)
            .clip(RoundedCornerShape(14.dp))
            .background(bg)
            .border(1.dp, border, RoundedCornerShape(14.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center,
    ) {
        Icon(icon, contentDescription = label, tint = p.accent, modifier = Modifier.size(18.dp))
        Spacer(Modifier.size(6.dp))
        Text(
            label,
            fontSize = 12.5.sp,
            color = fg,
            fontWeight = if (emphasized) FontWeight.SemiBold else FontWeight.Medium,
        )
    }
}

@Composable
private fun FnPill(label: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val p = LocalPalmPalette.current
    Box(
        modifier = modifier
            .height(36.dp)
            .clip(RoundedCornerShape(9.dp))
            .background(p.surface)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, fontSize = 12.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
    }
}
