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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.DeleteOutline
import androidx.compose.material.icons.rounded.Lan
import androidx.compose.material.icons.rounded.LinkOff
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material.icons.rounded.WifiFind
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.palm.android.core.ConnPhase
import io.palm.android.core.DiscoveredHost
import io.palm.android.core.PairUriParser
import io.palm.android.core.PairedHost
import io.palm.android.core.ParsedPairTarget
import io.palm.android.ui.theme.LocalPalmPalette

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConnectSheet(
    phase: ConnPhase,
    scanning: Boolean,
    discovered: List<DiscoveredHost>,
    pairedHosts: List<PairedHost>,
    onSelectDiscovered: (DiscoveredHost) -> Unit,
    onSelectPaired: (PairedHost) -> Unit,
    onRemovePaired: (PairedHost) -> Unit,
    onManualTarget: (ParsedPairTarget) -> Unit,
    onSubmitCode: (String) -> Unit,
    onCancelPending: () -> Unit,
    onDisconnect: () -> Unit,
    onScanQr: () -> Unit,
    onDismiss: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var showManual by remember { mutableStateOf(false) }
    var manualInput by remember { mutableStateOf("") }
    var manualError by remember { mutableStateOf<String?>(null) }
    var showCodeInput by remember { mutableStateOf(false) }
    var codeInput by remember { mutableStateOf("") }
    var armedDeleteId by remember { mutableStateOf<String?>(null) }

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
            if (phase is ConnPhase.PendingApproval) {
                // AirDrop-style confirmation card!
                Text(
                    text = "等待电脑确认配对",
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = p.textPrimary,
                )
                Text(
                    text = "请在「${phase.hostName}」右上角 Palm 菜单栏中核对下方 6 位配对码，并点击「允许连接」。",
                    fontSize = 13.5.sp,
                    color = p.textSecondary,
                )
                val formatted = if (phase.code.length == 6) {
                    "${phase.code.substring(0, 3)} ${phase.code.substring(3)}"
                } else {
                    phase.code
                }
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(16.dp))
                        .background(p.surfaceElevated)
                        .border(1.dp, p.accent.copy(alpha = 0.45f), RoundedCornerShape(16.dp))
                        .padding(vertical = 18.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = formatted,
                        fontSize = 30.sp,
                        fontWeight = FontWeight.Bold,
                        fontFamily = FontFamily.Monospace,
                        letterSpacing = 4.sp,
                        color = p.textPrimary,
                    )
                }

                if (showCodeInput) {
                    OutlinedTextField(
                        value = codeInput,
                        onValueChange = { codeInput = it.filter(Char::isDigit).take(6) },
                        label = { Text("输入电脑端显示的 6 位配对码") },
                        singleLine = true,
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Button(
                        onClick = { onSubmitCode(codeInput) },
                        enabled = codeInput.length == 6,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text("提交配对码")
                    }
                } else {
                    TextButton(
                        onClick = { showCodeInput = true },
                        modifier = Modifier.align(Alignment.CenterHorizontally),
                    ) {
                        Text("也可以手动输入电脑上的配对码")
                    }
                }

                OutlinedButton(
                    onClick = onCancelPending,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("取消配对")
                }
                return@ModalBottomSheet
            }

            // Header
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = "连接电脑",
                    fontSize = 18.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = p.textPrimary,
                )
                if (phase is ConnPhase.Connected) {
                    TextButton(onClick = {
                        onDisconnect()
                        onDismiss()
                    }) {
                        Icon(Icons.Rounded.LinkOff, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.size(4.dp))
                        Text("断开当前")
                    }
                }
            }

            val pairedIds = remember(pairedHosts) { pairedHosts.mapTo(HashSet()) { it.serverId } }
            val nearbyNew = remember(discovered, pairedIds) {
                discovered.filter { it.serverId !in pairedIds }
            }

            // Section 1 (when already paired): Paired computers with live mDNS online status
            if (pairedHosts.isNotEmpty()) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text("已配对电脑", fontSize = 12.5.sp, color = p.textSecondary, fontWeight = FontWeight.Medium)
                        if (scanning && nearbyNew.isEmpty()) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(11.dp),
                                strokeWidth = 1.5.dp,
                                color = p.accent,
                            )
                        }
                    }
                    pairedHosts.forEach { host ->
                        val isActive = phase is ConnPhase.Connected && phase.serverId == host.serverId
                        val onlineHost = discovered.firstOrNull { it.serverId == host.serverId }
                        HostCardRow(
                            title = onlineHost?.displayName ?: host.name,
                            subtitle = onlineHost?.address ?: host.address,
                            badge = when {
                                isActive -> "已连接"
                                onlineHost != null -> "局域网在线"
                                else -> "上次连接"
                            },
                            badgeColor = when {
                                isActive || onlineHost != null -> p.success
                                else -> p.textMuted
                            },
                            highlighted = isActive,
                            trailing = {
                                if (armedDeleteId == host.serverId) {
                                    TextButton(onClick = {
                                        armedDeleteId = null
                                        onRemovePaired(host)
                                    }) {
                                        Text("确认移除", color = p.danger, fontSize = 12.sp)
                                    }
                                } else {
                                    IconButton(
                                        onClick = { armedDeleteId = host.serverId },
                                        modifier = Modifier.size(32.dp),
                                    ) {
                                        Icon(
                                            Icons.Rounded.DeleteOutline,
                                            contentDescription = "移除配对",
                                            tint = p.textMuted,
                                            modifier = Modifier.size(18.dp),
                                        )
                                    }
                                }
                            },
                            onClick = {
                                when {
                                    isActive -> onDismiss()
                                    onlineHost != null -> onSelectDiscovered(onlineHost)
                                    else -> onSelectPaired(host)
                                }
                            },
                        )
                    }
                }
            }

            // Section 2: Unpaired nearby computers via mDNS (or full discovery prompt on first use)
            if (pairedHosts.isEmpty() || nearbyNew.isNotEmpty()) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Icon(Icons.Rounded.WifiFind, contentDescription = null, tint = p.accent, modifier = Modifier.size(16.dp))
                        Text(
                            text = if (pairedHosts.isEmpty()) "附近电脑（同局域网自动发现）" else "附近新电脑",
                            fontSize = 12.5.sp,
                            color = p.textSecondary,
                            fontWeight = FontWeight.Medium,
                        )
                        if (scanning) {
                            CircularProgressIndicator(
                                modifier = Modifier.size(12.dp),
                                strokeWidth = 1.6.dp,
                                color = p.accent,
                            )
                        }
                    }

                    if (nearbyNew.isEmpty()) {
                        Box(
                            modifier = Modifier
                                .fillMaxWidth()
                                .clip(RoundedCornerShape(14.dp))
                                .background(p.surfaceElevated.copy(alpha = 0.6f))
                                .padding(14.dp),
                        ) {
                            Text(
                                text = "正在扫描局域网中的 Palm 电脑… 请确保手机与电脑连在同一 Wi-Fi，且电脑已运行 Palm。",
                                fontSize = 12.5.sp,
                                color = p.textMuted,
                            )
                        }
                    } else {
                        nearbyNew.forEach { host ->
                            val isActive = phase is ConnPhase.Connected && phase.serverId == host.serverId
                            HostCardRow(
                                title = host.displayName,
                                subtitle = host.address,
                                badge = if (isActive) "已连接" else "轻点配对",
                                badgeColor = if (isActive) p.success else p.accent,
                                highlighted = isActive,
                                onClick = { onSelectDiscovered(host) },
                            )
                        }
                    }
                }
            }

            // Manual address entry (collapsible)
            if (showManual) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = manualInput,
                        onValueChange = {
                            manualInput = it
                            manualError = null
                        },
                        label = { Text("电脑地址或配对链接") },
                        placeholder = { Text("例如 192.168.1.10:8787 或 palm://pair?…") },
                        singleLine = true,
                        isError = manualError != null,
                        supportingText = manualError?.let { err -> { Text(err) } },
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Button(
                        onClick = {
                            val target = PairUriParser.parse(manualInput)
                            if (target == null) {
                                manualError = "请输入有效的 ip:port 或配对链接"
                            } else {
                                onManualTarget(target)
                            }
                        },
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text("连接")
                    }
                }
            }

            // Bottom quick action buttons
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Button(
                    onClick = {
                        onDismiss()
                        onScanQr()
                    },
                    modifier = Modifier
                        .weight(1f)
                        .height(46.dp),
                    shape = RoundedCornerShape(14.dp),
                    colors = ButtonDefaults.buttonColors(containerColor = p.accent, contentColor = Color.White),
                ) {
                    Icon(Icons.Rounded.QrCodeScanner, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.size(6.dp))
                    Text("扫码配对", fontWeight = FontWeight.Medium)
                }

                OutlinedButton(
                    onClick = { showManual = !showManual },
                    modifier = Modifier
                        .weight(1f)
                        .height(46.dp),
                    shape = RoundedCornerShape(14.dp),
                ) {
                    Icon(Icons.Rounded.Lan, contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.size(6.dp))
                    Text(if (showManual) "收起输入" else "手动输入")
                }
            }
        }
    }
}

