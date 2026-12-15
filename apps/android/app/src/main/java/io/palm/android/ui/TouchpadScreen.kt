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
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.ChevronLeft
import androidx.compose.material.icons.rounded.ChevronRight
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.ContentPasteGo
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.ExpandLess
import androidx.compose.material.icons.rounded.ExpandMore
import androidx.compose.material.icons.rounded.GridView
import androidx.compose.material.icons.rounded.Keyboard
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.PauseCircleOutline
import androidx.compose.material.icons.rounded.SwapVert
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material.icons.rounded.WarningAmber
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.palm.android.core.ActiveTransferProgress
import io.palm.android.core.AppPrefs
import io.palm.android.core.ConnPhase
import io.palm.android.core.ConnectionUiState
import io.palm.android.core.FileTransferManager
import io.palm.android.core.GestureEngine
import io.palm.android.core.HostFileOfferItem
import io.palm.android.core.ModMode
import io.palm.android.core.ProtocolV2
import io.palm.android.core.TransferDirection
import io.palm.android.ui.theme.LocalPalmPalette

/**
 * Primary Palm v2 workspace:
 * - Portrait: minimalist top capsule + expansive touchpad + anti-conflict bar + collapsible dock
 * - Landscape: full-bleed Magic Trackpad layout with slim 52dp right core rail,
 *   on-demand floating modifier/clipboard strip, single-row merged bottom bar, and floating banners
 */
