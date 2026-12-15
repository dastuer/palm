package io.palm.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import io.palm.android.BuildConfig
import io.palm.android.core.AppPrefs
import io.palm.android.core.HostPrefsState
import io.palm.android.core.OrientationMode
import io.palm.android.core.ThemeMode
import io.palm.android.core.ThreeFingerTapAction
import io.palm.android.core.UpdateChannel
import io.palm.android.core.UpdateUiState
import io.palm.android.ui.theme.LocalPalmPalette
import kotlin.math.roundToInt

private data class GestureOptionGroup(
    val title: String,
    val items: List<Pair<String, String>>,
)

private val GESTURE_OPTION_GROUPS = listOf(
    GestureOptionGroup(
        title = "窗口与应用",
        items = listOf(
            "mission_control" to "调度中心",
            "app_expose" to "应用窗口",
            "app_switcher" to "交互式切应用",
            "app_prev" to "上一个应用",
            "app_next" to "下一个应用",
        ),
    ),
    GestureOptionGroup(
        title = "桌面与浏览",
        items = listOf(
            "space_left" to "左侧桌面",
            "space_right" to "右侧桌面",
            "page_back" to "页面后退",
            "page_forward" to "页面前进",
        ),
    ),
    GestureOptionGroup(
        title = "系统与效率",
        items = listOf(
            "look_up" to "查询与预览",
            "show_desktop" to "显示桌面",
            "screenshot" to "区域截屏",
            "lock_screen" to "锁定屏幕",
            "display_sleep" to "关闭显示器",
        ),
    ),
)

private val GESTURE_OPTION_LABELS: Map<String, String> =
    GESTURE_OPTION_GROUPS.flatMap { it.items }.toMap() + ("none" to "无动作")

data class HostPrefsPatch(
    val naturalScroll: Boolean? = null,
    val g3Up: String? = null,
    val g3Down: String? = null,
    val g3Left: String? = null,
    val g3Right: String? = null,
)

