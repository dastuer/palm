package io.palm.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.palm.android.BuildConfig
import io.palm.android.core.ReleaseInfo
import io.palm.android.core.UpdateChannel
import io.palm.android.core.UpdateUiState
import io.palm.android.ui.theme.LocalPalmPalette
import java.io.File

@Composable
fun UpdateDialog(
    state: UpdateUiState,
    channel: UpdateChannel,
    onDownload: (ReleaseInfo) -> Unit,
    onCancelDownload: () -> Unit,
    onInstallApk: (File) -> Unit,
    onOpenBrowser: (String) -> Unit,
    onIgnoreVersion: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val info: ReleaseInfo = when (state) {
        is UpdateUiState.Available -> state.info
        is UpdateUiState.Downloading -> state.info
        is UpdateUiState.ReadyToInstall -> state.info
        else -> return
    }

    val isDownloading = state is UpdateUiState.Downloading
    val apkFile = (state as? UpdateUiState.ReadyToInstall)?.apkFile

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = p.surface,
        titleContentColor = p.textPrimary,
        textContentColor = p.textSecondary,
        title = {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                val titleText = when {
                    apkFile != null -> "是否安装 Palm v${info.version}？"
                    isDownloading -> "正在下载 v${info.version}"
                    else -> "发现新版本 v${info.version}"
                }
                Text(
                    text = titleText,
                    fontSize = 17.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = p.textPrimary,
                )
                if (info.isPrerelease) {
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(999.dp))
                            .background(p.accentSoft)
                            .padding(horizontal = 8.dp, vertical = 2.dp),
                    ) {
                        Text(
                            text = "预览版",
                            fontSize = 11.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = p.accent,
                        )
                    }
                }
            }
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                val sizeStr = info.assetSize?.takeIf { it > 0 }?.let { " · ${formatBytes(it)}" } ?: ""
                Text(
                    text = "当前 v${BuildConfig.VERSION_NAME} → v${info.version}（${channel.label}渠道$sizeStr）",
                    fontSize = 12.5.sp,
                    color = p.textSecondary,
                )

                if (info.notes.isNotBlank()) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(max = 220.dp)
                            .clip(RoundedCornerShape(12.dp))
                            .background(p.surfaceElevated)
                            .border(1.dp, p.hairline, RoundedCornerShape(12.dp))
                            .padding(12.dp),
                    ) {
                        Text(
                            text = info.notes,
                            fontSize = 12.5.sp,
                            lineHeight = 18.sp,
                            color = p.textPrimary,
                            modifier = Modifier.verticalScroll(rememberScrollState()),
                        )
                    }
                }

                if (state is UpdateUiState.Downloading) {
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        if (state.progress >= 0f) {
                            LinearProgressIndicator(
                                progress = { state.progress },
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(6.dp)
                                    .clip(RoundedCornerShape(999.dp)),
                                color = p.accent,
                                trackColor = p.surfaceElevated,
                            )
                            val pct = (state.progress * 100).toInt()
                            val detail = if (state.totalBytes > 0) {
                                "${formatBytes(state.downloadedBytes)} / ${formatBytes(state.totalBytes)} ($pct%)"
                            } else {
                                "$pct%"
                            }
                            Text(detail, fontSize = 12.sp, color = p.textSecondary)
                        } else {
                            LinearProgressIndicator(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(6.dp)
                                    .clip(RoundedCornerShape(999.dp)),
                                color = p.accent,
                                trackColor = p.surfaceElevated,
                            )
                            Text("正在下载安装包… ${formatBytes(state.downloadedBytes)}", fontSize = 12.sp, color = p.textSecondary)
                        }
                    }
                }

                Spacer(Modifier.height(2.dp))

                // Primary action button(s)
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    when {
                        isDownloading -> {
                            Text(
                                text = "下载完成后将提示您确认安装，可切至后台继续使用。",
                                fontSize = 12.sp,
                                color = p.textSecondary,
                            )
                            OutlinedButton(
                                onClick = onCancelDownload,
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Text("取消下载")
                            }
                        }
                        apkFile != null -> {
                            Text(
                                text = "安装包已自动下载完成，确认后将启动系统安装器完成更新。",
                                fontSize = 12.sp,
                                color = p.success,
                            )
                            Button(
                                onClick = { onInstallApk(apkFile) },
                                modifier = Modifier.fillMaxWidth(),
                                colors = ButtonDefaults.buttonColors(containerColor = p.accent, contentColor = Color.White),
                            ) {
                                Text("立即安装")
                            }
                            OutlinedButton(
                                onClick = { onOpenBrowser(info.htmlUrl) },
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Text("在浏览器打开发布页")
                            }
                        }
                        else -> {
                            if (info.downloadUrl != null) {
                                Button(
                                    onClick = { onDownload(info) },
                                    modifier = Modifier.fillMaxWidth(),
                                    colors = ButtonDefaults.buttonColors(containerColor = p.accent, contentColor = Color.White),
                                ) {
                                    Text("下载安装包")
                                }
                            }
                            OutlinedButton(
                                onClick = { onOpenBrowser(info.downloadUrl ?: info.htmlUrl) },
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Text("在浏览器打开")
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text(if (isDownloading) "后台下载" else "稍后", color = p.textSecondary)
            }
        },
        dismissButton = {
            if (!isDownloading) {
                TextButton(onClick = {
                    onIgnoreVersion(info.version)
                    onDismiss()
                }) {
                    Text("忽略此版本", color = p.textMuted)
                }
            }
        },
    )
}

@Composable
fun UpdateSourceDialog(
    currentSource: String,
    onSave: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val p = LocalPalmPalette.current
    var text by remember(currentSource) { mutableStateOf(currentSource) }
    val trimmed = text.trim()
    val valid = trimmed.isEmpty() ||
        trimmed.startsWith("https://", ignoreCase = true) ||
        trimmed.startsWith("http://", ignoreCase = true)

    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = p.surface,
        titleContentColor = p.textPrimary,
        textContentColor = p.textSecondary,
        title = {
            Text("自定义更新源", fontSize = 17.sp, fontWeight = FontWeight.SemiBold, color = p.textPrimary)
        },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = "留空默认使用 GitHub 官方。可填 GitHub 下载加速镜像前缀（如 https://ghfast.top/）或自定义更新清单 JSON 地址。",
                    fontSize = 12.5.sp,
                    color = p.textSecondary,
                )
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it },
                    placeholder = { Text("https://ghfast.top/ 或清单 JSON URL") },
                    singleLine = true,
                    isError = !valid,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (!valid) {
                    Text(
                        text = "请输入以 https:// 或 http:// 开头的地址，或留空恢复默认",
                        fontSize = 11.5.sp,
                        color = p.danger,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = valid,
                onClick = {
                    onSave(trimmed)
                    onDismiss()
                },
            ) {
                Text("保存", color = if (valid) p.accent else p.textMuted)
            }
        },
        dismissButton = {
            Row {
                if (trimmed.isNotEmpty()) {
                    TextButton(onClick = {
                        onSave("")
                        onDismiss()
                    }) {
                        Text("恢复默认", color = p.textSecondary)
                    }
                }
                TextButton(onClick = onDismiss) {
                    Text("取消", color = p.textMuted)
                }
            }
        },
    )
}

private fun formatBytes(bytes: Long): String {
    if (bytes < 1024L) return "$bytes B"
    val kb = bytes / 1024.0
    if (kb < 1024.0) return String.format("%.1f KB", kb)
    val mb = kb / 1024.0
    return String.format("%.1f MB", mb)
}
