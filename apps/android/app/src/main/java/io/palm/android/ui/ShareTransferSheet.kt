package io.palm.android.ui

import android.graphics.Bitmap
import android.net.Uri
import androidx.compose.foundation.Image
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
import androidx.compose.foundation.layout.heightIn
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
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.ContentPasteGo
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.Link
import androidx.compose.material.icons.rounded.OpenInBrowser
import androidx.compose.material.icons.rounded.TextFields
import androidx.compose.material.icons.rounded.UploadFile
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.palm.android.core.ConnPhase
import io.palm.android.core.FileTransferManager
import io.palm.android.core.SharedFileMeta
import io.palm.android.ui.theme.LocalPalmPalette

sealed interface PendingSharePayload {
    data class TextOrLink(
        val rawText: String,
        val extractedUrl: String?,
        val subject: String? = null,
    ) : PendingSharePayload

    data class ImageLoading(
        val label: String = "正在处理分享的图片…",
    ) : PendingSharePayload

    data class ImageReady(
        val mime: String,
        val dataB64: String,
        val width: Int,
        val height: Int,
        val byteSize: Int,
        val preview: Bitmap?,
        val sourceUri: Uri? = null,
        val fileName: String? = null,
        val originalSize: Long = -1L,
    ) : PendingSharePayload

    data class FilesReady(
        val files: List<SharedFileMeta>,
    ) : PendingSharePayload
}