@Composable
fun TouchpadScreen(
    connState: ConnectionUiState,
    prefs: AppPrefs,
    engine: GestureEngine,
    isDragging: Boolean,
    hudMessage: String?,
    systemConflictHint: String?,
    imeOpen: Boolean,
    hasUpdateBadge: Boolean = false,
    pendingFileOfferCount: Int = 0,
    bannerFileOffer: HostFileOfferItem? = null,
    activeFileTransfer: ActiveTransferProgress? = null,
    onOpenConnect: () -> Unit,
    onOpenFileTransfer: () -> Unit,
    onDownloadBannerOffer: (String) -> Unit,
    onDismissBannerOffer: () -> Unit,
    onOpenRemote: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenIme: () -> Unit,
    onCloseIme: () -> Unit,
    onToggleLiveMode: (Boolean) -> Unit,
    onTapModifier: (String, Boolean) -> Unit,
    onClickBarButton: (Byte, Boolean) -> Unit,
    onGestureBarSwipe: (Byte) -> Unit,
    onStartAppSwitcher: () -> Unit,
    onEnableGestureBar: () -> Unit,
    onOpenSystemGestureSettings: () -> Unit,
    onDismissSystemConflict: (forever: Boolean) -> Unit,
    onKeyTap: (String) -> Unit,
    onSendText: (String) -> Unit,
    onBackspace: () -> Unit,
    onPushClipboard: () -> Unit,
    onPushAndPasteClipboard: () -> Unit,
    onPullClipboard: () -> Unit,
    onCancelAppSwitcher: () -> Unit,
    onDismissOnboarding: () -> Unit,
) {
    val p = LocalPalmPalette.current
    var dockCollapsed by remember { mutableStateOf(false) }
    var landscapeModDrawerOpen by remember { mutableStateOf(false) }

    BoxWithConstraints(
        modifier = Modifier
            .fillMaxSize()
            .background(p.canvas),
    ) {
        val isLandscape = maxWidth > maxHeight && maxHeight < 600.dp

        if (isLandscape) {
            LandscapeTouchpadLayout(
                connState = connState,
                prefs = prefs,
                engine = engine,
                isDragging = isDragging,
                hudMessage = hudMessage,
                systemConflictHint = systemConflictHint,
                imeOpen = imeOpen,
                hasUpdateBadge = hasUpdateBadge,
                pendingFileOfferCount = pendingFileOfferCount,
                bannerFileOffer = bannerFileOffer,
                activeFileTransfer = activeFileTransfer,
                dockCollapsed = dockCollapsed,
                onDockCollapsedChange = { dockCollapsed = it },
                modDrawerOpen = landscapeModDrawerOpen,
                onToggleModDrawer = { landscapeModDrawerOpen = !landscapeModDrawerOpen },
                onCloseModDrawer = { landscapeModDrawerOpen = false },
                onOpenConnect = onOpenConnect,
                onOpenFileTransfer = onOpenFileTransfer,
                onDownloadBannerOffer = onDownloadBannerOffer,
                onDismissBannerOffer = onDismissBannerOffer,
                onOpenRemote = onOpenRemote,
                onOpenSettings = onOpenSettings,
                onOpenIme = {
                    landscapeModDrawerOpen = false
                    onOpenIme()
                },
                onTapModifier = onTapModifier,
                onClickBarButton = onClickBarButton,
                onGestureBarSwipe = onGestureBarSwipe,
                onStartAppSwitcher = onStartAppSwitcher,
                onEnableGestureBar = onEnableGestureBar,
                onOpenSystemGestureSettings = onOpenSystemGestureSettings,
                onDismissSystemConflict = onDismissSystemConflict,
                onPushClipboard = onPushClipboard,
                onPullClipboard = onPullClipboard,
                onCancelAppSwitcher = onCancelAppSwitcher,
                onDismissOnboarding = onDismissOnboarding,
            )
        } else {
            PortraitTouchpadLayout(
                connState = connState,
                prefs = prefs,
                engine = engine,
                isDragging = isDragging,
                hudMessage = hudMessage,
                systemConflictHint = systemConflictHint,
                imeOpen = imeOpen,
                hasUpdateBadge = hasUpdateBadge,
                pendingFileOfferCount = pendingFileOfferCount,
                bannerFileOffer = bannerFileOffer,
                activeFileTransfer = activeFileTransfer,
                dockCollapsed = dockCollapsed,
                onDockCollapsedChange = { dockCollapsed = it },
                onOpenConnect = onOpenConnect,
                onOpenFileTransfer = onOpenFileTransfer,
                onDownloadBannerOffer = onDownloadBannerOffer,
                onDismissBannerOffer = onDismissBannerOffer,
                onOpenRemote = onOpenRemote,
                onOpenSettings = onOpenSettings,
                onOpenIme = onOpenIme,
                onTapModifier = onTapModifier,
                onClickBarButton = onClickBarButton,
                onOpenSystemGestureSettings = onOpenSystemGestureSettings,
                onDismissSystemConflict = onDismissSystemConflict,
                onPushClipboard = onPushClipboard,
                onPullClipboard = onPullClipboard,
                onCancelAppSwitcher = onCancelAppSwitcher,
                onDismissOnboarding = onDismissOnboarding,
            )
        }

        // Native IME Input Overlay (floats seamlessly directly above system keyboard)
        if (imeOpen) {
            ImeInputOverlay(
                liveMode = prefs.imeLiveMode,
                clipboardEnabled = connState.clipboardEnabled,
                modifiers = connState.modifiers,
                onToggleLiveMode = onToggleLiveMode,
                onTapModifier = onTapModifier,
                onKeyTap = onKeyTap,
                onSendText = onSendText,
                onBackspace = onBackspace,
                onPastePhoneClipboard = onPushAndPasteClipboard,
                onClose = onCloseIme,
                modifier = Modifier.align(Alignment.BottomCenter),
            )
        }
    }
}