@Composable
fun SettingsScreen(
    prefs: AppPrefs,
    hostPrefs: HostPrefsState,
    isConnected: Boolean,
    updateState: UpdateUiState,
    onUpdatePrefs: ((AppPrefs) -> AppPrefs) -> Unit,
    onUpdateHostPrefs: (HostPrefsPatch) -> Unit,
    onOpenSystemGestureSettings: () -> Unit,
    onCheckUpdates: () -> Unit,
    onOpenUpdateDialog: () -> Unit,
    onBack: () -> Unit,
) {
    val p = LocalPalmPalette.current
    var showSourceDialog by remember { mutableStateOf(false) }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(p.canvas)
            .displayCutoutPadding()
            .statusBarsPadding()
            .navigationBarsPadding(),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        // Top bar
        Row(
            modifier = Modifier
                .widthIn(max = 680.dp)
                .fillMaxWidth()
                .padding(horizontal = 8.dp, vertical = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(onClick = onBack) {
                Icon(Icons.AutoMirrored.Rounded.ArrowBack, contentDescription = "返回", tint = p.textPrimary)
            }
            Text(
                text = "设置",
                fontSize = 19.sp,
                fontWeight = FontWeight.SemiBold,
                color = p.textPrimary,
            )
        }

        Column(
            modifier = Modifier
                .widthIn(max = 680.dp)
                .fillMaxWidth()
                .weight(1f)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 16.dp, vertical = 6.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp),
        ) {
            SettingsCard("触控手感") {
                SliderRow(
                    title = "指针灵敏度",
                    valueLabel = String.format("%.1f×", prefs.sensitivity),
                    value = prefs.sensitivity,
                    range = 0.3f..3.0f,
                    onChange = { v -> onUpdatePrefs { it.copy(sensitivity = (v * 10).roundToInt() / 10f) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "指针加速曲线",
                    subtitle = "慢滑精细瞄准，快甩轻松跨越整屏（对齐 MacBook）",
                    checked = prefs.acceleration,
                    onChecked = { v -> onUpdatePrefs { it.copy(acceleration = v) } },
                )
                SettingsDivider()
                SliderRow(
                    title = "双指滚动速度",
                    valueLabel = String.format("%.1f×", prefs.scrollSpeed),
                    value = prefs.scrollSpeed,
                    range = 0.3f..3.0f,
                    onChange = { v -> onUpdatePrefs { it.copy(scrollSpeed = (v * 10).roundToInt() / 10f) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "自然滚动",
                    subtitle = if (isConnected) "内容跟随手指方向滚动（同步至电脑）" else "连接电脑后可同步此设置",
                    checked = hostPrefs.naturalScroll,
                    enabled = isConnected,
                    onChecked = { v -> onUpdateHostPrefs(HostPrefsPatch(naturalScroll = v)) },
                )
            }

            SettingsCard("手势与按键") {
                SwitchRow(
                    title = "轻点点击",
                    subtitle = "单指轻点左键，双指轻点右键，快速连点支持双击/三击",
                    checked = prefs.tapToClick,
                    onChecked = { v -> onUpdatePrefs { it.copy(tapToClick = v) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "轻点两下拖移",
                    subtitle = "快速轻点第二下并按住滑动即可拖拽（MacBook 同款）",
                    checked = prefs.tapAndDrag,
                    onChecked = { v -> onUpdatePrefs { it.copy(tapAndDrag = v) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "长按拖拽",
                    subtitle = "单指按住片刻后拖动窗口或选区",
                    checked = prefs.longPressDrag,
                    onChecked = { v -> onUpdatePrefs { it.copy(longPressDrag = v) } },
                )
                if (prefs.longPressDrag) {
                    SettingsDivider()
                    SliderRow(
                        title = "长按触发时间",
                        valueLabel = "${prefs.longPressMs} ms",
                        value = prefs.longPressMs.toFloat(),
                        range = 250f..750f,
                        onChange = { v ->
                            val snapped = ((v / 25f).roundToInt() * 25).coerceIn(250, 750)
                            onUpdatePrefs { it.copy(longPressMs = snapped) }
                        },
                    )
                }
                SettingsDivider()
                SwitchRow(
                    title = "横屏底栏手势轨",
                    subtitle = "仅横屏生效：在底栏左右键之间显示单指四向手势轨（轻点打开交互式应用切换）",
                    checked = prefs.showGestureBar,
                    onChecked = { v -> onUpdatePrefs { it.copy(showGestureBar = v) } },
                )
                SettingsDivider()
                ThreeFingerTapSelectorRow(
                    selected = prefs.threeFingerTapAction,
                    onSelect = { action -> onUpdatePrefs { it.copy(threeFingerTapAction = action) } },
                )
                SettingsDivider()
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(onClick = onOpenSystemGestureSettings)
                        .padding(vertical = 11.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            "关闭手机系统三指截屏 / 分屏",
                            fontSize = 14.5.sp,
                            color = p.textPrimary,
                            fontWeight = FontWeight.Medium,
                        )
                        Text(
                            "如需原生三指触控，可前往手机系统设置关闭三指截屏与三指分屏",
                            fontSize = 12.sp,
                            color = p.textSecondary,
                        )
                    }
                    Text("去设置", fontSize = 13.sp, color = p.accent, fontWeight = FontWeight.Medium)
                }
                SettingsDivider()
                SwitchRow(
                    title = "双指捏合缩放",
                    subtitle = "双指相向捏合或张开时缩放页面（关闭后双指仅用于滚动）",
                    checked = prefs.pinchToZoom,
                    onChecked = { v -> onUpdatePrefs { it.copy(pinchToZoom = v) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "显示底部左右键条",
                    subtitle = "在触控板下方显示紧凑的左/右键按压条（支持按住拖拽；中键可在三指轻点中设置）",
                    checked = prefs.showClickBar,
                    onChecked = { v -> onUpdatePrefs { it.copy(showClickBar = v) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "实体音量键控制电脑音量",
                    subtitle = "连接电脑时，直接按手机侧边音量键调节电脑音量（支持长按连发）",
                    checked = prefs.volumeKeysControlHost,
                    onChecked = { v -> onUpdatePrefs { it.copy(volumeKeysControlHost = v) } },
                )
            }

            SettingsCard("三指手势（同步至电脑）") {
                GestureDropdownRow("三指上滑", hostPrefs.g3Up, isConnected) {
                    onUpdateHostPrefs(HostPrefsPatch(g3Up = it))
                }
                SettingsDivider()
                GestureDropdownRow("三指下滑", hostPrefs.g3Down, isConnected) {
                    onUpdateHostPrefs(HostPrefsPatch(g3Down = it))
                }
                SettingsDivider()
                GestureDropdownRow("三指左滑", hostPrefs.g3Left, isConnected) {
                    onUpdateHostPrefs(HostPrefsPatch(g3Left = it))
                }
                SettingsDivider()
                GestureDropdownRow("三指右滑", hostPrefs.g3Right, isConnected) {
                    onUpdateHostPrefs(HostPrefsPatch(g3Right = it))
                }
            }

            SettingsCard("体验与外观") {
                OrientationSelectorRow(
                    selected = prefs.orientationMode,
                    onSelect = { m -> onUpdatePrefs { it.copy(orientationMode = m) } },
                )
                SettingsDivider()
                ThemeSelectorRow(
                    selected = prefs.themeMode,
                    onSelect = { m -> onUpdatePrefs { it.copy(themeMode = m) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "震动触觉反馈",
                    subtitle = "点击、拖拽激活与三指手势时给出细腻轻震",
                    checked = prefs.hapticsEnabled,
                    onChecked = { v -> onUpdatePrefs { it.copy(hapticsEnabled = v) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "连接时保持屏幕常亮",
                    subtitle = "防止作为触控板使用时手机自动锁屏断连",
                    checked = prefs.keepScreenOn,
                    onChecked = { v -> onUpdatePrefs { it.copy(keepScreenOn = v) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "沉浸全屏防误触",
                    subtitle = "触控时隐藏状态栏与导航栏，减少边缘误触系统手势",
                    checked = prefs.immersiveFullscreen,
                    onChecked = { v -> onUpdatePrefs { it.copy(immersiveFullscreen = v) } },
                )
            }

            SettingsCard("应用更新") {
                UpdateChannelSelectorRow(
                    selected = prefs.updateChannel,
                    onSelect = { ch -> onUpdatePrefs { it.copy(updateChannel = ch) } },
                )
                SettingsDivider()
                SwitchRow(
                    title = "自动检查并下载更新",
                    subtitle = "发现新版本后自动在后台下载，完成后提示安装",
                    checked = prefs.autoCheckUpdates,
                    onChecked = { v -> onUpdatePrefs { it.copy(autoCheckUpdates = v) } },
                )
                SettingsDivider()
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable { showSourceDialog = true }
                        .padding(vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        Text(
                            "更新源",
                            fontSize = 15.sp,
                            color = p.textPrimary,
                            fontWeight = FontWeight.Medium,
                        )
                        Text(
                            text = if (prefs.updateSource.isBlank()) {
                                "GitHub 官方（可配置下载加速镜像或自定义清单）"
                            } else {
                                prefs.updateSource
                            },
                            fontSize = 12.sp,
                            color = p.textSecondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                    Text(
                        text = if (prefs.updateSource.isBlank()) "官方" else "自定义",
                        fontSize = 13.sp,
                        color = p.accent,
                        fontWeight = FontWeight.Medium,
                    )
                }
                SettingsDivider()
                CheckUpdateRow(
                    channel = prefs.updateChannel,
                    state = updateState,
                    onCheck = onCheckUpdates,
                    onOpenUpdate = onOpenUpdateDialog,
                )
            }

            Text(
                text = "Palm v${BuildConfig.VERSION_NAME} · Protocol v2",
                fontSize = 12.sp,
                color = p.textMuted,
                modifier = Modifier
                    .align(Alignment.CenterHorizontally)
                    .padding(vertical = 8.dp),
            )
            Spacer(Modifier.height(12.dp))
        }
    }

    if (showSourceDialog) {
        UpdateSourceDialog(
            currentSource = prefs.updateSource,
            onSave = { src -> onUpdatePrefs { it.copy(updateSource = src) } },
            onDismiss = { showSourceDialog = false },
        )
    }
}

@Composable
private fun SettingsCard(
    title: String,
    content: @Composable ColumnScope.() -> Unit,
) {
    val p = LocalPalmPalette.current
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            text = title,
            fontSize = 12.5.sp,
            fontWeight = FontWeight.SemiBold,
            color = p.textSecondary,
            modifier = Modifier.padding(start = 4.dp),
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .clip(RoundedCornerShape(18.dp))
                .background(p.surface)
                .border(1.dp, p.hairline, RoundedCornerShape(18.dp))
                .padding(horizontal = 16.dp, vertical = 6.dp),
            content = content,
        )
    }
}

@Composable
private fun SettingsDivider() {
    HorizontalDivider(color = LocalPalmPalette.current.hairline, thickness = 1.dp)
}

@Composable
private fun SwitchRow(
    title: String,
    subtitle: String? = null,
    checked: Boolean,
    enabled: Boolean = true,
    onChecked: (Boolean) -> Unit,
) {
    val p = LocalPalmPalette.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                title,
                fontSize = 15.sp,
                color = if (enabled) p.textPrimary else p.textMuted,
                fontWeight = FontWeight.Medium,
            )
            if (subtitle != null) {
                Text(subtitle, fontSize = 12.sp, color = p.textSecondary)
            }
        }
        Switch(checked = checked, onCheckedChange = onChecked, enabled = enabled)
    }
}

@Composable
private fun SliderRow(
    title: String,
    valueLabel: String,
    value: Float,
    range: ClosedFloatingPointRange<Float>,
    onChange: (Float) -> Unit,
) {
    val p = LocalPalmPalette.current
    Column(modifier = Modifier.padding(top = 10.dp, bottom = 4.dp)) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(title, fontSize = 15.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
            Text(valueLabel, fontSize = 13.sp, color = p.accent, fontWeight = FontWeight.SemiBold)
        }
        Slider(
            value = value,
            onValueChange = onChange,
            valueRange = range,
            colors = SliderDefaults.colors(
                thumbColor = p.accent,
                activeTrackColor = p.accent,
                inactiveTrackColor = p.surfaceElevated,
            ),
        )
    }
}

@Composable
private fun GestureDropdownRow(
    title: String,
    currentValue: String,
    enabled: Boolean,
    onSelect: (String) -> Unit,
) {
    val p = LocalPalmPalette.current
    var showPicker by remember { mutableStateOf(false) }
    val currentLabel = GESTURE_OPTION_LABELS[currentValue] ?: "无动作"

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled) { showPicker = true }
            .padding(vertical = 13.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.SpaceBetween,
    ) {
        Text(title, fontSize = 15.sp, color = if (enabled) p.textPrimary else p.textMuted, fontWeight = FontWeight.Medium)
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Text(currentLabel, fontSize = 13.5.sp, color = if (enabled) p.accent else p.textMuted)
            Icon(
                Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                contentDescription = null,
                tint = if (enabled) p.textMuted else p.hairline,
                modifier = Modifier.size(18.dp),
            )
        }
    }

    if (showPicker) {
        GestureActionPickerDialog(
            title = title,
            selectedId = currentValue,
            onSelect = { id ->
                showPicker = false
                onSelect(id)
            },
            onDismiss = { showPicker = false },
        )
    }
}

@Composable
private fun GestureActionPickerDialog(
    title: String,
    selectedId: String,
    onSelect: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val config = LocalConfiguration.current
    val columns = if (config.screenWidthDp >= 520) 3 else 2
    val maxDialogHeight = minOf((config.screenHeightDp * 0.86f).dp, 680.dp)
    val shape = RoundedCornerShape(22.dp)

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth(0.92f)
                .widthIn(max = 520.dp)
                .heightIn(max = maxDialogHeight)
                .clip(shape)
                .background(p.surface)
                .border(1.dp, p.hairline, shape)
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(title, fontSize = 16.sp, fontWeight = FontWeight.SemiBold, color = p.textPrimary)
                IconButton(onClick = onDismiss, modifier = Modifier.size(30.dp)) {
                    Icon(
                        Icons.Rounded.Close,
                        contentDescription = "关闭",
                        tint = p.textSecondary,
                        modifier = Modifier.size(18.dp),
                    )
                }
            }

            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(11.dp),
            ) {
                GESTURE_OPTION_GROUPS.forEach { group ->
                    Column(verticalArrangement = Arrangement.spacedBy(7.dp)) {
                        Text(
                            group.title,
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = p.textMuted,
                            modifier = Modifier.padding(start = 2.dp),
                        )
                        group.items.chunked(columns).forEach { rowItems ->
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                rowItems.forEach { (id, label) ->
                                    GestureOptionChip(
                                        label = label,
                                        selected = selectedId == id,
                                        onClick = { onSelect(id) },
                                        modifier = Modifier.weight(1f),
                                    )
                                }
                                repeat(columns - rowItems.size) {
                                    Spacer(modifier = Modifier.weight(1f))
                                }
                            }
                        }
                    }
                }

                GestureOptionChip(
                    label = "无动作",
                    selected = selectedId == "none" || selectedId.isEmpty(),
                    onClick = { onSelect("none") },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }
    }
}

@Composable
private fun GestureOptionChip(
    label: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(10.dp))
            .background(if (selected) p.accentSoft else p.surfaceElevated)
            .border(
                width = 1.dp,
                color = if (selected) p.accent else p.hairline,
                shape = RoundedCornerShape(10.dp),
            )
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp, Alignment.CenterHorizontally),
    ) {
        if (selected) {
            Icon(
                Icons.Rounded.Check,
                contentDescription = null,
                tint = p.accent,
                modifier = Modifier.size(14.dp),
            )
        }
        Text(
            label,
            fontSize = 13.sp,
            color = if (selected) p.accent else p.textPrimary,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun ThreeFingerTapSelectorRow(
    selected: ThreeFingerTapAction,
    onSelect: (ThreeFingerTapAction) -> Unit,
) {
    val p = LocalPalmPalette.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text("三指轻点", fontSize = 15.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
            Text(
                "「查询与预览」仅支持 macOS（查词典 / 预览链接）",
                fontSize = 12.sp,
                color = p.textSecondary,
            )
        }
        ThreeFingerTapAction.entries.chunked(2).forEach { rowItems ->
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                rowItems.forEach { action ->
                    GestureOptionChip(
                        label = action.label,
                        selected = selected == action,
                        onClick = { onSelect(action) },
                        modifier = Modifier.weight(1f),
                    )
                }
                repeat(2 - rowItems.size) {
                    Spacer(modifier = Modifier.weight(1f))
                }
            }
        }
    }
}

@Composable
private fun OrientationSelectorRow(
    selected: OrientationMode,
    onSelect: (OrientationMode) -> Unit,
) {
    val p = LocalPalmPalette.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("屏幕方向", fontSize = 15.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            listOf(
                OrientationMode.AUTO to "跟随系统",
                OrientationMode.LANDSCAPE to "横屏触控",
                OrientationMode.PORTRAIT to "竖屏锁定",
            ).forEach { (mode, label) ->
                val isSelected = selected == mode
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(10.dp))
                        .background(if (isSelected) p.accentSoft else p.surfaceElevated)
                        .border(
                            width = 1.dp,
                            color = if (isSelected) p.accent else p.hairline,
                            shape = RoundedCornerShape(10.dp),
                        )
                        .clickable { onSelect(mode) }
                        .padding(vertical = 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        label,
                        fontSize = 13.sp,
                        color = if (isSelected) p.accent else p.textSecondary,
                        fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                    )
                }
            }
        }
    }
}