/**
 * Clean bottom sheet shown when another Android app shares a link, text, image, or any file(s) to Palm.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ShareTransferSheet(
    payload: PendingSharePayload,
    phase: ConnPhase,
    clipboardEnabled: Boolean,
    hostPaused: Boolean,
    hasFileToken: Boolean,
    onOpenUrl: (String) -> Unit,
    onSendClipboardText: (text: String, paste: Boolean) -> Unit,
    onTypeText: (String) -> Unit,
    onSendImage: (mime: String, dataB64: String, paste: Boolean) -> Unit,
    onSendFiles: (List<Uri>) -> Unit,
    onChooseComputer: () -> Unit,
    onDismiss: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val connected = phase is ConnPhase.Connected
    val hostLabel = when (phase) {
        is ConnPhase.Connected -> phase.hostName
        is ConnPhase.Connecting -> "正在连接 ${phase.label}…"
        is ConnPhase.PendingApproval -> "等待 ${phase.hostName} 确认配对…"
        is ConnPhase.Offline -> "未连接到电脑"
        is ConnPhase.Busy -> "电脑当前被占用"
        ConnPhase.Idle -> "尚未连接电脑"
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
                .padding(horizontal = 18.dp)
                .padding(bottom = 22.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            // Header + host status pill
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    val headerIcon = when (payload) {
                        is PendingSharePayload.TextOrLink ->
                            if (payload.extractedUrl != null) Icons.Rounded.Link else Icons.Rounded.TextFields
                        is PendingSharePayload.ImageLoading, is PendingSharePayload.ImageReady -> Icons.Rounded.Image
                        is PendingSharePayload.FilesReady -> Icons.Rounded.UploadFile
                    }
                    val headerTitle = when (payload) {
                        is PendingSharePayload.TextOrLink ->
                            if (payload.extractedUrl != null) "传链接到电脑" else "传文字到电脑"
                        is PendingSharePayload.ImageLoading, is PendingSharePayload.ImageReady -> "传图片到电脑"
                        is PendingSharePayload.FilesReady ->
                            if (payload.files.size > 1) "传 ${payload.files.size} 个文件到电脑" else "传文件到电脑"
                    }
                    Icon(headerIcon, contentDescription = null, tint = p.accent, modifier = Modifier.size(20.dp))
                    Text(
                        text = headerTitle,
                        fontSize = 17.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = p.textPrimary,
                    )
                }

                Row(
                    modifier = Modifier
                        .clip(RoundedCornerShape(999.dp))
                        .background(p.surfaceElevated)
                        .border(1.dp, p.hairline, RoundedCornerShape(999.dp))
                        .clickable(onClick = onChooseComputer)
                        .padding(horizontal = 10.dp, vertical = 5.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(7.dp)
                            .clip(CircleShape)
                            .background(if (connected) p.success else p.warning),
                    )
                    Text(
                        text = hostLabel,
                        fontSize = 11.5.sp,
                        color = p.textSecondary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }

            if (connected && hostPaused) {
                Text(
                    text = "电脑端当前已暂停接收控制，请先在电脑恢复后再发送。",
                    fontSize = 12.sp,
                    color = p.warning,
                )
            }

            when (payload) {
                is PendingSharePayload.TextOrLink -> {
                    val url = payload.extractedUrl
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(14.dp))
                            .background(p.surfaceElevated)
                            .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
                            .padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(4.dp),
                    ) {
                        if (!payload.subject.isNullOrBlank()) {
                            Text(
                                text = payload.subject,
                                fontSize = 12.5.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = p.textPrimary,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                        Text(
                            text = url ?: payload.rawText,
                            fontSize = 13.sp,
                            color = if (url != null) p.accent else p.textPrimary,
                            maxLines = 4,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (url != null && payload.rawText.trim() != url) {
                            Text(
                                text = "已自动提取链接（原文共 ${payload.rawText.length} 字）",
                                fontSize = 11.sp,
                                color = p.textMuted,
                            )
                        }
                    }

                    val canAct = connected && !hostPaused
                    if (url != null) {
                        Button(
                            onClick = {
                                onOpenUrl(url)
                                onDismiss()
                            },
                            enabled = canAct,
                            colors = ButtonDefaults.buttonColors(containerColor = p.accent),
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(48.dp),
                            shape = RoundedCornerShape(14.dp),
                        ) {
                            Icon(Icons.Rounded.OpenInBrowser, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("在电脑浏览器打开", fontWeight = FontWeight.SemiBold)
                        }

                        if (clipboardEnabled) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                OutlinedButton(
                                    onClick = {
                                        onSendClipboardText(url, true)
                                        onDismiss()
                                    },
                                    enabled = canAct,
                                    modifier = Modifier
                                        .weight(1f)
                                        .height(44.dp),
                                    shape = RoundedCornerShape(12.dp),
                                ) {
                                    Icon(Icons.Rounded.ContentPasteGo, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(4.dp))
                                    Text("发送并粘贴", fontSize = 13.sp)
                                }
                                OutlinedButton(
                                    onClick = {
                                        onSendClipboardText(payload.rawText, false)
                                        onDismiss()
                                    },
                                    enabled = connected,
                                    modifier = Modifier
                                        .weight(1f)
                                        .height(44.dp),
                                    shape = RoundedCornerShape(12.dp),
                                ) {
                                    Icon(Icons.Rounded.ContentCopy, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(4.dp))
                                    Text("仅复制原文", fontSize = 13.sp)
                                }
                            }
                        }
                    } else {
                        if (clipboardEnabled) {
                            Button(
                                onClick = {
                                    onSendClipboardText(payload.rawText, true)
                                    onDismiss()
                                },
                                enabled = canAct,
                                colors = ButtonDefaults.buttonColors(containerColor = p.accent),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(48.dp),
                                shape = RoundedCornerShape(14.dp),
                            ) {
                                Icon(Icons.Rounded.ContentPasteGo, contentDescription = null, modifier = Modifier.size(18.dp))
                                Spacer(Modifier.width(6.dp))
                                Text("发送并粘贴到电脑", fontWeight = FontWeight.SemiBold)
                            }
                        }

                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            if (clipboardEnabled) {
                                OutlinedButton(
                                    onClick = {
                                        onSendClipboardText(payload.rawText, false)
                                        onDismiss()
                                    },
                                    enabled = connected,
                                    modifier = Modifier
                                        .weight(1f)
                                        .height(44.dp),
                                    shape = RoundedCornerShape(12.dp),
                                ) {
                                    Icon(Icons.Rounded.ContentCopy, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(4.dp))
                                    Text("仅写入剪贴板", fontSize = 13.sp)
                                }
                            }
                            if (payload.rawText.length <= 2000) {
                                OutlinedButton(
                                    onClick = {
                                        onTypeText(payload.rawText)
                                        onDismiss()
                                    },
                                    enabled = canAct,
                                    modifier = Modifier
                                        .weight(1f)
                                        .height(44.dp),
                                    shape = RoundedCornerShape(12.dp),
                                ) {
                                    Icon(Icons.Rounded.Keyboard, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(4.dp))
                                    Text("直接键入", fontSize = 13.sp)
                                }
                            }
                        }
                    }
                }

                is PendingSharePayload.ImageLoading -> {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(vertical = 24.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.Center,
                    ) {
                        CircularProgressIndicator(modifier = Modifier.size(20.dp), strokeWidth = 2.dp, color = p.accent)
                        Spacer(Modifier.width(10.dp))
                        Text(payload.label, fontSize = 13.5.sp, color = p.textSecondary)
                    }
                }

                is PendingSharePayload.ImageReady -> {
                    val imgBitmap = remember(payload.preview) { payload.preview?.asImageBitmap() }
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(14.dp))
                            .background(p.surfaceElevated)
                            .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
                            .padding(10.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (imgBitmap != null) {
                            Image(
                                bitmap = imgBitmap,
                                contentDescription = "待发送图片预览",
                                contentScale = ContentScale.Fit,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .heightIn(max = 180.dp)
                                    .clip(RoundedCornerShape(10.dp)),
                            )
                        }
                        val kb = (payload.byteSize / 1024).coerceAtLeast(1)
                        val fmt = if (payload.mime == "image/png") "PNG" else "JPEG"
                        Text(
                            text = "${payload.width} × ${payload.height} · $fmt · ${kb} KB",
                            fontSize = 11.5.sp,
                            color = p.textSecondary,
                        )
                    }

                    if (!clipboardEnabled) {
                        Text(
                            text = "电脑端已关闭剪贴板同步，请在电脑 Palm 设置中开启后再传图片。",
                            fontSize = 12.5.sp,
                            color = p.warning,
                        )
                    } else {
                        Button(
                            onClick = {
                                onSendImage(payload.mime, payload.dataB64, true)
                                onDismiss()
                            },
                            enabled = connected && !hostPaused,
                            colors = ButtonDefaults.buttonColors(containerColor = p.accent),
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(48.dp),
                            shape = RoundedCornerShape(14.dp),
                        ) {
                            Icon(Icons.Rounded.ContentPasteGo, contentDescription = null, modifier = Modifier.size(18.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("复制并粘贴图片到电脑", fontWeight = FontWeight.SemiBold)
                        }

                        OutlinedButton(
                            onClick = {
                                onSendImage(payload.mime, payload.dataB64, false)
                                onDismiss()
                            },
                            enabled = connected,
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(44.dp),
                            shape = RoundedCornerShape(12.dp),
                        ) {
                            Icon(Icons.Rounded.ContentCopy, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("仅写入电脑剪贴板", fontSize = 13.5.sp)
                        }
                    }

                    if (payload.sourceUri != null) {
                        OutlinedButton(
                            onClick = {
                                onSendFiles(listOf(payload.sourceUri))
                                onDismiss()
                            },
                            enabled = connected && hasFileToken,
                            modifier = Modifier
                                .fillMaxWidth()
                                .height(44.dp),
                            shape = RoundedCornerShape(12.dp),
                        ) {
                            Icon(Icons.Rounded.UploadFile, contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            val origNote = if (payload.originalSize > 0L) {
                                "（${FileTransferManager.formatBytes(payload.originalSize)}）"
                            } else {
                                ""
                            }
                            Text("作为原图文件保存到电脑$origNote", fontSize = 13.sp)
                        }
                    }
                }

                is PendingSharePayload.FilesReady -> {
                    val totalSize = payload.files.mapNotNull { it.size.takeIf { s -> s >= 0L } }.sum()
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(14.dp))
                            .background(p.surfaceElevated)
                            .border(1.dp, p.hairline, RoundedCornerShape(14.dp))
                            .padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        payload.files.take(4).forEach { f ->
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Icon(
                                    imageVector = Icons.AutoMirrored.Rounded.InsertDriveFile,
                                    contentDescription = null,
                                    tint = p.accent,
                                    modifier = Modifier.size(17.dp),
                                )
                                Text(
                                    text = f.name,
                                    fontSize = 13.sp,
                                    fontWeight = FontWeight.Medium,
                                    color = p.textPrimary,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f),
                                )
                                if (f.size >= 0L) {
                                    Text(
                                        text = FileTransferManager.formatBytes(f.size),
                                        fontSize = 11.5.sp,
                                        color = p.textSecondary,
                                    )
                                }
                            }
                        }
                        if (payload.files.size > 4) {
                            Text(
                                text = "以及其余 ${payload.files.size - 4} 个文件（共 ${FileTransferManager.formatBytes(totalSize)}）",
                                fontSize = 11.5.sp,
                                color = p.textSecondary,
                            )
                        }
                    }

                    if (connected && !hasFileToken) {
                        Text(
                            text = "当前电脑端 Palm 版本较旧，请升级电脑端后使用文件直传。",
                            fontSize = 12.sp,
                            color = p.warning,
                        )
                    }

                    Button(
                        onClick = {
                            onSendFiles(payload.files.map { it.uri })
                            onDismiss()
                        },
                        enabled = connected && hasFileToken,
                        colors = ButtonDefaults.buttonColors(containerColor = p.accent),
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(48.dp),
                        shape = RoundedCornerShape(14.dp),
                    ) {
                        Icon(Icons.Rounded.UploadFile, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(6.dp))
                        Text(
                            text = if (payload.files.size > 1) {
                                "发送全部 ${payload.files.size} 个文件到电脑"
                            } else {
                                "保存到电脑下载目录"
                            },
                            fontWeight = FontWeight.SemiBold,
                        )
                    }
                }
            }

            if (!connected) {
                TextButton(
                    onClick = onChooseComputer,
                    modifier = Modifier.align(Alignment.CenterHorizontally),
                ) {
                    Text("选择或配对电脑")
                }
            }
        }
    }
}
