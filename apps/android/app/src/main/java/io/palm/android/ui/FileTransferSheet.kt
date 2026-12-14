package io.palm.android.ui

import android.net.Uri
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
import androidx.compose.material.icons.automirrored.rounded.InsertDriveFile
import androidx.compose.material.icons.automirrored.rounded.OpenInNew
import androidx.compose.material.icons.rounded.AudioFile
import androidx.compose.material.icons.rounded.CheckCircle
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.FolderZip
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.PermMedia
import androidx.compose.material.icons.rounded.PictureAsPdf
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Share
import androidx.compose.material.icons.rounded.SwapVert
import androidx.compose.material.icons.rounded.UploadFile
import androidx.compose.material.icons.rounded.VideoFile
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.palm.android.core.ActiveTransferProgress
import io.palm.android.core.ConnPhase
import io.palm.android.core.FileTransferManager
import io.palm.android.core.FileTransferUiState
import io.palm.android.core.HostFileOfferItem
import io.palm.android.core.OfferTransferState
import io.palm.android.core.TransferDirection
import io.palm.android.ui.theme.LocalPalmPalette

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FileTransferSheet(
    state: FileTransferUiState,
    phase: ConnPhase,
    hasFileToken: Boolean,
    onPickFiles: () -> Unit,
    onPickMedia: () -> Unit,
    onRefresh: () -> Unit,
    onCancelTransfer: () -> Unit,
    onDownloadOffer: (String) -> Unit,
    onDismissOffer: (String) -> Unit,
    onOpenSavedFile: (Uri, String) -> Unit,
    onShareSavedFile: (Uri, String) -> Unit,
    onChooseComputer: () -> Unit,
    onDismiss: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val connected = phase is ConnPhase.Connected
    val ready = connected && hasFileToken && state.activeTransfer == null

    val hostLabel = when (phase) {
        is ConnPhase.Connected -> phase.hostName
        is ConnPhase.Connecting -> "正在连接…"
        is ConnPhase.PendingApproval -> "等待确认…"
        else -> "未连接电脑"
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
                .navigationBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 18.dp)
                .padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            // Header
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(38.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(p.accentSoft),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.SwapVert,
                        contentDescription = null,
                        tint = p.accent,
                        modifier = Modifier.size(21.dp),
                    )
                }
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "文件互传",
                        fontSize = 17.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = p.textPrimary,
                    )
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(5.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(7.dp)
                                .clip(CircleShape)
                                .background(if (connected) p.success else p.warning),
                        )
                        Text(
                            text = if (connected && !hasFileToken) "$hostLabel · 请升级电脑端" else "$hostLabel · 局域网直传",
                            fontSize = 12.sp,
                            color = p.textSecondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                if (connected && hasFileToken) {
                    Box(
                        modifier = Modifier
                            .size(34.dp)
                            .clip(CircleShape)
                            .background(p.surfaceElevated)
                            .border(1.dp, p.hairline, CircleShape)
                            .clickable(enabled = !state.refreshing, onClick = onRefresh),
                        contentAlignment = Alignment.Center,
                    ) {
                        if (state.refreshing) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(15.dp),
                                strokeWidth = 1.8.dp,
                                color = p.accent,
                            )
                        } else {
                            Icon(
                                imageVector = Icons.Rounded.Refresh,
                                contentDescription = "刷新",
                                tint = p.textSecondary,
                                modifier = Modifier.size(17.dp),
                            )
                        }
                    }
                }
            }

            // Send Actions (Phone -> Computer)
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Button(
                    onClick = onPickFiles,
                    enabled = ready,
                    colors = ButtonDefaults.buttonColors(containerColor = p.accent),
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier
                        .weight(1.35f)
                        .height(48.dp),
                ) {
                    Icon(Icons.Rounded.UploadFile, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("选文件发给电脑", fontWeight = FontWeight.SemiBold, fontSize = 13.5.sp)
                }

                OutlinedButton(
                    onClick = onPickMedia,
                    enabled = ready,
                    shape = RoundedCornerShape(14.dp),
                    modifier = Modifier
                        .weight(0.95f)
                        .height(48.dp),
                ) {
                    Icon(Icons.Rounded.PermMedia, contentDescription = null, modifier = Modifier.size(17.dp))
                    Spacer(Modifier.width(5.dp))
                    Text("图片/视频", fontSize = 13.sp)
                }
            }

            if (!connected) {
                TextButton(
                    onClick = onChooseComputer,
                    modifier = Modifier.align(Alignment.CenterHorizontally),
                ) {
                    Text("先连接或配对电脑")
                }
            }

            // Active transfer progress card
            val active = state.activeTransfer
            if (active != null) {
                ActiveTransferCard(active = active, onCancel = onCancelTransfer)
            }

            // Incoming from Computer section
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = "电脑发来的文件",
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = p.textSecondary,
                    )
                    if (state.offers.isNotEmpty()) {
                        Text(
                            text = "${state.offers.size} 项",
                            fontSize = 11.5.sp,
                            color = p.textMuted,
                        )
                    }
                }

                if (state.offers.isEmpty()) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(14.dp))
                            .background(p.surfaceElevated)
                            .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
                            .padding(horizontal = 14.dp, vertical = 14.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        Text(
                            text = "暂无待接收文件",
                            fontSize = 13.sp,
                            fontWeight = FontWeight.Medium,
                            color = p.textPrimary,
                        )
                        Text(
                            text = "在 Mac 顶栏把文件直接拖到 Palm 图标，或点击「发送文件…」，即可秒传到手机「下载/Palm」目录。",
                            fontSize = 11.5.sp,
                            color = p.textSecondary,
                            lineHeight = 16.sp,
                        )
                    }
                } else {
                    state.offers.forEach { offer ->
                        HostOfferRow(
                            offer = offer,
                            canDownload = ready,
                            onDownload = { onDownloadOffer(offer.id) },
                            onDismiss = { onDismissOffer(offer.id) },
                            onOpen = { uri -> onOpenSavedFile(uri, offer.mime) },
                            onShare = { uri -> onShareSavedFile(uri, offer.mime) },
                        )
                    }
                }
            }

            // Recent sent files section (Phone -> Computer)
            if (state.sentHistory.isNotEmpty()) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = "已发送到电脑",
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = p.textSecondary,
                    )
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(14.dp))
                            .background(p.surfaceElevated)
                            .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        state.sentHistory.take(10).forEach { rec ->
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                Icon(
                                    imageVector = Icons.Rounded.CheckCircle,
                                    contentDescription = null,
                                    tint = p.success,
                                    modifier = Modifier.size(16.dp),
                                )
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = rec.name,
                                        fontSize = 13.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = p.textPrimary,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        text = "${FileTransferManager.formatBytes(rec.size)} · 已保存到电脑下载目录",
                                        fontSize = 11.sp,
                                        color = p.textSecondary,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ActiveTransferCard(
    active: ActiveTransferProgress,
    onCancel: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val dirLabel = if (active.direction == TransferDirection.UPLOAD) "正在发送到电脑" else "正在保存到手机"
    val idxText = if (active.totalCount > 1) " (${active.currentIndex}/${active.totalCount})" else ""
    val speedText = FileTransferManager.formatSpeed(active.bytesPerSec)
    val detail = buildString {
        append(FileTransferManager.formatBytes(active.bytesTransferred))
        if (active.totalBytes > 0L) {
            append(" / ")
            append(FileTransferManager.formatBytes(active.totalBytes))
        }
        if (speedText.isNotEmpty()) {
            append(" · ")
            append(speedText)
        }
    }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(p.accentSoft)
            .border(1.dp, p.accent.copy(alpha = 0.35f), RoundedCornerShape(14.dp))
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Column(modifier = Modifier.weight(1f)) {
                Text(
                    text = "$dirLabel$idxText",
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = p.accent,
                )
                Text(
                    text = active.fileName,
                    fontSize = 13.sp,
                    fontWeight = FontWeight.Medium,
                    color = p.textPrimary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            TextButton(onClick = onCancel) {
                Text("取消", fontSize = 12.sp, color = p.danger)
            }
        }

        if (active.fraction >= 0f) {
            LinearProgressIndicator(
                progress = { active.fraction },
                modifier = Modifier
                    .fillMaxWidth()
                    .height(6.dp)
                    .clip(RoundedCornerShape(999.dp)),
                color = p.accent,
                trackColor = p.surface,
            )
        } else {
            LinearProgressIndicator(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(6.dp)
                    .clip(RoundedCornerShape(999.dp)),
                color = p.accent,
                trackColor = p.surface,
            )
        }

        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(detail, fontSize = 11.5.sp, color = p.textSecondary)
            if (active.fraction >= 0f) {
                Text(
                    text = "${(active.fraction * 100).toInt()}%",
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = p.accent,
                )
            }
        }
    }
}