@Composable
private fun ThemeSelectorRow(
    selected: ThemeMode,
    onSelect: (ThemeMode) -> Unit,
) {
    val p = LocalPalmPalette.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("外观主题", fontSize = 15.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            listOf(
                ThemeMode.SYSTEM to "跟随系统",
                ThemeMode.DARK to "深色",
                ThemeMode.LIGHT to "浅色",
            ).forEach { (mode, label) ->
                val isSelected = selected == mode
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(10.dp))
                        .background(if (isSelected) p.accentSoft else p.surfaceElevated)
                        .border(
                            width = 1.dp,
                            color = if (isSelected) p.accent else p.hairline,
                            shape = RoundedCornerShape(10.dp),
                        )
                        .clickable { onSelect(mode) }
                        .padding(vertical = 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        label,
                        fontSize = 13.sp,
                        color = if (isSelected) p.accent else p.textSecondary,
                        fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                    )
                }
            }
        }
    }
}

@Composable
private fun UpdateChannelSelectorRow(
    selected: UpdateChannel,
    onSelect: (UpdateChannel) -> Unit,
) {
    val p = LocalPalmPalette.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text("更新渠道", fontSize = 15.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            UpdateChannel.entries.forEach { ch ->
                val isSelected = selected == ch
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .clip(RoundedCornerShape(10.dp))
                        .background(if (isSelected) p.accentSoft else p.surfaceElevated)
                        .border(
                            width = 1.dp,
                            color = if (isSelected) p.accent else p.hairline,
                            shape = RoundedCornerShape(10.dp),
                        )
                        .clickable { onSelect(ch) }
                        .padding(vertical = 9.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        ch.label,
                        fontSize = 13.sp,
                        color = if (isSelected) p.accent else p.textSecondary,
                        fontWeight = if (isSelected) FontWeight.SemiBold else FontWeight.Normal,
                    )
                }
            }
        }
        Text(selected.subtitle, fontSize = 12.sp, color = p.textSecondary)
    }
}

