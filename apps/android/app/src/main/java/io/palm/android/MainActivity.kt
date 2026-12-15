package io.palm.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.ExifInterface
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.provider.Settings
import android.util.Base64
import android.view.KeyEvent
import android.view.WindowManager
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalConfiguration
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.lifecycleScope
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import io.palm.android.core.ConnPhase
import io.palm.android.core.FileTransferManager
import io.palm.android.core.GestureEngine
import io.palm.android.core.HapticCue
import io.palm.android.core.MdnsDiscovery
import io.palm.android.core.OrientationMode
import io.palm.android.core.PairUriParser
import io.palm.android.core.PalmConnection
import io.palm.android.core.PrefsStore
import io.palm.android.core.ProtocolV2
import io.palm.android.core.ShareLinkExtractor
import io.palm.android.core.UpdateManager
import io.palm.android.core.UpdateUiState
import io.palm.android.ui.ConnectSheet
import io.palm.android.ui.FileTransferSheet
import io.palm.android.ui.HostPrefsPatch
import io.palm.android.ui.PendingSharePayload
import io.palm.android.ui.RemoteSheet
import io.palm.android.ui.SettingsScreen
import io.palm.android.ui.ShareTransferSheet
import io.palm.android.ui.TouchpadScreen
import io.palm.android.ui.UpdateDialog
import io.palm.android.ui.theme.PalmTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import kotlin.math.max
import kotlin.math.roundToInt

class MainActivity : ComponentActivity() {

    private lateinit var store: PrefsStore
    private lateinit var connection: PalmConnection
    private lateinit var fileTransfer: FileTransferManager
    private lateinit var discovery: MdnsDiscovery
    private lateinit var engine: GestureEngine
    private lateinit var updateManager: UpdateManager

    private val isDraggingState = mutableStateOf(false)
    private val hudMessage = mutableStateOf<String?>(null)
    private val systemConflictHint = mutableStateOf<String?>(null)
    private val pendingShareState = mutableStateOf<PendingSharePayload?>(null)
    private val consumedSwitcherButtons = mutableSetOf<Byte>()
    private var hudSeq = 0L
    private var lastVolumeKeyMs = 0L

    private val scanLauncher = registerForActivityResult(ScanContract()) { result ->
        val raw = result.contents?.trim() ?: return@registerForActivityResult
        val target = PairUriParser.parse(raw)
        if (target == null) {
            Toast.makeText(this, "二维码中未识别到 Palm 配对信息", Toast.LENGTH_SHORT).show()
            return@registerForActivityResult
        }
        connection.connectWithTarget(target)
    }

    private val pickFilesLauncher =
        registerForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
            if (uris.isNotEmpty()) {
                performHaptic(HapticCue.Tap)
                fileTransfer.uploadUris(uris)
            }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        requestHighRefreshRate()

        store = PrefsStore.shared(applicationContext)
        connection = PalmConnection.shared(applicationContext, store)
        fileTransfer = FileTransferManager.shared(applicationContext, connection)
        updateManager = UpdateManager(applicationContext, store)
        discovery = MdnsDiscovery(this) { resolved ->
            // Automatically refresh saved host IP if Mac's DHCP address changed!
            store.updateHostAddressIfKnown(resolved.serverId, resolved.address, resolved.displayName)
        }

        engine = GestureEngine(
            sendBinary = { connection.sendBinary(it) },
            sendMoveQ4 = { dxQ4, dyQ4 -> connection.sendMoveQ4(dxQ4, dyQ4) },
            onMoveStop = { connection.sendMoveStop() },
            onHaptic = { cue -> performHaptic(cue) },
            onDragChanged = { dragging -> isDraggingState.value = dragging },
            onGestureHud = { text -> showHud(text) },
            onFirstTouch = {
                if (!store.prefs.value.onboardingDismissed) {
                    store.updatePrefs { it.copy(onboardingDismissed = true) }
                }
            },
            onSingleClickCompleted = { connection.clearStickyModifiers() },
            onSystemGestureConflict = {
                if (!store.prefs.value.gestureConflictTipDismissed && !connection.state.value.appSwitcherActive) {
                    systemConflictHint.value = systemGestureHintForDevice()
                }
            },
            onThreeFingerLookUp = {
                if (connection.state.value.hostOs.equals("macos", ignoreCase = true)) {
                    connection.sendCombo(listOf("ctrl", "cmd", "d"))
                    showHud("查询与预览")
                } else {
                    showHud("查询与预览仅支持 macOS")
                }
            },
            onThreeFingerOpenSwitcher = {
                connection.startAppSwitcher(forward = true, persistent = true)
            },
            onThreeFingerSwipe = { dir ->
                showHud(gestureActionHudLabel(gestureActionFor(connection.state.value.hostPrefs, dir)))
            },
            shouldThreeFingerOpenSwitcher = { dir ->
                gestureActionFor(connection.state.value.hostPrefs, dir) == "app_switcher"
            },
            shouldThreeFingerAppSwitch = { dir ->
                when (gestureActionFor(connection.state.value.hostPrefs, dir)) {
                    "app_next" -> true
                    "app_prev" -> false
                    else -> null
                }
            },
            onThreeFingerAppSwitchStart = { forward ->
                connection.startAppSwitcher(forward = forward, persistent = false)
            },
            onThreeFingerAppSwitchStep = { forward ->
                connection.stepAppSwitcher(forward = forward)
            },
            onThreeFingerAppSwitchEnd = { cancel ->
                if (cancel) connection.cancelAppSwitcher() else connection.confirmAppSwitcher()
            },
            isAppSwitcherActive = { connection.state.value.appSwitcherActive },
            onAppSwitcherStep = { forward ->
                connection.stepAppSwitcher(forward = forward)
            },
            onAppSwitcherEnd = { cancel ->
                if (cancel) connection.cancelAppSwitcher() else connection.confirmAppSwitcher()
            },
        ).apply {
            density = resources.displayMetrics.density
            applyPrefs(store.prefs.value)
        }