@Composable
private fun LandscapeTouchpadLayout(
    connState: ConnectionUiState,
    prefs: AppPrefs,
    engine: GestureEngine,
    isDragging: Boolean,
    hudMessage: String?,
    systemConflictHint: String?,
    imeOpen: Boolean,
    hasUpdateBadge: Boolean,
    pendingFileOfferCount: Int,
    bannerFileOffer: HostFileOfferItem?,
    activeFileTransfer: ActiveTransferProgress?,
    dockCollapsed: Boolean,
    onDockCollapsedChange: (Boolean) -> Unit,
    modDrawerOpen: Boolean,
    onToggleModDrawer: () -> Unit,
    onCloseModDrawer: () -> Unit,
    onOpenConnect: () -> Unit,
    onOpenFileTransfer: () -> Unit,
    onDownloadBannerOffer: (String) -> Unit,
    onDismissBannerOffer: () -> Unit,
    onOpenRemote: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenIme: () -> Unit,
    onTapModifier: (String, Boolean) -> Unit,
    onClickBarButton: (Byte, Boolean) -> Unit,
    onGestureBarSwipe: (Byte) -> Unit,
    onStartAppSwitcher: () -> Unit,
    onEnableGestureBar: () -> Unit,
    onOpenSystemGestureSettings: () -> Unit,
    onDismissSystemConflict: (forever: Boolean) -> Unit,
    onPushClipboard: () -> Unit,
    onPullClipboard: () -> Unit,
    onCancelAppSwitcher: () -> Unit,
    onDismissOnboarding: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val hasActiveMod = connState.modifiers.cmd != ModMode.OFF ||
        connState.modifiers.alt != ModMode.OFF ||
        connState.modifiers.ctrl != ModMode.OFF ||
        connState.modifiers.shift != ModMode.OFF
    val isMac = connState.hostOs.equals("macos", ignoreCase = true)

    Row(
        modifier = Modifier
            .fillMaxSize()
            .displayCutoutPadding()
            .then(if (imeOpen) Modifier else Modifier.navigationBarsPadding())
            .padding(horizontal = 8.dp, vertical = 6.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // Left/Main Expansive Trackpad Area
        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxHeight(),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .weight(1f),
            ) {
                TouchpadSurface(
                    engine = engine,
                    isDragging = isDragging || connState.appSwitcherActive,
                    cornerRadius = 16.dp,
                    modifier = Modifier.fillMaxSize(),
                )

                // Floating top overlay stack (never pushes or shrinks the touchpad!)
                Column(
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .widthIn(max = 460.dp)
                        .padding(top = 8.dp, start = 12.dp, end = 12.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (connState.appSwitcherActive) {
                        AppSwitcherStatusPill(
                            hostOs = connState.hostOs,
                            onCancel = onCancelAppSwitcher,
                        )
                    } else {
                        GestureHudPill(hudMessage = hudMessage)
                    }

                    if (activeFileTransfer != null && !imeOpen) {
                        ActiveTransferBanner(
                            transfer = activeFileTransfer,
                            onClick = onOpenFileTransfer,
                        )
                    } else if (bannerFileOffer != null && !imeOpen) {
                        IncomingFileOfferBanner(
                            offer = bannerFileOffer,
                            onOpen = onOpenFileTransfer,
                            onDownload = { onDownloadBannerOffer(bannerFileOffer.id) },
                            onDismiss = onDismissBannerOffer,
                        )
                    }

                    if (connState.phase is ConnPhase.Connected && (!connState.hostTrusted || connState.hostPaused)) {
                        HostWarningBanner(
                            isPause = connState.hostPaused && connState.hostTrusted,
                        )
                    }

                    if (systemConflictHint != null && !imeOpen) {
                        SystemConflictBanner(
                            hint = systemConflictHint,
                            showEnableButton = !prefs.showGestureBar,
                            onEnableGestureBar = onEnableGestureBar,
                            onOpenSystemGestureSettings = onOpenSystemGestureSettings,
                            onDismiss = onDismissSystemConflict,
                        )
                    }
                }

                // On-demand floating Modifier + Quick Clipboard capsule anchored beside right rail
                androidx.compose.animation.AnimatedVisibility(
                    visible = modDrawerOpen && !dockCollapsed && !imeOpen,
                    enter = fadeIn(),
                    exit = fadeOut(),
                    modifier = Modifier
                        .align(Alignment.CenterEnd)
                        .padding(end = 10.dp),
                ) {
                    Row(
                        modifier = Modifier
                            .clip(RoundedCornerShape(14.dp))
                            .background(p.surface.copy(alpha = 0.96f))
                            .border(1.dp, p.accent.copy(alpha = 0.45f), RoundedCornerShape(14.dp))
                            .padding(horizontal = 8.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        ModChip("⌘", connState.modifiers.cmd, { onTapModifier("cmd", it) })
                        ModChip("⌥", connState.modifiers.alt, { onTapModifier("alt", it) })
                        ModChip("⌃", connState.modifiers.ctrl, { onTapModifier("ctrl", it) })
                        ModChip("⇧", connState.modifiers.shift, { onTapModifier("shift", it) })

                        if (connState.clipboardEnabled) {
                            Box(
                                modifier = Modifier
                                    .size(width = 38.dp, height = 34.dp)
                                    .clip(RoundedCornerShape(9.dp))
                                    .background(p.surfaceElevated)
                                    .pointerInput(Unit) {
                                        detectTapGestures(
                                            onTap = {
                                                onPushClipboard()
                                                onCloseModDrawer()
                                            },
                                            onLongPress = {
                                                onPullClipboard()
                                                onCloseModDrawer()
                                            },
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

                        Box(
                            modifier = Modifier
                                .size(28.dp)
                                .clip(CircleShape)
                                .clickable(onClick = onCloseModDrawer),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                Icons.Rounded.Close,
                                contentDescription = "收起修饰键",
                                tint = p.textMuted,
                                modifier = Modifier.size(15.dp),
                            )
                        }
                    }
                }

                // Compact one-line onboarding tip
                if (!prefs.onboardingDismissed && !imeOpen) {
                    Row(
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .padding(horizontal = 12.dp, vertical = 10.dp)
                            .clip(RoundedCornerShape(999.dp))
                            .background(p.surface.copy(alpha = 0.88f))
                            .border(1.dp, p.hairline, RoundedCornerShape(999.dp))
                            .clickable(onClick = onDismissOnboarding)
                            .padding(horizontal = 14.dp, vertical = 7.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            text = "轻点左键 · 双指滚动 / 右键 · 底部宽大左右键与桌面轨",
                            fontSize = 11.5.sp,
                            color = p.textSecondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = "知道了",
                            fontSize = 11.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = p.accent,
                        )
                    }
                }

                // Collapsed Zen Mode floating corner pill (shows status dot + 1-tap restore)
                if (dockCollapsed && !imeOpen) {
                    val (dotColor, rttShort) = landscapeStatusSummary(
                        phase = connState.phase,
                        hostTrusted = connState.hostTrusted,
                        hostPaused = connState.hostPaused,
                        p = p,
                    )
                    Row(
                        modifier = Modifier
                            .align(Alignment.TopEnd)
                            .padding(10.dp)
                            .height(34.dp)
                            .clip(RoundedCornerShape(999.dp))
                            .background(p.surface.copy(alpha = 0.90f))
                            .border(1.dp, p.hairline, RoundedCornerShape(999.dp))
                            .clickable { onDockCollapsedChange(false) }
                            .padding(horizontal = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .size(7.dp)
                                .clip(CircleShape)
                                .background(dotColor),
                        )
                        if (rttShort.isNotEmpty()) {
                            Text(
                                text = rttShort,
                                fontSize = 11.sp,
                                color = p.textSecondary,
                                fontWeight = FontWeight.Medium,
                            )
                        }
                        Icon(
                            imageVector = Icons.Rounded.ChevronLeft,
                            contentDescription = "展开侧边功能栏",
                            tint = p.textPrimary,
                            modifier = Modifier.size(17.dp),
                        )
                    }
                }
            }

            // Single ergonomic bottom bar in landscape (46dp tall, wide Left/Right, no Middle/Drag)
            if (!dockCollapsed && !imeOpen) {
                if (prefs.showGestureBar) {
                    LandscapeBottomBar(
                        onButton = onClickBarButton,
                        onGestureSwipe = onGestureBarSwipe,
                        onRailTap = onStartAppSwitcher,
                    )
                } else if (prefs.showClickBar) {
                    CompactClickBar(
                        showMiddle = false,
                        onButton = onClickBarButton,
                        compact = true,
                    )
                }
            }
        }

        // Right Slim Core Rail (52dp wide, streamlined essential controls)
        if (!dockCollapsed && !imeOpen) {
            val (dotColor, shortLabel) = landscapeStatusSummary(
                phase = connState.phase,
                hostTrusted = connState.hostTrusted,
                hostPaused = connState.hostPaused,
                p = p,
            )

            Column(
                modifier = Modifier
                    .width(52.dp)
                    .fillMaxHeight()
                    .clip(RoundedCornerShape(16.dp))
                    .background(p.surface)
                    .border(1.dp, p.hairline, RoundedCornerShape(16.dp))
                    .padding(horizontal = 5.dp, vertical = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                // 1. Pinned Top: Connection status indicator (tap to switch/connect host)
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(11.dp))
                        .background(p.surfaceElevated)
                        .clickable(onClick = onOpenConnect)
                        .padding(vertical = 6.dp, horizontal = 2.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(3.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(8.dp)
                            .clip(CircleShape)
                            .background(dotColor),
                    )
                    Text(
                        text = shortLabel,
                        fontSize = 9.5.sp,
                        fontWeight = FontWeight.Medium,
                        color = p.textSecondary,
                        maxLines = 1,
                        overflow = TextOverflow.Clip,
                    )
                }

                // 2. Centered Core Controls (scrolls safely on tiny split-screen windows)
                Column(
                    modifier = Modifier
                        .weight(1f)
                        .fillMaxWidth()
                        .verticalScroll(rememberScrollState()),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterVertically),
                ) {
                    // Primary action: Native IME Keyboard
                    LandscapeRailIconButton(
                        icon = Icons.Rounded.Keyboard,
                        desc = "输入法",
                        emphasized = true,
                        onClick = onOpenIme,
                    )

                    // Quick Remote & Shortcuts (also includes Media/Volume/Clipboard/Rotate)
                    LandscapeRailIconButton(
                        icon = Icons.Rounded.GridView,
                        desc = "快捷与遥控",
                        onClick = onOpenRemote,
                    )

                    // Modifiers & Quick Clipboard Drawer (⌘ ⌥ ⌃ ⇧ + Clipboard)
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(38.dp)
                            .clip(RoundedCornerShape(11.dp))
                            .background(
                                when {
                                    hasActiveMod -> p.accent
                                    modDrawerOpen -> p.accentSoft
                                    else -> p.surfaceElevated
                                },
                            )
                            .border(
                                width = 1.dp,
                                color = if (modDrawerOpen && !hasActiveMod) p.accent.copy(alpha = 0.55f) else Color.Transparent,
                                shape = RoundedCornerShape(11.dp),
                            )
                            .clickable(onClick = onToggleModDrawer),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            text = if (isMac) "⌘" else "Ctrl",
                            fontSize = if (isMac) 16.sp else 11.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = when {
                                hasActiveMod -> Color.White
                                modDrawerOpen -> p.accent
                                else -> p.textPrimary
                            },
                        )
                    }

                    // Bidirectional File Transfer
                    LandscapeRailIconButton(
                        icon = Icons.Rounded.SwapVert,
                        desc = "文件互传",
                        showBadge = pendingFileOfferCount > 0 || activeFileTransfer != null,
                        onClick = onOpenFileTransfer,
                    )

                    // Settings
                    LandscapeRailIconButton(
                        icon = Icons.Rounded.Tune,
                        desc = "设置",
                        showBadge = hasUpdateBadge,
                        onClick = onOpenSettings,
                    )
                }

                // 3. Pinned Bottom: Collapse rail into Pure Fullscreen Trackpad Zen mode
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(28.dp)
                        .clip(RoundedCornerShape(9.dp))
                        .clickable {
                            onCloseModDrawer()
                            onDockCollapsedChange(true)
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = Icons.Rounded.ChevronRight,
                        contentDescription = "收起侧边栏进入纯净横屏",
                        tint = p.textMuted,
                        modifier = Modifier.size(18.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun PortraitTouchpadLayout(
    connState: ConnectionUiState,
    prefs: AppPrefs,
    engine: GestureEngine,
    isDragging: Boolean,
    hudMessage: String?,
    systemConflictHint: String?,
    imeOpen: Boolean,
    hasUpdateBadge: Boolean,
    pendingFileOfferCount: Int,
    bannerFileOffer: HostFileOfferItem?,
    activeFileTransfer: ActiveTransferProgress?,
    dockCollapsed: Boolean,
    onDockCollapsedChange: (Boolean) -> Unit,
    onOpenConnect: () -> Unit,
    onOpenFileTransfer: () -> Unit,
    onDownloadBannerOffer: (String) -> Unit,
    onDismissBannerOffer: () -> Unit,
    onOpenRemote: () -> Unit,
    onOpenSettings: () -> Unit,
    onOpenIme: () -> Unit,
    onTapModifier: (String, Boolean) -> Unit,
    onClickBarButton: (Byte, Boolean) -> Unit,
    onOpenSystemGestureSettings: () -> Unit,
    onDismissSystemConflict: (forever: Boolean) -> Unit,
    onPushClipboard: () -> Unit,
    onPullClipboard: () -> Unit,
    onCancelAppSwitcher: () -> Unit,
    onDismissOnboarding: () -> Unit,
) {
    val p = LocalPalmPalette.current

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
                icon = Icons.Rounded.SwapVert,
                desc = "文件互传",
                showBadge = pendingFileOfferCount > 0 || activeFileTransfer != null,
                onClick = onOpenFileTransfer,
            )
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

        // 1b. Active transfer / incoming file offer banner
        if (activeFileTransfer != null && !imeOpen) {
            ActiveTransferBanner(
                transfer = activeFileTransfer,
                onClick = onOpenFileTransfer,
            )
        } else if (bannerFileOffer != null && !imeOpen) {
            IncomingFileOfferBanner(
                offer = bannerFileOffer,
                onOpen = onOpenFileTransfer,
                onDownload = { onDownloadBannerOffer(bannerFileOffer.id) },
                onDismiss = onDismissBannerOffer,
            )
        }

        // 2. Conditional inline warning banner (Accessibility / Paused)
        if (connState.phase is ConnPhase.Connected && (!connState.hostTrusted || connState.hostPaused)) {
            HostWarningBanner(
                isPause = connState.hostPaused && connState.hostTrusted,
            )
        }

        // 2b. System multi-finger gesture conflict helper banner (auto-detected via ACTION_CANCEL)
        if (systemConflictHint != null && !imeOpen) {
            SystemConflictBanner(
                hint = systemConflictHint,
                showEnableButton = false,
                onEnableGestureBar = {},
                onOpenSystemGestureSettings = onOpenSystemGestureSettings,
                onDismiss = onDismissSystemConflict,
            )
        }

        // 3. Expansive Matte Touchpad Surface
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f),
        ) {
            TouchpadSurface(
                engine = engine,
                isDragging = isDragging || connState.appSwitcherActive,
                modifier = Modifier.fillMaxSize(),
            )

            // Ephemeral gesture HUD pill (or compact inline app-switcher status pill) at top-center
            if (connState.appSwitcherActive) {
                AppSwitcherStatusPill(
                    hostOs = connState.hostOs,
                    onCancel = onCancelAppSwitcher,
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .padding(top = 14.dp),
                )
            } else {
                GestureHudPill(
                    hudMessage = hudMessage,
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .padding(top = 14.dp),
                )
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
                        text = "轻点左键 · 双指滚动 / 右键 · 三指轻点与上下左右手势",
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
                        .clickable { onDockCollapsedChange(false) },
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

        // 4. Optional Compact 48dp Hardware Click Bar (Left | Right)
        if (prefs.showClickBar && !imeOpen) {
            CompactClickBar(
                showMiddle = false,
                onButton = onClickBarButton,
            )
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
                        .clickable { onDockCollapsedChange(true) },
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
}

private fun landscapeStatusSummary(
    phase: ConnPhase,
    hostTrusted: Boolean,
    hostPaused: Boolean,
    p: io.palm.android.ui.theme.PalmPalette,
): Pair<Color, String> = when (phase) {
    is ConnPhase.Connected -> {
        val c = when {
            !hostTrusted || hostPaused -> p.warning
            else -> p.success
        }
        val label = when {
            !hostTrusted -> "权限"
            hostPaused -> "暂停"
            phase.rttMs > 0 -> "${phase.rttMs}ms"
            else -> "已连"
        }
        c to label
    }
    is ConnPhase.Connecting -> p.accent to "连接"
    is ConnPhase.PendingApproval -> p.accent to "配对"
    is ConnPhase.Busy -> p.danger to "占用"
    is ConnPhase.Offline -> p.danger to "离线"
    ConnPhase.Idle -> p.textMuted to "未连"
}

@Composable
private fun LandscapeRailIconButton(
    icon: ImageVector,
    desc: String,
    emphasized: Boolean = false,
    showBadge: Boolean = false,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(if (emphasized) 42.dp else 38.dp)
            .clip(RoundedCornerShape(11.dp))
            .background(if (emphasized) p.accent else p.surfaceElevated)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = desc,
            tint = if (emphasized) Color.White else p.textPrimary,
            modifier = Modifier.size(19.dp),
        )
        if (showBadge) {
            Box(
                modifier = Modifier
                    .align(Alignment.TopEnd)
                    .padding(top = 5.dp, end = 6.dp)
                    .size(7.dp)
                    .clip(CircleShape)
                    .background(if (emphasized) Color.White else p.accent),
            )
        }
    }
}

@Composable
private fun AppSwitcherStatusPill(
    hostOs: String,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    val modLabel = if (hostOs.equals("macos", ignoreCase = true)) "⌘" else "Alt"
    Row(
        modifier = modifier
            .clip(RoundedCornerShape(999.dp))
            .background(p.surface.copy(alpha = 0.92f))
            .border(1.dp, p.accent.copy(alpha = 0.55f), RoundedCornerShape(999.dp))
            .padding(start = 12.dp, end = 6.dp, top = 5.dp, bottom = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            text = modLabel,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            color = p.accent,
        )
        Text(
            text = "左右滑切换 · 轻点确认",
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
            color = p.textPrimary,
            maxLines = 1,
        )
        Box(
            modifier = Modifier
                .size(22.dp)
                .clip(CircleShape)
                .background(p.surfaceElevated)
                .clickable(onClick = onCancel),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = Icons.Rounded.Close,
                contentDescription = "取消切换",
                tint = p.textSecondary,
                modifier = Modifier.size(13.dp),
            )
        }
    }
}

@Composable
private fun GestureHudPill(
    hudMessage: String?,
    modifier: Modifier = Modifier,
) {
    val p = LocalPalmPalette.current
    AnimatedVisibility(
        visible = hudMessage != null,
        enter = fadeIn(),
        exit = fadeOut(),
        modifier = modifier,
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
}

@Composable
private fun ActiveTransferBanner(
    transfer: ActiveTransferProgress,
    onClick: () -> Unit,
) {
    val p = LocalPalmPalette.current
    val dirLabel = if (transfer.direction == TransferDirection.UPLOAD) "正在发送到电脑" else "正在保存到手机"
    val speed = FileTransferManager.formatSpeed(transfer.bytesPerSec)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(p.accentSoft)
            .border(1.dp, p.accent.copy(alpha = 0.35f), RoundedCornerShape(12.dp))
            .clickable(onClick = onClick)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text(
                text = "$dirLabel · ${transfer.fileName}",
                fontSize = 12.sp,
                fontWeight = FontWeight.Medium,
                color = p.textPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            val rightLabel = buildString {
                if (transfer.fraction >= 0f) {
                    append("${(transfer.fraction * 100).toInt()}%")
                }
                if (speed.isNotEmpty()) {
                    if (isNotEmpty()) append(" · ")
                    append(speed)
                }
            }
            if (rightLabel.isNotEmpty()) {
                Text(
                    text = rightLabel,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = p.accent,
                )
            }
        }
        if (transfer.fraction >= 0f) {
            LinearProgressIndicator(
                progress = { transfer.fraction },
                modifier = Modifier
                    .fillMaxWidth()
                    .height(4.dp)
                    .clip(RoundedCornerShape(999.dp)),
                color = p.accent,
                trackColor = p.surface,
            )
        } else {
            LinearProgressIndicator(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(4.dp)
                    .clip(RoundedCornerShape(999.dp)),
                color = p.accent,
                trackColor = p.surface,
            )
        }
    }
}

@Composable
private fun IncomingFileOfferBanner(
    offer: HostFileOfferItem,
    onOpen: () -> Unit,
    onDownload: () -> Unit,
    onDismiss: () -> Unit,
) {
    val p = LocalPalmPalette.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(p.surface.copy(alpha = 0.96f))
            .border(1.dp, p.accent.copy(alpha = 0.45f), RoundedCornerShape(14.dp))
            .clickable(onClick = onOpen)
            .padding(horizontal = 12.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Box(
            modifier = Modifier
                .size(30.dp)
                .clip(RoundedCornerShape(9.dp))
                .background(p.accentSoft),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = Icons.Rounded.Download,
                contentDescription = null,
                tint = p.accent,
                modifier = Modifier.size(17.dp),
            )
        }
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = "电脑发来文件",
                fontSize = 11.sp,
                fontWeight = FontWeight.SemiBold,
                color = p.accent,
            )
            Text(
                text = "${offer.name} (${FileTransferManager.formatBytes(offer.size)})",
                fontSize = 12.5.sp,
                fontWeight = FontWeight.Medium,
                color = p.textPrimary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(9.dp))
                .background(p.accent)
                .clickable(onClick = onDownload)
                .padding(horizontal = 11.dp, vertical = 6.dp),
        ) {
            Text(
                text = "保存",
                fontSize = 12.sp,
                fontWeight = FontWeight.SemiBold,
                color = Color.White,
            )
        }
        Box(
            modifier = Modifier
                .size(26.dp)
                .clip(CircleShape)
                .clickable(onClick = onDismiss),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = Icons.Rounded.Close,
                contentDescription = "关闭",
                tint = p.textMuted,
                modifier = Modifier.size(15.dp),
            )
        }
    }
}