@Composable
private fun CheckUpdateRow(
    channel: UpdateChannel,
    state: UpdateUiState,
    onCheck: () -> Unit,
    onOpenUpdate: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val hasRelease = state is UpdateUiState.Available ||
        state is UpdateUiState.Downloading ||
        state is UpdateUiState.ReadyToInstall
    val isChecking = state is UpdateUiState.Checking

    val statusText = when (state) {
        UpdateUiState.Idle -> "当前版本 v${BuildConfig.VERSION_NAME}"
        UpdateUiState.Checking -> "正在检查 ${channel.label} 渠道更新…"
        is UpdateUiState.UpToDate -> {
            if (state.latestVersion == BuildConfig.VERSION_NAME) {
                "已是最新版本 v${BuildConfig.VERSION_NAME}"
            } else {
                "已是最新（${channel.label}最新 v${state.latestVersion}）"
            }
        }
        is UpdateUiState.Available -> "发现新版本 v${state.info.version}" + if (state.info.isPrerelease) "（预览版）" else ""
        is UpdateUiState.Downloading -> {
            val pct = if (state.progress >= 0f) " ${(state.progress * 100).toInt()}%" else ""
            "正在下载 v${state.info.version}$pct"
        }
        is UpdateUiState.ReadyToInstall -> "v${state.info.version} 已下载完成，点击安装"
        is UpdateUiState.Error -> state.message
    }

    val statusColor = when (state) {
        is UpdateUiState.Available, is UpdateUiState.Downloading -> p.accent
        is UpdateUiState.ReadyToInstall, is UpdateUiState.UpToDate -> p.success
        is UpdateUiState.Error -> p.danger
        else -> p.textSecondary
    }

    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = !isChecking) {
                if (hasRelease) onOpenUpdate() else onCheck()
            }
            .padding(vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text("检查更新", fontSize = 15.sp, color = p.textPrimary, fontWeight = FontWeight.Medium)
            Text(statusText, fontSize = 12.sp, color = statusColor)
        }

        if (isChecking) {
            CircularProgressIndicator(
                modifier = Modifier.size(18.dp),
                strokeWidth = 2.dp,
                color = p.accent,
            )
        } else {
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(10.dp))
                    .background(if (hasRelease) p.accentSoft else p.surfaceElevated)
                    .border(
                        width = 1.dp,
                        color = if (hasRelease) p.accent else p.hairline,
                        shape = RoundedCornerShape(10.dp),
                    )
                    .clickable { if (hasRelease) onOpenUpdate() else onCheck() }
                    .padding(horizontal = 12.dp, vertical = 7.dp),
            ) {
                Text(
                    text = if (hasRelease) "查看更新" else "立即检查",
                    fontSize = 12.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = if (hasRelease) p.accent else p.textPrimary,
                )
            }
        }
    }
}