@Composable
private fun HostOfferRow(
    offer: HostFileOfferItem,
    canDownload: Boolean,
    onDownload: () -> Unit,
    onDismiss: () -> Unit,
    onOpen: (Uri) -> Unit,
    onShare: (Uri) -> Unit,
) {
    val p = LocalPalmPalette.current
    val subtitle = when (val st = offer.state) {
        is OfferTransferState.Downloading -> {
            val pct = if (st.progress >= 0f) "${(st.progress * 100).toInt()}%" else "传输中"
            "${FileTransferManager.formatBytes(offer.size)} · 下载中 $pct"
        }
        is OfferTransferState.Saved -> "${FileTransferManager.formatBytes(offer.size)} · 已保存到 ${st.locationLabel}"
        is OfferTransferState.Failed -> "${FileTransferManager.formatBytes(offer.size)} · 失败: ${st.reason}"
        OfferTransferState.Pending -> {
            val tag = if (offer.remoteStatus == "downloaded") "已下载过" else "待保存到手机"
            "${FileTransferManager.formatBytes(offer.size)} · $tag"
        }
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(p.surfaceElevated)
            .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            modifier = Modifier
                .size(36.dp)
                .clip(RoundedCornerShape(10.dp))
                .background(if (offer.state is OfferTransferState.Saved) p.success.copy(alpha = 0.14f) else p.accentSoft),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = fileIconForMime(offer.mime),
                contentDescription = null,
                tint = if (offer.state is OfferTransferState.Saved) p.success else p.accent,
                modifier = Modifier.size(20.dp),
            )
        }

        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                text = offer.name,
                fontSize = 13.5.sp,
                fontWeight = FontWeight.Medium,
                color = p.textPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = subtitle,
                fontSize = 11.5.sp,
                color = if (offer.state is OfferTransferState.Failed) p.danger else p.textSecondary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }

        when (val st = offer.state) {
            is OfferTransferState.Downloading -> {
                CircularProgressIndicator(
                    modifier = Modifier.size(20.dp),
                    strokeWidth = 2.dp,
                    color = p.accent,
                )
            }
            is OfferTransferState.Saved -> {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(9.dp))
                            .background(p.accentSoft)
                            .clickable { onOpen(st.savedUri) }
                            .padding(horizontal = 10.dp, vertical = 6.dp),
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            Icon(Icons.AutoMirrored.Rounded.OpenInNew, contentDescription = null, tint = p.accent, modifier = Modifier.size(14.dp))
                            Text("打开", fontSize = 12.sp, fontWeight = FontWeight.SemiBold, color = p.accent)
                        }
                    }
                    Box(
                        modifier = Modifier
                            .size(30.dp)
                            .clip(RoundedCornerShape(9.dp))
                            .background(p.surface)
                            .border(1.dp, p.hairline, RoundedCornerShape(9.dp))
                            .clickable { onShare(st.savedUri) },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(Icons.Rounded.Share, contentDescription = "分享", tint = p.textSecondary, modifier = Modifier.size(15.dp))
                    }
                }
            }
            OfferTransferState.Pending, is OfferTransferState.Failed -> {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(9.dp))
                            .background(if (canDownload) p.accent else p.surface)
                            .clickable(enabled = canDownload, onClick = onDownload)
                            .padding(horizontal = 11.dp, vertical = 7.dp),
                    ) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                            Icon(
                                Icons.Rounded.Download,
                                contentDescription = null,
                                tint = if (canDownload) Color.White else p.textMuted,
                                modifier = Modifier.size(14.dp),
                            )
                            Text(
                                text = if (st is OfferTransferState.Failed) "重试" else "保存",
                                fontSize = 12.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = if (canDownload) Color.White else p.textMuted,
                            )
                        }
                    }
                    Box(
                        modifier = Modifier
                            .size(28.dp)
                            .clip(CircleShape)
                            .clickable(onClick = onDismiss),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(Icons.Rounded.Close, contentDescription = "忽略", tint = p.textMuted, modifier = Modifier.size(16.dp))
                    }
                }
            }
        }
    }
}

private fun fileIconForMime(mime: String): ImageVector {
    val m = mime.lowercase()
    return when {
        m.startsWith("image/") -> Icons.Rounded.Image
        m.startsWith("video/") -> Icons.Rounded.VideoFile
        m.startsWith("audio/") -> Icons.Rounded.AudioFile
        m == "application/pdf" -> Icons.Rounded.PictureAsPdf
        m.contains("zip") || m.contains("tar") || m.contains("gzip") || m.contains("rar") || m.contains("7z") ->
            Icons.Rounded.FolderZip
        m.startsWith("text/") -> Icons.Rounded.Description
        else -> Icons.AutoMirrored.Rounded.InsertDriveFile
    }
}