@Composable
private fun HostWarningBanner(isPause: Boolean) {
    val p = LocalPalmPalette.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(p.warning.copy(alpha = 0.14f))
            .border(1.dp, p.warning.copy(alpha = 0.35f), RoundedCornerShape(12.dp))
            .padding(horizontal = 12.dp, vertical = 7.dp),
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

@Composable
private fun SystemConflictBanner(
    hint: String,
    showEnableButton: Boolean,
    onEnableGestureBar: () -> Unit,
    onOpenSystemGestureSettings: () -> Unit,
    onDismiss: (forever: Boolean) -> Unit,
) {
    val p = LocalPalmPalette.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(p.surface.copy(alpha = 0.96f))
            .border(1.dp, p.accent.copy(alpha = 0.45f), RoundedCornerShape(14.dp))
            .padding(horizontal = 12.dp, vertical = 9.dp),
        verticalArrangement = Arrangement.spacedBy(7.dp),
    ) {
        Text(
            text = "检测到手机系统拦截了多指手势（如三指截屏/分屏）",
            fontSize = 12.5.sp,
            fontWeight = FontWeight.SemiBold,
            color = p.textPrimary,
        )
        Text(
            text = hint,
            fontSize = 11.5.sp,
            color = p.textSecondary,
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (showEnableButton) {
                Box(
                    modifier = Modifier
                        .clip(RoundedCornerShape(9.dp))
                        .background(p.accent)
                        .clickable {
                            onEnableGestureBar()
                            onDismiss(false)
                        }
                        .padding(horizontal = 10.dp, vertical = 6.dp),
                ) {
                    Text("开启横屏手势轨", fontSize = 11.5.sp, color = Color.White, fontWeight = FontWeight.SemiBold)
                }
            }
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(9.dp))
                    .background(p.accentSoft)
                    .clickable {
                        onOpenSystemGestureSettings()
                        onDismiss(false)
                    }
                    .padding(horizontal = 10.dp, vertical = 6.dp),
            ) {
                Text("去系统设置关闭", fontSize = 11.5.sp, color = p.accent, fontWeight = FontWeight.Medium)
            }
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(9.dp))
                    .background(p.surfaceElevated)
                    .clickable { onDismiss(true) }
                    .padding(horizontal = 10.dp, vertical = 6.dp),
            ) {
                Text("不再提示", fontSize = 11.5.sp, color = p.textSecondary)
            }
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
    icon: ImageVector,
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