        handleIncomingIntent(intent)

        if (connection.state.value.phase is ConnPhase.Idle) {
            connection.autoConnectLastHost()
        }

        setContent {
            val prefs by store.prefs.collectAsState()
            val hosts by store.hosts.collectAsState()
            val connState by connection.state.collectAsState()
            val fileState by fileTransfer.uiState.collectAsState()
            val discovered by discovery.hosts.collectAsState()
            val scanning by discovery.scanning.collectAsState()
            val updateState by updateManager.state.collectAsState()
            val isDragging by isDraggingState
            val hud by hudMessage
            val conflictHint by systemConflictHint
            val pendingShare by pendingShareState

            var showConnect by remember { mutableStateOf(hosts.isEmpty() && connState.phase is ConnPhase.Idle) }
            var showFileTransfer by remember { mutableStateOf(false) }
            var showRemote by remember { mutableStateOf(false) }
            var showSettings by remember { mutableStateOf(false) }
            var showUpdateDialog by remember { mutableStateOf(false) }
            var imeOpen by remember { mutableStateOf(false) }

            val hasUpdateBadge = when (val u = updateState) {
                is UpdateUiState.Available -> u.info.version != prefs.ignoredUpdateVersion
                is UpdateUiState.Downloading -> true
                is UpdateUiState.ReadyToInstall -> u.info.version != prefs.ignoredUpdateVersion
                else -> false
            }

            LaunchedEffect(Unit) {
                updateManager.checkOnStartupIfDue()
            }
            LaunchedEffect(Unit) {
                updateManager.readyToPrompt.collect {
                    showUpdateDialog = true
                }
            }

            val isConnected = connState.phase is ConnPhase.Connected
            val isIdle = connState.phase is ConnPhase.Idle
            val isPendingApproval = connState.phase is ConnPhase.PendingApproval
            val connectedServerId = (connState.phase as? ConnPhase.Connected)?.serverId

            // Keep GestureEngine synced with prefs
            LaunchedEffect(prefs) {
                engine.applyPrefs(prefs)
            }

            // Keep screen awake while connected if enabled (keyed on boolean, never re-runs on RTT updates)
            LaunchedEffect(prefs.keepScreenOn, isConnected) {
                val shouldKeepOn = prefs.keepScreenOn && isConnected
                if (shouldKeepOn) {
                    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                } else {
                    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
                }
            }

            // Apply preferred screen orientation (Auto / Landscape / Portrait)
            LaunchedEffect(prefs.orientationMode) {
                requestedOrientation = when (prefs.orientationMode) {
                    OrientationMode.AUTO -> ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
                    OrientationMode.LANDSCAPE -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
                    OrientationMode.PORTRAIT -> ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
                }
            }

            // Auto-hide status bar in landscape for maximum trackpad height,
            // and hide both system bars when user enables full immersive mode.
            val configuration = LocalConfiguration.current
            val isLandscape = configuration.orientation == Configuration.ORIENTATION_LANDSCAPE &&
                configuration.screenHeightDp < 600
            LaunchedEffect(prefs.immersiveFullscreen, isLandscape, showSettings, imeOpen) {
                val controller = WindowCompat.getInsetsController(window, window.decorView)
                controller.systemBarsBehavior =
                    WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                when {
                    prefs.immersiveFullscreen && !showSettings && !imeOpen -> {
                        controller.hide(WindowInsetsCompat.Type.systemBars())
                    }
                    isLandscape && !showSettings && !imeOpen -> {
                        controller.hide(WindowInsetsCompat.Type.statusBars())
                        controller.show(WindowInsetsCompat.Type.navigationBars())
                    }
                    else -> {
                        controller.show(WindowInsetsCompat.Type.systemBars())
                    }
                }
            }

            // Run mDNS discovery whenever ConnectSheet is open or Idle (never restarts on RTT updates)
            LaunchedEffect(showConnect, isIdle) {
                if (showConnect || isIdle) {
                    discovery.start()
                } else {
                    discovery.stop()
                }
            }

            // Auto-open ConnectSheet when awaiting Mac approval; auto-close ONLY when transitioning
            // into Connected (or switching to another Mac), NEVER when periodic ping updates rttMs!
            LaunchedEffect(isPendingApproval) {
                if (isPendingApproval) showConnect = true
            }
            LaunchedEffect(connectedServerId) {
                if (connectedServerId != null) showConnect = false
            }

            // Toast & clipboard events from server
            LaunchedEffect(Unit) {
                connection.toasts.collect { msg ->
                    Toast.makeText(this@MainActivity, msg, Toast.LENGTH_SHORT).show()
                }
            }
            LaunchedEffect(Unit) {
                connection.clipboardReceived.collect { text ->
                    copyToAndroidClipboard(text)
                    showHud("已获取电脑剪贴板")
                }
            }
            LaunchedEffect(Unit) {
                connection.actionAcks.collect { msg ->
                    showHud(msg)
                }
            }
            LaunchedEffect(Unit) {
                fileTransfer.events.collect { msg ->
                    showHud(msg)
                }
            }

            // Show live numeric volume HUD when host reports new volume right after hardware volume key press.
            LaunchedEffect(connState.media.volume, connState.media.muted) {
                val now = System.currentTimeMillis()
                if (now - lastVolumeKeyMs <= 1600L) {
                    val v = connState.media.volume
                    when {
                        connState.media.muted -> showHud("电脑已静音")
                        v != null -> showHud("电脑音量 $v%")
                    }
                }
            }

            // Auto-clear ephemeral HUD message
            LaunchedEffect(hud) {
                if (hud != null) {
                    val mark = hudSeq
                    delay(1200)
                    if (hudSeq == mark) hudMessage.value = null
                }
            }

            PalmTheme(themeMode = prefs.themeMode) {
                BackHandler(enabled = connState.appSwitcherActive) { connection.cancelAppSwitcher() }
                BackHandler(enabled = !connState.appSwitcherActive && showSettings) { showSettings = false }
                BackHandler(enabled = !connState.appSwitcherActive && !showSettings && imeOpen) { imeOpen = false }

                if (showSettings) {
                    SettingsScreen(
                        prefs = prefs,
                        hostPrefs = connState.hostPrefs,
                        isConnected = connState.phase is ConnPhase.Connected,
                        updateState = updateState,
                        onUpdatePrefs = { store.updatePrefs(it) },
                        onUpdateHostPrefs = { patch: HostPrefsPatch ->
                            connection.updateHostPrefs(
                                naturalScroll = patch.naturalScroll,
                                g3Up = patch.g3Up,
                                g3Down = patch.g3Down,
                                g3Left = patch.g3Left,
                                g3Right = patch.g3Right,
                            )
                        },
                        onOpenSystemGestureSettings = { openSystemGestureSettings() },
                        onCheckUpdates = {
                            updateManager.checkForUpdates(manual = true) {
                                runOnUiThread { showUpdateDialog = true }
                            }
                        },
                        onOpenUpdateDialog = { showUpdateDialog = true },
                        onBack = { showSettings = false },
                    )
                } else {
                    TouchpadScreen(
                        connState = connState,
                        prefs = prefs,
                        engine = engine,
                        isDragging = isDragging,
                        hudMessage = hud,
                        systemConflictHint = conflictHint,
                        imeOpen = imeOpen,
                        hasUpdateBadge = hasUpdateBadge,
                        pendingFileOfferCount = fileState.pendingOfferCount,
                        bannerFileOffer = fileState.bannerOffer,
                        activeFileTransfer = fileState.activeTransfer,
                        onOpenConnect = {
                            cancelAppSwitcherIfActive()
                            showConnect = true
                        },
                        onOpenFileTransfer = {
                            cancelAppSwitcherIfActive()
                            showFileTransfer = true
                            fileTransfer.refreshOffers()
                        },
                        onDownloadBannerOffer = { offerId ->
                            performHaptic(HapticCue.Tap)
                            fileTransfer.downloadOffer(offerId)
                        },
                        onDismissBannerOffer = { fileTransfer.dismissBanner() },
                        onOpenRemote = {
                            cancelAppSwitcherIfActive()
                            showRemote = true
                        },
                        onOpenSettings = {
                            cancelAppSwitcherIfActive()
                            showSettings = true
                        },
                        onOpenIme = {
                            cancelAppSwitcherIfActive()
                            imeOpen = true
                        },
                        onCloseIme = { imeOpen = false },
                        onToggleLiveMode = { live -> store.updatePrefs { it.copy(imeLiveMode = live) } },
                        onTapModifier = { mod, lock ->
                            cancelAppSwitcherIfActive()
                            connection.tapModifier(mod, lock)
                        },
                        onClickBarButton = { btn, down ->
                            if (down && connection.state.value.appSwitcherActive) {
                                consumedSwitcherButtons.add(btn)
                                performHaptic(HapticCue.Tap)
                                if (btn == ProtocolV2.BTN_LEFT) {
                                    connection.confirmAppSwitcher()
                                } else {
                                    connection.cancelAppSwitcher()
                                }
                            } else if (!down && consumedSwitcherButtons.remove(btn)) {
                                // Swallow matching release after confirming/cancelling app switcher.
                            } else {
                                if (down) {
                                    performHaptic(if (btn == ProtocolV2.BTN_MIDDLE) HapticCue.MiddleClick else HapticCue.Tap)
                                }
                                connection.sendBinary(
                                    ProtocolV2.buttonFrame(
                                        btn,
                                        if (down) ProtocolV2.ACTION_DOWN else ProtocolV2.ACTION_UP,
                                        0,
                                    ),
                                )
                                if (!down) connection.clearStickyModifiers()
                            }
                        },
                        onGestureBarSwipe = { dir ->
                            val action = gestureActionFor(connState.hostPrefs, dir)
                            performHaptic(HapticCue.ThreeFinger)
                            if (action == "app_switcher") {
                                connection.startAppSwitcher(forward = true, persistent = true)
                            } else {
                                cancelAppSwitcherIfActive()
                                connection.sendBinary(ProtocolV2.gestureFrame(3, dir))
                                showHud(gestureActionHudLabel(action))
                            }
                        },
                        onStartAppSwitcher = {
                            performHaptic(HapticCue.ThreeFinger)
                            connection.startAppSwitcher()
                        },
                        onEnableGestureBar = {
                            store.updatePrefs { it.copy(showGestureBar = true) }
                            showHud("已开启横屏手势轨")
                        },
                        onOpenSystemGestureSettings = { openSystemGestureSettings() },
                        onDismissSystemConflict = { forever ->
                            systemConflictHint.value = null
                            if (forever) {
                                store.updatePrefs { it.copy(gestureConflictTipDismissed = true) }
                            }
                        },
                        onKeyTap = { connection.sendKeyTap(it) },
                        onSendText = { connection.sendText(it) },
                        onBackspace = { connection.sendBackspace(1) },
                        onPushClipboard = {
                            val text = readAndroidClipboard()
                            connection.pushClipboard(text, paste = false)
                            if (text.isNotEmpty()) showHud("已发送剪贴板")
                        },
                        onPushAndPasteClipboard = {
                            val text = readAndroidClipboard()
                            cancelAppSwitcherIfActive()
                            performHaptic(HapticCue.Tap)
                            connection.pushClipboard(text, paste = true)
                            if (text.isNotEmpty()) showHud("正在粘贴到电脑…")
                        },
                        onPullClipboard = { connection.pullClipboard() },
                        onCancelAppSwitcher = {
                            performHaptic(HapticCue.Tap)
                            connection.cancelAppSwitcher()
                        },
                        onDismissOnboarding = { store.updatePrefs { it.copy(onboardingDismissed = true) } },
                    )
                }

                if (showConnect) {
                    ConnectSheet(
                        phase = connState.phase,
                        scanning = scanning,
                        discovered = discovered,
                        pairedHosts = hosts,
                        onSelectDiscovered = { connection.connectDiscovered(it) },
                        onSelectPaired = { connection.connectToPaired(it) },
                        onRemovePaired = { h ->
                            if (connState.targetServerId == h.serverId) {
                                connection.disconnect()
                            }
                            store.removeHost(h.serverId)
                        },
                        onManualTarget = { connection.connectWithTarget(it) },
                        onSubmitCode = { connection.submitPairCode(it) },
                        onCancelPending = { connection.cancelPendingPair() },
                        onDisconnect = { connection.disconnect() },
                        onScanQr = { launchQrScanner() },
                        onDismiss = {
                            if (connState.phase !is ConnPhase.PendingApproval) {
                                showConnect = false
                            }
                        },
                    )
                }

                if (showRemote) {
                    RemoteSheet(
                        hostOs = connState.hostOs,
                        clipboardEnabled = connState.clipboardEnabled,
                        media = connState.media,
                        onCombo = {
                            performHaptic(HapticCue.Tap)
                            connection.sendCombo(it)
                        },
                        onStartAppSwitcher = {
                            performHaptic(HapticCue.ThreeFinger)
                            connection.startAppSwitcher()
                        },
                        onKeyTap = {
                            performHaptic(HapticCue.Tap)
                            connection.sendKeyTap(it)
                        },
                        onMedia = {
                            performHaptic(HapticCue.Tap)
                            connection.sendMedia(it)
                        },
                        onPushClipboard = {
                            val text = readAndroidClipboard()
                            connection.pushClipboard(text, paste = false)
                            if (text.isNotEmpty()) showHud("已发送剪贴板")
                        },
                        onPushAndPasteClipboard = {
                            val text = readAndroidClipboard()
                            performHaptic(HapticCue.Tap)
                            connection.pushClipboard(text, paste = true)
                            if (text.isNotEmpty()) showHud("正在粘贴到电脑…")
                        },
                        onPullClipboard = { connection.pullClipboard() },
                        pendingFileCount = fileState.pendingOfferCount,
                        onOpenFileTransfer = {
                            showFileTransfer = true
                            fileTransfer.refreshOffers()
                        },
                        onToggleOrientation = {
                            performHaptic(HapticCue.Tap)
                            val target = if (isLandscape) OrientationMode.PORTRAIT else OrientationMode.LANDSCAPE
                            store.updatePrefs { it.copy(orientationMode = target) }
                            showHud(if (target == OrientationMode.LANDSCAPE) "已切换至横屏触控" else "已切换至竖屏")
                        },
                        onDismiss = { showRemote = false },
                    )
                }

                if (showFileTransfer) {
                    FileTransferSheet(
                        state = fileState,
                        phase = connState.phase,
                        hasFileToken = connState.fileToken != null,
                        onPickFiles = {
                            runCatching { pickFilesLauncher.launch(arrayOf("*/*")) }
                                .onFailure { Toast.makeText(this@MainActivity, "无法打开文件选择器", Toast.LENGTH_SHORT).show() }
                        },
                        onPickMedia = {
                            runCatching { pickFilesLauncher.launch(arrayOf("image/*", "video/*")) }
                                .onFailure { Toast.makeText(this@MainActivity, "无法打开媒体选择器", Toast.LENGTH_SHORT).show() }
                        },
                        onRefresh = { fileTransfer.refreshOffers() },
                        onCancelTransfer = { fileTransfer.cancelActiveTransfer() },
                        onDownloadOffer = { offerId ->
                            performHaptic(HapticCue.Tap)
                            fileTransfer.downloadOffer(offerId)
                        },
                        onDismissOffer = { offerId -> fileTransfer.dismissOffer(offerId) },
                        onOpenSavedFile = { uri, mime ->
                            if (!FileTransferManager.openSavedFile(this@MainActivity, uri, mime)) {
                                Toast.makeText(this@MainActivity, "未找到可打开此文件的应用", Toast.LENGTH_SHORT).show()
                            }
                        },
                        onShareSavedFile = { uri, mime ->
                            FileTransferManager.shareSavedFile(this@MainActivity, uri, mime)
                        },
                        onChooseComputer = {
                            showFileTransfer = false
                            showConnect = true
                        },
                        onDismiss = { showFileTransfer = false },
                    )
                }

                val sharePayload = pendingShare
                if (sharePayload != null) {
                    ShareTransferSheet(
                        payload = sharePayload,
                        phase = connState.phase,
                        clipboardEnabled = connState.clipboardEnabled,
                        hostPaused = connState.hostPaused,
                        hasFileToken = connState.fileToken != null,
                        onOpenUrl = { url ->
                            performHaptic(HapticCue.Tap)
                            connection.openUrl(url)
                        },
                        onSendClipboardText = { text, paste ->
                            performHaptic(HapticCue.Tap)
                            connection.pushClipboard(text, paste = paste)
                            if (!paste) showHud("已发送到电脑剪贴板")
                        },
                        onTypeText = { text ->
                            performHaptic(HapticCue.Tap)
                            connection.sendText(text)
                            showHud("已发送到电脑光标处")
                        },
                        onSendImage = { mime, b64, paste ->
                            performHaptic(HapticCue.Tap)
                            connection.pushImageClipboard(mime, b64, paste = paste)
                            showHud(if (paste) "正在发送并粘贴图片…" else "正在发送图片到剪贴板…")
                        },
                        onSendFiles = { uris ->
                            performHaptic(HapticCue.Tap)
                            fileTransfer.uploadUris(uris)
                            showFileTransfer = true
                        },
                        onChooseComputer = { showConnect = true },
                        onDismiss = { pendingShareState.value = null },
                    )
                }

                if (showUpdateDialog) {
                    UpdateDialog(
                        state = updateState,
                        channel = prefs.updateChannel,
                        onDownload = { info ->
                            updateManager.downloadUpdate(info, triggeredManually = true)
                        },
                        onCancelDownload = { updateManager.cancelDownload() },
                        onInstallApk = { apkFile ->
                            if (!updateManager.installApk(this@MainActivity, apkFile)) {
                                Toast.makeText(
                                    this@MainActivity,
                                    "无法拉起安装器，请在系统设置允许安装未知来源应用",
                                    Toast.LENGTH_SHORT,
                                ).show()
                            }
                        },
                        onOpenBrowser = { url -> openExternalUrl(url) },
                        onIgnoreVersion = { ver ->
                            store.updatePrefs { it.copy(ignoredUpdateVersion = ver) }
                        },
                        onDismiss = { showUpdateDialog = false },
                    )
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIncomingIntent(intent)
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent?): Boolean {
        if (shouldInterceptVolumeKey(keyCode)) {
            val action = if (keyCode == KeyEvent.KEYCODE_VOLUME_UP) "vol_up" else "vol_down"
            lastVolumeKeyMs = System.currentTimeMillis()
            if ((event?.repeatCount ?: 0) == 0) {
                performHaptic(HapticCue.Tap)
            }
            connection.sendMedia(action)
            showHud(if (keyCode == KeyEvent.KEYCODE_VOLUME_UP) "电脑音量 +" else "电脑音量 -")
            return true
        }
        return super.onKeyDown(keyCode, event)
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent?): Boolean {
        if (shouldInterceptVolumeKey(keyCode)) {
            return true
        }
        return super.onKeyUp(keyCode, event)
    }

    private fun shouldInterceptVolumeKey(keyCode: Int): Boolean {
        if (keyCode != KeyEvent.KEYCODE_VOLUME_UP && keyCode != KeyEvent.KEYCODE_VOLUME_DOWN) {
            return false
        }
        if (!::store.isInitialized || !::connection.isInitialized) return false
        if (!store.prefs.value.volumeKeysControlHost) return false
        val st = connection.state.value
        return st.phase is ConnPhase.Connected && !st.hostPaused
    }

    override fun onResume() {
        super.onResume()
        connection.onForeground()
    }

    override fun onPause() {
        super.onPause()
        consumedSwitcherButtons.clear()
        engine.releaseAll()
        connection.onBackground()
    }

    private fun cancelAppSwitcherIfActive() {
        if (::connection.isInitialized && connection.state.value.appSwitcherActive) {
            connection.cancelAppSwitcher()
        }
    }

    private fun gestureActionFor(
        hp: io.palm.android.core.HostPrefsState,
        dir: Byte,
    ): String = when (dir) {
        ProtocolV2.DIR_UP -> hp.g3Up
        ProtocolV2.DIR_DOWN -> hp.g3Down
        ProtocolV2.DIR_LEFT -> hp.g3Left
        else -> hp.g3Right
    }

    private fun gestureActionHudLabel(action: String): String = when (action) {
        "mission_control" -> "调度中心"
        "app_expose" -> "应用窗口"
        "app_switcher" -> "交互式切应用"
        "app_prev" -> "上一个应用"
        "app_next" -> "下一个应用"
        "space_left" -> "左侧桌面"
        "space_right" -> "右侧桌面"
        "page_back" -> "页面后退"
        "page_forward" -> "页面前进"
        "look_up" -> "查询与预览"
        "show_desktop" -> "显示桌面"
        "screenshot" -> "区域截屏"
        "lock_screen" -> "锁定屏幕"
        "display_sleep" -> "关闭显示器"
        else -> "桌面手势"
    }

    private fun systemGestureHintForDevice(): String {
        val brand = "${Build.MANUFACTURER} ${Build.BRAND}".lowercase()
        return when {
            brand.contains("realme") || brand.contains("oppo") || brand.contains("oneplus") ->
                "ColorOS / Realme UI 默认开启三指截屏与分屏，请在系统设置 → 其他设置/系统设置 → 截屏/分屏中关闭。"
            brand.contains("xiaomi") || brand.contains("redmi") || brand.contains("poco") ->
                "MIUI / HyperOS 默认开启三指下滑截屏，请在系统设置 → 更多设置 → 快捷手势中关闭。"
            brand.contains("vivo") || brand.contains("iqoo") ->
                "OriginOS 默认开启三指截屏/分屏，请在系统设置 → 快捷与辅助 → 超级截屏中关闭。"
            brand.contains("huawei") || brand.contains("honor") ->
                "系统默认开启三指下滑截屏，请在系统设置 → 辅助功能 → 快捷启动及手势中关闭。"
            else ->
                "请在手机系统设置中关闭三指截屏/分屏，以正常使用三指手势。"
        }
    }

    private fun openSystemGestureSettings() {
        val candidates = listOf(
            // ColorOS / Realme UI / OxygenOS screenshot & gesture settings
            Intent().setClassName("com.oplus.screenshot", "com.oplus.screenshot.setting.ScreenShotSettingActivity"),
            Intent().setClassName("com.coloros.screenshot", "com.coloros.screenshot.setting.ScreenShotSettingActivity"),
            Intent().setClassName("com.oplus.gesture", "com.oplus.gesture.MotionActivity"),
            Intent().setClassName("com.coloros.gesture", "com.coloros.gesture.MotionActivity"),
            // MIUI / HyperOS shortcut gesture settings
            Intent().setClassName("com.android.settings", "com.android.settings.SubSettings")
                .putExtra(":settings:show_fragment", "com.android.settings.KeySettingsSelectFragment"),
            // Universal Android Settings fallback
            Intent(Settings.ACTION_SETTINGS),
        )
        for (candidate in candidates) {
            candidate.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            val launched = runCatching {
                startActivity(candidate)
                true
            }.getOrDefault(false)
            if (launched) return
        }
        Toast.makeText(this, "请手动打开手机「系统设置」关闭三指截屏/分屏", Toast.LENGTH_SHORT).show()
    }

    override fun onDestroy() {
        super.onDestroy()
        discovery.stop()
        engine.releaseAll()
        updateManager.destroy()
        // Shared process-wide PalmConnection stays alive across Activity recreation/share intents
        // so multiple tasks never fight over the same device_id.
    }

    private fun openExternalUrl(url: String) {
        runCatching {
            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        }.onFailure {
            Toast.makeText(this, "无法打开浏览器链接", Toast.LENGTH_SHORT).show()
        }
    }

    private fun requestHighRefreshRate() {
        runCatching {
            val activeDisplay = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                display
            } else {
                @Suppress("DEPRECATION")
                windowManager.defaultDisplay
            } ?: return
            val cur = activeDisplay.mode
            val best = activeDisplay.supportedModes
                .filter { it.physicalWidth == cur.physicalWidth && it.physicalHeight == cur.physicalHeight }
                .maxByOrNull { it.refreshRate }
                ?: return
            if (best.refreshRate > cur.refreshRate || best.modeId != cur.modeId) {
                val attrs = window.attributes
                attrs.preferredDisplayModeId = best.modeId
                attrs.preferredRefreshRate = best.refreshRate
                window.attributes = attrs
            }
        }
    }

    private fun ensureAutoConnectForShare() {
        val phase = connection.state.value.phase
        if (phase is ConnPhase.Idle || phase is ConnPhase.Offline) {
            connection.autoConnectLastHost()
        }
    }

    private fun handleIncomingIntent(intent: Intent?) {
        if (intent == null) return
        when (intent.action) {
            Intent.ACTION_SEND -> {
                val mime = intent.type.orEmpty()
                val streamUri: Uri? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra(Intent.EXTRA_STREAM)
                } ?: intent.clipData?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.uri

                if (streamUri != null) {
                    ensureAutoConnectForShare()
                    if (mime.startsWith("image/", ignoreCase = true)) {
                        pendingShareState.value = PendingSharePayload.ImageLoading()
                        loadSharedImage(streamUri)
                    } else {
                        val meta = FileTransferManager.queryFileMeta(this, streamUri)
                        pendingShareState.value = PendingSharePayload.FilesReady(listOf(meta))
                    }
                    return
                }

                val rawText = intent.getStringExtra(Intent.EXTRA_TEXT)?.trim().orEmpty()
                val subject = intent.getStringExtra(Intent.EXTRA_SUBJECT)?.trim()?.ifEmpty { null }
                if (rawText.isNotEmpty()) {
                    val extractedUrl = ShareLinkExtractor.extractFirstHttpUrl(rawText)
                    pendingShareState.value = PendingSharePayload.TextOrLink(
                        rawText = rawText,
                        extractedUrl = extractedUrl,
                        subject = subject,
                    )
                    ensureAutoConnectForShare()
                }
                return
            }

            Intent.ACTION_SEND_MULTIPLE -> {
                val uris: List<Uri> = buildList {
                    val extraList = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                        intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM, Uri::class.java)
                    } else {
                        @Suppress("DEPRECATION")
                        intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM)
                    }
                    if (!extraList.isNullOrEmpty()) {
                        addAll(extraList)
                    } else {
                        val clip = intent.clipData
                        if (clip != null) {
                            for (i in 0 until clip.itemCount) {
                                clip.getItemAt(i)?.uri?.let { add(it) }
                            }
                        }
                    }
                }.distinct()

