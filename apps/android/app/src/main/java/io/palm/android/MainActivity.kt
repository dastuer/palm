package io.palm.android

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.view.WindowManager
import android.widget.Toast
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import com.journeyapps.barcodescanner.ScanContract
import com.journeyapps.barcodescanner.ScanOptions
import io.palm.android.core.ConnPhase
import io.palm.android.core.GestureEngine
import io.palm.android.core.HapticCue
import io.palm.android.core.MdnsDiscovery
import io.palm.android.core.PairUriParser
import io.palm.android.core.PalmConnection
import io.palm.android.core.PrefsStore
import io.palm.android.core.ProtocolV2
import io.palm.android.core.UpdateManager
import io.palm.android.core.UpdateUiState
import io.palm.android.ui.ConnectSheet
import io.palm.android.ui.RemoteSheet
import io.palm.android.ui.SettingsScreen
import io.palm.android.ui.TouchpadScreen
import io.palm.android.ui.UpdateDialog
import io.palm.android.ui.theme.PalmTheme
import kotlinx.coroutines.delay

class MainActivity : ComponentActivity() {

    private lateinit var store: PrefsStore
    private lateinit var connection: PalmConnection
    private lateinit var discovery: MdnsDiscovery
    private lateinit var engine: GestureEngine
    private lateinit var updateManager: UpdateManager

    private val isDraggingState = mutableStateOf(false)
    private val hudMessage = mutableStateOf<String?>(null)
    private var hudSeq = 0L

    private val scanLauncher = registerForActivityResult(ScanContract()) { result ->
        val raw = result.contents?.trim() ?: return@registerForActivityResult
        val target = PairUriParser.parse(raw)
        if (target == null) {
            Toast.makeText(this, "二维码中未识别到 Palm 配对信息", Toast.LENGTH_SHORT).show()
            return@registerForActivityResult
        }
        connection.connectWithTarget(target)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        requestHighRefreshRate()

        store = PrefsStore(this)
        connection = PalmConnection(applicationContext, store)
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
        ).apply {
            density = resources.displayMetrics.density
            applyPrefs(store.prefs.value)
        }

        handleDeepLink(intent)

        if (connection.state.value.phase is ConnPhase.Idle) {
            connection.autoConnectLastHost()
        }

        setContent {
            val prefs by store.prefs.collectAsState()
            val hosts by store.hosts.collectAsState()
            val connState by connection.state.collectAsState()
            val discovered by discovery.hosts.collectAsState()
            val scanning by discovery.scanning.collectAsState()
            val updateState by updateManager.state.collectAsState()
            val isDragging by isDraggingState
            val hud by hudMessage

            var showConnect by remember { mutableStateOf(hosts.isEmpty() && connState.phase is ConnPhase.Idle) }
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

            // Auto-clear ephemeral HUD message
            LaunchedEffect(hud) {
                if (hud != null) {
                    val mark = hudSeq
                    delay(1200)
                    if (hudSeq == mark) hudMessage.value = null
                }
            }

            PalmTheme(themeMode = prefs.themeMode) {
                BackHandler(enabled = showSettings) { showSettings = false }
                BackHandler(enabled = !showSettings && imeOpen) { imeOpen = false }

                if (showSettings) {
                    SettingsScreen(
                        prefs = prefs,
                        hostPrefs = connState.hostPrefs,
                        isConnected = connState.phase is ConnPhase.Connected,
                        updateState = updateState,
                        onUpdatePrefs = { store.updatePrefs(it) },
                        onUpdateHostPrefs = { nat, u, d, l, r ->
                            connection.updateHostPrefs(nat, u, d, l, r)
                        },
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
                        imeOpen = imeOpen,
                        hasUpdateBadge = hasUpdateBadge,
                        onOpenConnect = { showConnect = true },
                        onOpenRemote = { showRemote = true },
                        onOpenSettings = { showSettings = true },
                        onOpenIme = { imeOpen = true },
                        onCloseIme = { imeOpen = false },
                        onToggleLiveMode = { live -> store.updatePrefs { it.copy(imeLiveMode = live) } },
                        onTapModifier = { mod, lock -> connection.tapModifier(mod, lock) },
                        onClickBarButton = { btn, down ->
                            if (down) performHaptic(HapticCue.Tap)
                            connection.sendBinary(
                                ProtocolV2.buttonFrame(
                                    btn,
                                    if (down) ProtocolV2.ACTION_DOWN else ProtocolV2.ACTION_UP,
                                    0,
                                ),
                            )
                            if (!down) connection.clearStickyModifiers()
                        },
                        onKeyTap = { connection.sendKeyTap(it) },
                        onSendText = { connection.sendText(it) },
                        onBackspace = { connection.sendBackspace(1) },
                        onPushClipboard = {
                            val text = readAndroidClipboard()
                            connection.pushClipboard(text)
                            if (text.isNotEmpty()) showHud("已发送剪贴板")
                        },
                        onPullClipboard = { connection.pullClipboard() },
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
                            connection.pushClipboard(text)
                            if (text.isNotEmpty()) showHud("已发送剪贴板")
                        },
                        onPullClipboard = { connection.pullClipboard() },
                        onDismiss = { showRemote = false },
                    )
                }

                if (showUpdateDialog) {
                    UpdateDialog(
                        state = updateState,
                        channel = prefs.updateChannel,
                        onDownload = { info ->
                            updateManager.downloadUpdate(info) { apkFile ->
                                runOnUiThread {
                                    if (!updateManager.installApk(this@MainActivity, apkFile)) {
                                        Toast.makeText(
                                            this@MainActivity,
                                            "无法拉起安装器，请改用浏览器下载",
                                            Toast.LENGTH_SHORT,
                                        ).show()
                                    }
                                }
                            }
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
        handleDeepLink(intent)
    }

    override fun onResume() {
        super.onResume()
        connection.onForeground()
    }

    override fun onPause() {
        super.onPause()
        engine.releaseAll()
        connection.onBackground()
    }

    override fun onDestroy() {
        super.onDestroy()
        discovery.stop()
        engine.releaseAll()
        updateManager.destroy()
        connection.destroy()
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

    private fun handleDeepLink(intent: Intent?) {
        val raw = intent?.data?.toString() ?: return
        val target = PairUriParser.parse(raw) ?: return
        connection.connectWithTarget(target)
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
            HapticCue.DragStart -> VibrationEffect.createOneShot(20, 170)
            HapticCue.DragEnd -> VibrationEffect.createOneShot(10, 80)
            HapticCue.Pinch -> VibrationEffect.createOneShot(12, 95)
            HapticCue.ThreeFinger -> VibrationEffect.createOneShot(18, 150)
        }
        vibrator.vibrate(effect)
    }
}