@Composable
private fun HostCardRow(
    title: String,
    subtitle: String,
    badge: String,
    badgeColor: Color,
    highlighted: Boolean,
    trailing: (@Composable () -> Unit)? = null,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val shape = RoundedCornerShape(14.dp)
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(p.surfaceElevated)
            .border(
                width = if (highlighted) 1.5.dp else 1.dp,
                color = if (highlighted) p.accent else p.hairline,
                shape = shape,
            )
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Box(
            modifier = Modifier
                .size(36.dp)
                .clip(CircleShape)
                .background(if (highlighted) p.accentSoft else p.surface),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = Icons.Rounded.Computer,
                contentDescription = null,
                tint = if (highlighted) p.accent else p.textSecondary,
                modifier = Modifier.size(19.dp),
            )
        }

        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, fontSize = 14.5.sp, fontWeight = FontWeight.SemiBold, color = p.textPrimary)
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Box(
                    modifier = Modifier
                        .size(6.dp)
                        .clip(CircleShape)
                        .background(badgeColor),
                )
                Text(badge, fontSize = 11.5.sp, color = badgeColor, fontWeight = FontWeight.Medium)
                Text("· $subtitle", fontSize = 11.5.sp, color = p.textMuted)
            }
        }

        trailing?.invoke()
    }
}