                if (uris.isNotEmpty()) {
                    ensureAutoConnectForShare()
                    val metas = uris.map { FileTransferManager.queryFileMeta(this, it) }
                    pendingShareState.value = PendingSharePayload.FilesReady(metas)
                }
                return
            }
        }

        val raw = intent.data?.toString() ?: return
        val target = PairUriParser.parse(raw) ?: return
        connection.connectWithTarget(target)
    }

    private fun loadSharedImage(uri: Uri) {
        lifecycleScope.launch {
            val (prepared, fallbackMeta) = withContext(Dispatchers.IO) {
                val meta = FileTransferManager.queryFileMeta(this@MainActivity, uri)
                val img = runCatching { decodeAndEncodeSharedImage(uri, meta) }.getOrNull()
                Pair(img, meta)
            }
            if (prepared != null) {
                pendingShareState.value = prepared
            } else {
                // Fallback to lossless file upload if bitmap decode fails (e.g. RAW/HEIC/large image).
                pendingShareState.value = PendingSharePayload.FilesReady(listOf(fallbackMeta))
            }
        }
    }

    private fun decodeAndEncodeSharedImage(
        uri: Uri,
        meta: io.palm.android.core.SharedFileMeta,
    ): PendingSharePayload.ImageReady? {
        val maxEdge = 1920
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        contentResolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
        if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null

        var sample = 1
        while (bounds.outWidth / sample > maxEdge * 2 || bounds.outHeight / sample > maxEdge * 2) {
            sample *= 2
        }
        val decodeOpts = BitmapFactory.Options().apply { inSampleSize = sample }
        var bitmap = contentResolver.openInputStream(uri)?.use {
            BitmapFactory.decodeStream(it, null, decodeOpts)
        } ?: return null

        // Respect EXIF orientation so portrait photos never paste sideways.
        val rotationDeg = runCatching {
            contentResolver.openInputStream(uri)?.use { stream ->
                when (ExifInterface(stream).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)) {
                    ExifInterface.ORIENTATION_ROTATE_90 -> 90f
                    ExifInterface.ORIENTATION_ROTATE_180 -> 180f
                    ExifInterface.ORIENTATION_ROTATE_270 -> 270f
                    else -> 0f
                }
            } ?: 0f
        }.getOrDefault(0f)

        if (rotationDeg != 0f) {
            val matrix = Matrix().apply { postRotate(rotationDeg) }
            val rotated = Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, matrix, true)
            if (rotated !== bitmap) bitmap.recycle()
            bitmap = rotated
        }

        val longest = max(bitmap.width, bitmap.height)
        if (longest > maxEdge) {
            val scale = maxEdge.toFloat() / longest.toFloat()
            val scaled = Bitmap.createScaledBitmap(
                bitmap,
                (bitmap.width * scale).roundToInt().coerceAtLeast(1),
                (bitmap.height * scale).roundToInt().coerceAtLeast(1),
                true,
            )
            if (scaled !== bitmap) bitmap.recycle()
            bitmap = scaled
        }

        // Prefer PNG for crisp screenshots when compact (<= 1.2 MB), else adaptive JPEG under 1.8 MB.
        val pngOut = ByteArrayOutputStream()
        bitmap.compress(Bitmap.CompressFormat.PNG, 100, pngOut)
        val pngBytes = pngOut.toByteArray()

        val (mime, finalBytes) = if (pngBytes.size <= 1_200_000) {
            "image/png" to pngBytes
        } else {
            var chosen = ByteArray(0)
            for (q in intArrayOf(88, 78, 66, 52)) {
                val jpgOut = ByteArrayOutputStream()
                bitmap.compress(Bitmap.CompressFormat.JPEG, q, jpgOut)
                chosen = jpgOut.toByteArray()
                if (chosen.size <= 1_800_000) break
            }
            "image/jpeg" to chosen
        }
        if (finalBytes.isEmpty() || finalBytes.size > 2_000_000) {
            bitmap.recycle()
            return null
        }

        val b64 = Base64.encodeToString(finalBytes, Base64.NO_WRAP)
        return PendingSharePayload.ImageReady(
            mime = mime,
            dataB64 = b64,
            width = bitmap.width,
            height = bitmap.height,
            byteSize = finalBytes.size,
            preview = bitmap,
            sourceUri = uri,
            fileName = meta.name,
            originalSize = meta.size,
        )
    }

    private fun launchQrScanner() {
        val opts = ScanOptions().apply {
            setCaptureActivity(PortraitScanActivity::class.java)
            setOrientationLocked(true)
            setBeepEnabled(false)
            setPrompt("扫描电脑端 Palm 菜单栏中的二维码")
        }
        scanLauncher.launch(opts)
    }

    private fun GestureEngine.applyPrefs(p: io.palm.android.core.AppPrefs) {
        options.sensitivity = p.sensitivity
        options.scrollSpeed = p.scrollSpeed
        options.acceleration = p.acceleration
        options.tapToClick = p.tapToClick
        options.tapAndDrag = p.tapAndDrag
        options.longPressDrag = p.longPressDrag
        options.longPressMs = p.longPressMs.toLong()
        options.threeFingerTapAction = p.threeFingerTapAction
        options.pinchToZoom = p.pinchToZoom
    }

    private fun showHud(msg: String) {
        hudSeq++
        hudMessage.value = msg
    }

    private fun readAndroidClipboard(): String {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val clip = cm.primaryClip ?: return ""
        if (clip.itemCount <= 0) return ""
        return clip.getItemAt(0).coerceToText(this)?.toString().orEmpty()
    }

    private fun copyToAndroidClipboard(text: String) {
        val cm = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        cm.setPrimaryClip(ClipData.newPlainText("Palm", text))
    }

    private fun performHaptic(cue: HapticCue) {
        if (!store.prefs.value.hapticsEnabled) return
        val vibrator: Vibrator = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            (getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as VibratorManager).defaultVibrator
        } else {
            @Suppress("DEPRECATION")
            getSystemService(Context.VIBRATOR_SERVICE) as Vibrator
        }
        if (!vibrator.hasVibrator()) return
        val effect = when (cue) {
            HapticCue.Tap -> VibrationEffect.createOneShot(10, 70)
            HapticCue.RightClick -> VibrationEffect.createOneShot(14, 110)
            HapticCue.MiddleClick -> VibrationEffect.createOneShot(15, 130)
            HapticCue.DragStart -> VibrationEffect.createOneShot(20, 170)
            HapticCue.DragEnd -> VibrationEffect.createOneShot(10, 80)
            HapticCue.Pinch -> VibrationEffect.createOneShot(12, 95)
            HapticCue.ThreeFinger -> VibrationEffect.createOneShot(18, 150)
        }
        vibrator.vibrate(effect)
    }
}
