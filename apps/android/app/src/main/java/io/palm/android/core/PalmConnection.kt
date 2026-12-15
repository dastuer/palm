package io.palm.android.core

import android.content.Context
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Process
import android.util.Log
import io.palm.android.BuildConfig
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString.Companion.toByteString
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import javax.net.SocketFactory

data class HostPrefsState(
    val naturalScroll: Boolean = true,
    val g3Up: String = "mission_control",
    val g3Down: String = "app_expose",
    val g3Left: String = "app_prev",
    val g3Right: String = "app_next",
)

sealed interface ConnPhase {
    data object Idle : ConnPhase
    data class Connecting(val label: String) : ConnPhase
    data class PendingApproval(
        val hostName: String,
        val requestId: String,
        val code: String,
    ) : ConnPhase
    data class Connected(val serverId: String, val hostName: String, val rttMs: Int) : ConnPhase
    data class Busy(val holderName: String) : ConnPhase
    data class Offline(val reason: String) : ConnPhase
}

enum class ModMode { OFF, STICKY, LOCKED }

data class ModifierBarState(
    val cmd: ModMode = ModMode.OFF,
    val alt: ModMode = ModMode.OFF,
    val ctrl: ModMode = ModMode.OFF,
    val shift: ModMode = ModMode.OFF,
) {
    val anyActive: Boolean
        get() = cmd != ModMode.OFF || alt != ModMode.OFF || ctrl != ModMode.OFF || shift != ModMode.OFF

    fun activeKeyNames(): List<String> = buildList {
        if (cmd != ModMode.OFF) add("cmd")
        if (alt != ModMode.OFF) add("alt")
        if (ctrl != ModMode.OFF) add("ctrl")
        if (shift != ModMode.OFF) add("shift")
    }

    fun clearStickyOnly(): ModifierBarState = ModifierBarState(
        cmd = if (cmd == ModMode.LOCKED) ModMode.LOCKED else ModMode.OFF,
        alt = if (alt == ModMode.LOCKED) ModMode.LOCKED else ModMode.OFF,
        ctrl = if (ctrl == ModMode.LOCKED) ModMode.LOCKED else ModMode.OFF,
        shift = if (shift == ModMode.LOCKED) ModMode.LOCKED else ModMode.OFF,
    )
}

data class MediaPlaybackState(
    val isPlaying: Boolean = false,
    val volume: Int? = null,
    val muted: Boolean = false,
    val appName: String? = null,
    val title: String? = null,
    val artist: String? = null,
)

data class IncomingFileOffer(
    val id: String,
    val name: String,
    val size: Long,
    val mime: String,
    val createdAtSec: Long,
    val status: String = "pending",
)

data class ConnectionUiState(
    val phase: ConnPhase = ConnPhase.Idle,
    val targetAddress: String? = null,
    val targetServerId: String? = null,
    val fileToken: String? = null,
    val hostOs: String = "macos",
    val hostTrusted: Boolean = true,
    val hostPaused: Boolean = false,
    val clipboardEnabled: Boolean = true,
    val hostPrefs: HostPrefsState = HostPrefsState(),
    val modifiers: ModifierBarState = ModifierBarState(),
    val media: MediaPlaybackState = MediaPlaybackState(),
    val appSwitcherActive: Boolean = false,
)

/**
 * Thread-safe Coroutine + StateFlow WebSocket v2 client.
 *
 * Handles:
 * - Saved credential instant reconnect (zero click, seamless same-device takeover)
 * - QR one-time token pairing
 * - mDNS LAN AirDrop-style approval pairing (displays 6-digit code + optional manual code entry)
 * - Live HostStatus updates (Accessibility granted, paused toggled, prefs synced)
 * - Synchronized modifier state (Cmd+Click, Shift+Click, Opt+Drag + keyboard combos)
 * - Clipboard push/pull
 */
/**
 * SocketFactory that disables Nagle's algorithm (`TCP_NODELAY`) and marks interactive low-delay TOS
 * on every WebSocket TCP connection so tiny 5-byte pointer frames flush immediately without 40-200ms batching.
 */
private class LowLatencySocketFactory : SocketFactory() {
    private val delegate = getDefault()

    private fun configure(s: Socket): Socket {
        runCatching { s.tcpNoDelay = true }
        runCatching { s.trafficClass = 0x10 } // IPTOS_LOWDELAY
        return s
    }

    override fun createSocket(): Socket = configure(delegate.createSocket())
    override fun createSocket(host: String?, port: Int): Socket = configure(delegate.createSocket(host, port))
    override fun createSocket(host: String?, port: Int, localHost: InetAddress?, localPort: Int): Socket =
        configure(delegate.createSocket(host, port, localHost, localPort))
    override fun createSocket(host: InetAddress?, port: Int): Socket = configure(delegate.createSocket(host, port))
    override fun createSocket(address: InetAddress?, port: Int, localAddress: InetAddress?, localPort: Int): Socket =
        configure(delegate.createSocket(address, port, localAddress, localPort))
}

/**
 * Authenticated zero-HoL UDP pointer datagram sender with cumulative Q4 coordinates,
 * WMM DSCP EF high-priority queuing, and zero UI-thread heap allocations.
 */
private class UdpFastPath(
    private val host: String,
    private val targetPort: Int,
    private val token: Long,
) {
    @Volatile private var ready = false
    @Volatile private var closed = false
    @Volatile private var socket: DatagramSocket? = null

    private val stateLock = Any()
    private var seq = 0
    private var cumX = 0
    private var cumY = 0
    private var lastSentSeq = 0
    private var sendScheduled = false

    private val sendBuf = ByteArray(ProtocolV2.UDP_MOVE_LEN)
    private var sendPacket: DatagramPacket? = null
    private val stopBuf = ProtocolV2.udpStopPacket(token)
    private var stopPacket: DatagramPacket? = null

    private val executor = Executors.newSingleThreadScheduledExecutor { r ->
        Thread({
            runCatching { Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_DISPLAY) }
            r.run()
        }, "palm-udp-tx").apply { isDaemon = true }
    }

    private val sendStopTask = Runnable {
        if (closed || !ready) return@Runnable
        val sock = socket ?: return@Runnable
        val pkt = stopPacket ?: return@Runnable
        runCatching { sock.send(pkt) }
    }

    private var tailRedundancyFuture: java.util.concurrent.ScheduledFuture<*>? = null

    private val tailRedundancyTask = Runnable {
        if (closed || !ready) return@Runnable
        val sock = socket ?: return@Runnable
        val pkt = sendPacket ?: return@Runnable
        val s: Int
        val x: Int
        val y: Int
        synchronized(stateLock) {
            if (seq == 0 || seq != lastSentSeq) return@Runnable
            s = seq
            x = cumX
            y = cumY
        }
        ProtocolV2.writeUdpMovePacket(sendBuf, token, s, x, y)
        runCatching { sock.send(pkt) }
    }

    private val sendTask = Runnable {
        val sock = socket ?: return@Runnable
        val pkt = sendPacket ?: return@Runnable
        while (!closed && ready) {
            val s: Int
            val x: Int
            val y: Int
            synchronized(stateLock) {
                if (seq == lastSentSeq) {
                    sendScheduled = false
                    return@Runnable
                }
                s = seq
                x = cumX
                y = cumY
                lastSentSeq = s
            }
            ProtocolV2.writeUdpMovePacket(sendBuf, token, s, x, y)
            try {
                sock.send(pkt)
            } catch (e: Exception) {
                Log.w("PalmUdp", "UDP send failed (${e.message}); falling back to WS TCP")
                ready = false
                synchronized(stateLock) { sendScheduled = false }
                return@Runnable
            }
            // Schedule a single 21B trailing redundancy resend 12ms after motion stops so a dropped
            // end-of-stroke packet is recovered automatically (silently deduped if already received).
            tailRedundancyFuture?.cancel(false)
            tailRedundancyFuture = runCatching {
                executor.schedule(tailRedundancyTask, 12, TimeUnit.MILLISECONDS)
            }.getOrNull()
        }
        synchronized(stateLock) { sendScheduled = false }
    }

    fun startHandshake(scope: CoroutineScope) {
        scope.launch {
            try {
                val addr = InetAddress.getByName(host)
                val sock = DatagramSocket()
                runCatching { sock.trafficClass = 0xB8 } // DSCP EF (WMM AC_VO highest priority)
                sock.soTimeout = 300
                sock.connect(addr, targetPort)
                if (closed) {
                    sock.close()
                    return@launch
                }
                sendPacket = DatagramPacket(sendBuf, sendBuf.size, addr, targetPort)
                stopPacket = DatagramPacket(stopBuf, stopBuf.size, addr, targetPort)
                socket = sock

                val pingBytes = ProtocolV2.udpPingPacket(token)
                val pingPkt = DatagramPacket(pingBytes, pingBytes.size, addr, targetPort)
                val recvBuf = ByteArray(32)
                val recvPkt = DatagramPacket(recvBuf, recvBuf.size)

                for (attempt in 0 until 3) {
                    if (closed) return@launch
                    sock.send(pingPkt)
                    try {
                        sock.receive(recvPkt)
                        if (recvPkt.length == ProtocolV2.UDP_PING_LEN &&
                            recvBuf[0] == ProtocolV2.UDP_OP_PONG
                        ) {
                            val ackToken = ByteBuffer.wrap(recvBuf, 1, 8)
                                .order(ByteOrder.LITTLE_ENDIAN)
                                .long
                            if (ackToken == token) {
                                ready = true
                                Log.i("PalmUdp", "UDP fast-path active -> $host:$targetPort")
                                return@launch
                            }
                        }
                    } catch (_: java.net.SocketTimeoutException) {
                        // Retry briefly; if blocked by router/firewall, WS TCP fallback stays active seamlessly.
                    }
                }
                Log.w("PalmUdp", "UDP probe timed out; staying on WS TCP fallback")
            } catch (e: Exception) {
                Log.w("PalmUdp", "UDP setup skipped (${e.message}); staying on WS TCP")
            }
        }
    }

    fun sendMoveQ4(dxQ4: Int, dyQ4: Int): Boolean {
        if (!ready || closed) return false
        val needSchedule: Boolean
        synchronized(stateLock) {
            cumX += dxQ4
            cumY += dyQ4
            seq++
            needSchedule = !sendScheduled
            if (needSchedule) sendScheduled = true
        }
        if (needSchedule) {
            runCatching { executor.execute(sendTask) }
        }
        return true
    }

    fun sendStop() {
        if (!ready || closed) return
        runCatching { executor.execute(sendStopTask) }
    }

    fun close() {
        closed = true
        ready = false
        tailRedundancyFuture?.cancel(false)
        tailRedundancyFuture = null
        runCatching { socket?.close() }
        socket = null
        runCatching { executor.shutdownNow() }
    }
}

class PalmConnection(
    context: Context,
    private val store: PrefsStore,
) {
    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val client = OkHttpClient.Builder()
        .socketFactory(LowLatencySocketFactory())
        .connectTimeout(4, TimeUnit.SECONDS)
        .pingInterval(0, TimeUnit.SECONDS)
        .build()

    private val wifiLock: WifiManager.WifiLock? = runCatching {
        val wm = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
        val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            WifiManager.WIFI_MODE_FULL_LOW_LATENCY
        } else {
            @Suppress("DEPRECATION")
            WifiManager.WIFI_MODE_FULL_HIGH_PERF
        }
        wm?.createWifiLock(mode, "palm:low_latency")?.apply { setReferenceCounted(false) }
    }.getOrNull()

    private val _state = MutableStateFlow(ConnectionUiState())
    val state: StateFlow<ConnectionUiState> = _state.asStateFlow()

    private val _toasts = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val toasts: SharedFlow<String> = _toasts.asSharedFlow()

    private val _clipboardReceived = MutableSharedFlow<String>(extraBufferCapacity = 4)
    val clipboardReceived: SharedFlow<String> = _clipboardReceived.asSharedFlow()

    private val _actionAcks = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val actionAcks: SharedFlow<String> = _actionAcks.asSharedFlow()

    private val _fileOfferArrived = MutableSharedFlow<IncomingFileOffer>(extraBufferCapacity = 16)
    val fileOfferArrived: SharedFlow<IncomingFileOffer> = _fileOfferArrived.asSharedFlow()

    private val _fileOfferRemoved = MutableSharedFlow<String>(extraBufferCapacity = 16)
    val fileOfferRemoved: SharedFlow<String> = _fileOfferRemoved.asSharedFlow()

    private var switcherModifier: String = "cmd"
    private var gestureSwitcherActive: Boolean = false

    private val generation = AtomicLong(0)
    @Volatile private var ws: WebSocket? = null
    @Volatile private var udpFastPath: UdpFastPath? = null
    @Volatile private var inForeground = true
    @Volatile private var wantsConnection = false
    @Volatile private var currentAddress: String? = null
    @Volatile private var currentLabel: String = ""
    @Volatile private var currentCred: String? = null
    @Volatile private var currentToken: String? = null
    @Volatile private var currentServerId: String? = null
    @Volatile private var currentHostName: String = "Mac"
    @Volatile private var lastPingSentMs: Long = 0L
    @Volatile private var retryCount = 0

    private var pingJob: Job? = null
    private var reconnectJob: Job? = null

    fun autoConnectLastHost() {
        val lastId = store.lastServerId ?: return
        val host = store.findHostById(lastId) ?: return
        connectToPaired(host)
    }

    fun onForeground() {
        inForeground = true
        updateWifiLock()
        if (!wantsConnection) return
        val phase = _state.value.phase
        if (phase is ConnPhase.Offline || phase is ConnPhase.Idle || phase is ConnPhase.Busy) {
            retryCount = 0
            openSocket()
        }
    }

    fun onBackground() {
        inForeground = false
        if (_state.value.appSwitcherActive || gestureSwitcherActive) {
            cancelAppSwitcher()
        }
        releaseWifiLock()
    }

    private fun updateWifiLock() {
        val wantLock = inForeground && _state.value.phase is ConnPhase.Connected
        if (wantLock) {
            runCatching {
                if (wifiLock != null && !wifiLock.isHeld) wifiLock.acquire()
            }
        } else {
            releaseWifiLock()
        }
    }

    private fun releaseWifiLock() {
        runCatching {
            if (wifiLock != null && wifiLock.isHeld) wifiLock.release()
        }
    }

    fun connectToPaired(host: PairedHost) {
        stopInternal(clearIntent = false)
        wantsConnection = true
        currentAddress = host.address
        currentLabel = host.name
        currentCred = host.cred
        currentToken = null
        currentServerId = host.serverId
        currentHostName = host.name
        retryCount = 0
        openSocket()
    }

    fun connectDiscovered(host: DiscoveredHost) {
        val saved = store.findHostById(host.serverId)
        if (saved != null) {
            store.updateHostAddressIfKnown(host.serverId, host.address, host.displayName)
            connectToPaired(saved.copy(address = host.address, name = host.displayName))
            return
        }
        stopInternal(clearIntent = false)
        wantsConnection = true
        currentAddress = host.address
        currentLabel = host.displayName
        currentCred = null
        currentToken = null
        currentServerId = host.serverId
        currentHostName = host.displayName
        retryCount = 0
        openSocket()
    }

    fun connectWithTarget(target: ParsedPairTarget) {
        if (target.token == null && target.serverId != null) {
            val saved = store.findHostById(target.serverId)
            if (saved != null) {
                connectToPaired(saved.copy(address = target.address))
                return
            }
        }
        stopInternal(clearIntent = false)
        wantsConnection = true
        currentAddress = target.address
        currentLabel = target.serverName ?: target.address
        currentCred = null
        currentToken = target.token
        currentServerId = target.serverId
        currentHostName = target.serverName ?: target.address
        retryCount = 0
        openSocket()
    }

    fun disconnect() {
        stopInternal(clearIntent = true)
        gestureSwitcherActive = false
        _state.value = _state.value.copy(
            phase = ConnPhase.Idle,
            modifiers = ModifierBarState(),
            media = MediaPlaybackState(),
            appSwitcherActive = false,
        )
    }

    fun submitPairCode(code: String) {
        sendJson(ProtocolV2.pairCode(code))
    }

    fun cancelPendingPair() {
        disconnect()
    }

    // ---- Input & Control Sending ----

    fun sendBinary(bytes: ByteArray) {
        ws?.send(bytes.toByteString(0, bytes.size))
    }

    fun sendMoveQ4(dxQ4: Int, dyQ4: Int) {
        if (udpFastPath?.sendMoveQ4(dxQ4, dyQ4) == true) return
        sendBinary(ProtocolV2.moveFrameQ4(dxQ4, dyQ4))
    }

    fun sendMoveStop() {
        udpFastPath?.sendStop()
    }

    fun sendJson(obj: JSONObject) {
        ws?.send(obj.toString())
    }

    fun sendText(text: String) {
        if (text.isEmpty()) return
        sendJson(ProtocolV2.text(text))
    }

    fun sendBackspace(count: Int = 1) {
        sendJson(ProtocolV2.backspace(count))
    }

    fun sendKeyTap(key: String) {
        val mods = _state.value.modifiers
        if (mods.anyActive) {
            sendJson(ProtocolV2.keyCombo(mods.activeKeyNames() + key))
            clearStickyModifiers()
        } else {
            sendJson(ProtocolV2.keyTap(key))
        }
    }

    fun sendCombo(keys: List<String>) {
        sendJson(ProtocolV2.keyCombo(keys))
        clearStickyModifiers()
    }

    fun sendKey(key: String, down: Boolean) {
        sendJson(ProtocolV2.key(key, down))
    }

    fun sendMedia(action: String) {
        sendJson(ProtocolV2.media(action))
    }

    fun pushClipboard(text: String, paste: Boolean = false) {
        if (text.isEmpty()) {
            _toasts.tryEmit("手机剪贴板为空")
            return
        }
        sendJson(ProtocolV2.clipboardSet(text, paste = paste))
        if (!paste) {
            _toasts.tryEmit("已发送到电脑剪贴板")
        }
    }

    fun pushImageClipboard(mime: String, dataB64: String, paste: Boolean = false) {
        if (dataB64.isEmpty()) return
        sendJson(ProtocolV2.clipboardSetImage(mime, dataB64, paste = paste))
    }

    fun openUrl(url: String) {
        val trimmed = url.trim()
        if (trimmed.isEmpty()) return
        sendJson(ProtocolV2.openUrl(trimmed))
    }

    fun pullClipboard() {
        sendJson(ProtocolV2.clipboardGet())
    }

    fun sendFileAck(id: String, status: String) {
        if (id.isBlank()) return
        sendJson(ProtocolV2.fileAck(id, status))
    }

    // ---- Interactive OS App Switcher (Cmd+Tab on macOS, Alt+Tab on Windows/Linux) ----

    fun startAppSwitcher(forward: Boolean = true, persistent: Boolean = true) {
        val st = _state.value
        if (st.phase !is ConnPhase.Connected || st.hostPaused) return
        if (st.appSwitcherActive || gestureSwitcherActive) {
            if (persistent && !st.appSwitcherActive) {
                _state.value = st.copy(appSwitcherActive = true)
            }
            sendTabStep(forward)
            return
        }
        if (st.modifiers.anyActive) {
            applyModifiers(ModifierBarState())
        }
        val mod = if (st.hostOs.equals("macos", ignoreCase = true)) "cmd" else "alt"
        switcherModifier = mod
        if (persistent) {
            _state.value = _state.value.copy(appSwitcherActive = true)
        } else {
            gestureSwitcherActive = true
        }
        sendJson(ProtocolV2.key(mod, down = true))
        sendTabStep(forward)
    }

    private fun sendTabStep(forward: Boolean) {
        if (forward) {
            sendJson(ProtocolV2.keyTap("tab"))
        } else {
            sendJson(ProtocolV2.keyCombo(listOf("shift", "tab")))
        }
    }

    fun stepAppSwitcher(forward: Boolean) {
        if (!_state.value.appSwitcherActive && !gestureSwitcherActive) return
        sendTabStep(forward)
    }

    fun confirmAppSwitcher() {
        if (!_state.value.appSwitcherActive && !gestureSwitcherActive) return
        gestureSwitcherActive = false
        sendJson(ProtocolV2.key(switcherModifier, down = false))
        if (_state.value.appSwitcherActive) {
            _state.value = _state.value.copy(appSwitcherActive = false)
        }
    }

    fun cancelAppSwitcher() {
        if (!_state.value.appSwitcherActive && !gestureSwitcherActive) return
        gestureSwitcherActive = false
        sendJson(ProtocolV2.keyTap("esc"))
        sendJson(ProtocolV2.key(switcherModifier, down = false))
        if (_state.value.appSwitcherActive) {
            _state.value = _state.value.copy(appSwitcherActive = false)
        }
    }

    fun updateHostPrefs(
        naturalScroll: Boolean? = null,
        g3Up: String? = null,
        g3Down: String? = null,
        g3Left: String? = null,
        g3Right: String? = null,
    ) {
        sendJson(
            ProtocolV2.updatePrefs(
                naturalScroll = naturalScroll,
                g3Up = g3Up,
                g3Down = g3Down,
                g3Left = g3Left,
                g3Right = g3Right,
            ),
        )
    }

    // ---- Synchronized Modifier State (applies to mouse clicks AND keyboard!) ----

    fun tapModifier(name: String, doubleTapLock: Boolean = false) {
        val cur = _state.value.modifiers
        fun nextMode(m: ModMode): ModMode = when {
            doubleTapLock -> if (m == ModMode.LOCKED) ModMode.OFF else ModMode.LOCKED
            m == ModMode.OFF -> ModMode.STICKY
            else -> ModMode.OFF
        }
        val next = when (name) {
            "cmd" -> cur.copy(cmd = nextMode(cur.cmd))
            "alt" -> cur.copy(alt = nextMode(cur.alt))
            "ctrl" -> cur.copy(ctrl = nextMode(cur.ctrl))
            "shift" -> cur.copy(shift = nextMode(cur.shift))
            else -> cur
        }
        applyModifiers(next)
    }

    fun clearStickyModifiers() {
        val cur = _state.value.modifiers
        val next = cur.clearStickyOnly()
        if (next != cur) {
            applyModifiers(next)
        }
    }

    private fun applyModifiers(next: ModifierBarState) {
        _state.value = _state.value.copy(modifiers = next)
        sendJson(
            ProtocolV2.modifiers(
                cmd = next.cmd != ModMode.OFF,
                alt = next.alt != ModMode.OFF,
                ctrl = next.ctrl != ModMode.OFF,
                shift = next.shift != ModMode.OFF,
            ),
        )
    }

    // ---- Internal Socket Lifecycle ----

    private fun closeUdpFastPath() {
        udpFastPath?.close()
        udpFastPath = null
    }

    private fun extractHost(address: String): String {
        val trimmed = address.trim()
        if (trimmed.startsWith("[")) {
            val end = trimmed.indexOf(']')
            if (end > 1) return trimmed.substring(1, end)
        }
        val idx = trimmed.lastIndexOf(':')
        return if (idx > 0) trimmed.substring(0, idx) else trimmed
    }

    private fun stopInternal(clearIntent: Boolean) {
        if (clearIntent) wantsConnection = false
        generation.incrementAndGet()
        reconnectJob?.cancel()
        reconnectJob = null
        pingJob?.cancel()
        pingJob = null
        closeUdpFastPath()
        ws?.close(1000, "client disconnect")
        ws = null
        releaseWifiLock()
        if (_state.value.fileToken != null) {
            _state.value = _state.value.copy(fileToken = null)
        }
    }

    private fun openSocket() {
        val addr = currentAddress ?: return
        val gen = generation.incrementAndGet()
        reconnectJob?.cancel()
        pingJob?.cancel()
        ws?.cancel()
        ws = null

        _state.value = _state.value.copy(
            phase = ConnPhase.Connecting(currentLabel.ifBlank { addr }),
            targetAddress = addr,
            targetServerId = currentServerId,
            fileToken = null,
        )

        val request = runCatching { Request.Builder().url("ws://$addr/ws").build() }.getOrNull()
        if (request == null) {
            _state.value = _state.value.copy(phase = ConnPhase.Offline("地址格式无效"))
            return
        }

        ws = client.newWebSocket(request, object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                if (gen != generation.get()) {
                    webSocket.cancel()
                    return
                }
                retryCount = 0
                val deviceName = "${Build.MANUFACTURER.replaceFirstChar { it.uppercase() }} ${Build.MODEL}"
                    .trim()
                webSocket.send(
                    ProtocolV2.hello(
                        deviceId = store.deviceId,
                        deviceName = deviceName,
                        appVersion = BuildConfig.VERSION_NAME,
                    ).toString(),
                )
            }

            override fun onMessage(webSocket: WebSocket, text: String) {
                if (gen != generation.get()) return
                handleServerMessage(text, gen)
            }

            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                if (gen != generation.get() || !wantsConnection) return
                pingJob?.cancel()
                closeUdpFastPath()
                releaseWifiLock()
                val msg = when (t) {
                    is java.net.ConnectException -> "电脑拒绝连接（请确认 Palm 已运行）"
                    is java.net.SocketTimeoutException -> "连接超时（请确认在同一 Wi-Fi）"
                    is java.net.UnknownHostException -> "找不到电脑地址"
                    else -> t.message?.take(60) ?: "网络连接中断"
                }
                gestureSwitcherActive = false
                _state.value = _state.value.copy(
                    phase = ConnPhase.Offline(msg),
                    fileToken = null,
                    appSwitcherActive = false,
                )
                scheduleReconnect(gen)
            }

            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) {
                if (gen != generation.get() || !wantsConnection) return
                pingJob?.cancel()
                closeUdpFastPath()
                releaseWifiLock()
                val phase = _state.value.phase
                gestureSwitcherActive = false
                if (phase !is ConnPhase.Idle && phase !is ConnPhase.Busy) {
                    _state.value = _state.value.copy(
                        phase = ConnPhase.Offline("连接已断开"),
                        fileToken = null,
                        appSwitcherActive = false,
                    )
                    scheduleReconnect(gen)
                } else {
                    _state.value = _state.value.copy(fileToken = null, appSwitcherActive = false)
                }
            }
        })
    }

    private fun scheduleReconnect(gen: Long) {
        if (!wantsConnection || !inForeground) return
        // Only auto-reconnect when we already have a credential; don't spam pair requests!
        if (currentCred == null) return
        reconnectJob?.cancel()
        val delayMs = (250L shl retryCount.coerceAtMost(3)).coerceAtMost(2000L)
        retryCount++
        reconnectJob = scope.launch {
            delay(delayMs)
            if (gen == generation.get() && wantsConnection) {
                openSocket()
            }
        }
    }

    private fun startPingLoop(gen: Long) {
        pingJob?.cancel()
        pingJob = scope.launch {
            var first = true
            while (isActive && gen == generation.get()) {
                lastPingSentMs = System.currentTimeMillis()
                val curPhase = _state.value.phase
                val lastRtt = if (curPhase is ConnPhase.Connected && curPhase.rttMs > 0) curPhase.rttMs else null
                sendJson(ProtocolV2.ping(lastPingSentMs, lastRtt))
                delay(if (first) 1200L else 4000L)
                first = false
            }
        }
    }

    private fun handleServerMessage(raw: String, gen: Long) {
        val json = runCatching { JSONObject(raw) }.getOrNull() ?: return
        when (json.optString("type")) {
            "welcome" -> {
                val serverId = json.optString("server_id")
                val serverName = json.optString("server_name", currentHostName)
                val os = json.optString("os", "macos")
                val trusted = json.optBoolean("trusted", true)
                val paused = json.optBoolean("paused", false)
                val clipEnabled = json.optBoolean("clipboard_enabled", true)
                val prefsObj = json.optJSONObject("prefs")
                currentServerId = serverId
                currentHostName = serverName

                _state.value = _state.value.copy(
                    targetServerId = serverId,
                    hostOs = os,
                    hostTrusted = trusted,
                    hostPaused = paused,
                    clipboardEnabled = clipEnabled,
                    hostPrefs = parsePrefs(prefsObj),
                )

                // Authenticate using best available path: saved cred -> QR one-time token -> LAN pair_request
                val cred = currentCred ?: store.findHostById(serverId)?.cred
                val token = currentToken
                when {
                    cred != null -> {
                        currentCred = cred
                        sendJson(ProtocolV2.pairCred(cred))
                    }
                    token != null -> sendJson(ProtocolV2.pairToken(token))
                    else -> sendJson(ProtocolV2.pairRequest())
                }
            }

            "pair_pending" -> {
                val reqId = json.optString("request_id")
                val code = json.optString("code")
                _state.value = _state.value.copy(
                    phase = ConnPhase.PendingApproval(
                        hostName = currentHostName,
                        requestId = reqId,
                        code = code,
                    ),
                )
            }

            "pair_ok" -> {
                val cred = json.optString("cred")
                val serverId = json.optString("server_id", currentServerId.orEmpty())
                val serverName = json.optString("server_name", currentHostName)
                currentCred = cred
                currentToken = null
                currentServerId = serverId
                currentHostName = serverName
                val addr = currentAddress.orEmpty()
                if (serverId.isNotEmpty() && addr.isNotEmpty() && cred.isNotEmpty()) {
                    store.upsertHost(
                        PairedHost(
                            serverId = serverId,
                            name = serverName,
                            address = addr,
                            os = _state.value.hostOs,
                            cred = cred,
                            lastUsedMs = System.currentTimeMillis(),
                        ),
                    )
                }
                val fileToken = json.optString("file_token", "").trim().ifEmpty { null }
                _state.value = _state.value.copy(
                    phase = ConnPhase.Connected(serverId, serverName, rttMs = 0),
                    fileToken = fileToken,
                    modifiers = ModifierBarState(),
                )
                closeUdpFastPath()
                val udpPort = json.optInt("udp_port", 0)
                val udpToken = ProtocolV2.parseUdpTokenHex(json.optString("udp_token", ""))
                val hostOnly = extractHost(addr)
                if (udpPort in 1..65535 && udpToken != null && hostOnly.isNotEmpty()) {
                    val fp = UdpFastPath(hostOnly, udpPort, udpToken)
                    udpFastPath = fp
                    fp.startHandshake(scope)
                }
                updateWifiLock()
                startPingLoop(gen)
            }

            "pair_err" -> {
                val code = json.optString("code")
                val message = json.optString("message", "配对失败")
                when (code) {
                    "unknown_device" -> {
                        // Saved cred was revoked on Mac: clear cred and request fresh approval cleanly!
                        currentCred = null
                        currentServerId?.let { store.removeHost(it) }
                        if (currentToken != null) {
                            sendJson(ProtocolV2.pairToken(currentToken!!))
                        } else {
                            sendJson(ProtocolV2.pairRequest())
                        }
                    }
                    "bad_code" -> _toasts.tryEmit(message)
                    else -> {
                        currentToken = null
                        wantsConnection = false
                        _toasts.tryEmit(message)
                        _state.value = _state.value.copy(phase = ConnPhase.Offline(message))
                    }
                }
            }

            "host_status" -> {
                val trusted = json.optBoolean("trusted", _state.value.hostTrusted)
                val paused = json.optBoolean("paused", _state.value.hostPaused)
                val name = json.optString("server_name", currentHostName)
                val clip = json.optBoolean("clipboard_enabled", _state.value.clipboardEnabled)
                val prefsObj = json.optJSONObject("prefs")
                currentHostName = name
                val phase = _state.value.phase
                val nextPhase = if (phase is ConnPhase.Connected) {
                    phase.copy(hostName = name)
                } else {
                    phase
                }
                _state.value = _state.value.copy(
                    phase = nextPhase,
                    hostTrusted = trusted,
                    hostPaused = paused,
                    clipboardEnabled = clip,
                    hostPrefs = parsePrefs(prefsObj),
                )
            }

            "media_status" -> {
                val playing = json.optBoolean("is_playing", false)
                val vol = if (json.has("volume") && !json.isNull("volume")) {
                    json.optInt("volume", -1).takeIf { it in 0..100 }
                } else {
                    null
                }
                val muted = json.optBoolean("muted", false)
                val app = if (json.has("app_name") && !json.isNull("app_name")) {
                    json.optString("app_name").trim().ifEmpty { null }
                } else {
                    null
                }
                val title = if (json.has("title") && !json.isNull("title")) {
                    json.optString("title").trim().ifEmpty { null }
                } else {
                    null
                }
                val artist = if (json.has("artist") && !json.isNull("artist")) {
                    json.optString("artist").trim().ifEmpty { null }
                } else {
                    null
                }
                _state.value = _state.value.copy(
                    media = MediaPlaybackState(
                        isPlaying = playing,
                        volume = vol,
                        muted = muted,
                        appName = app,
                        title = title,
                        artist = artist,
                    ),
                )
            }

            "clipboard_data" -> {
                val text = json.optString("text")
                _clipboardReceived.tryEmit(text)
            }

            "action_ack" -> {
                val message = json.optString("message").trim()
                if (message.isNotEmpty()) {
                    _actionAcks.tryEmit(message)
                }
            }

            "file_offer" -> {
                val id = json.optString("id").trim()
                val name = json.optString("name").trim()
                val size = json.optLong("size", 0L).coerceAtLeast(0L)
                val mime = json.optString("mime", "application/octet-stream").trim()
                    .ifEmpty { "application/octet-stream" }
                val createdAt = json.optLong("created_at", 0L)
                if (id.isNotEmpty() && name.isNotEmpty()) {
                    _fileOfferArrived.tryEmit(
                        IncomingFileOffer(
                            id = id,
                            name = name,
                            size = size,
                            mime = mime,
                            createdAtSec = createdAt,
                        ),
                    )
                }
            }

            "file_removed" -> {
                val id = json.optString("id").trim()
                if (id.isNotEmpty()) {
                    _fileOfferRemoved.tryEmit(id)
                }
            }

            "pong" -> {
                val sent = json.optLong("ts", lastPingSentMs)
                val rtt = (System.currentTimeMillis() - sent).coerceIn(1, 9999).toInt()
                val cur = _state.value.phase
                if (cur is ConnPhase.Connected) {
                    _state.value = _state.value.copy(phase = cur.copy(rttMs = rtt))
                }
            }

            "error" -> {
                val code = json.optString("code")
                val message = json.optString("message", "连接异常")
                when (code) {
                    "revoked" -> {
                        currentServerId?.let { store.removeHost(it) }
                        currentCred = null
                        wantsConnection = false
                        _toasts.tryEmit(message)
                        _state.value = _state.value.copy(phase = ConnPhase.Idle, fileToken = null)
                    }
                    "disconnected" -> {
                        wantsConnection = false
                        _toasts.tryEmit(message)
                        gestureSwitcherActive = false
                        _state.value = _state.value.copy(
                            phase = ConnPhase.Idle,
                            fileToken = null,
                            appSwitcherActive = false,
                        )
                    }
                    "replaced" -> {
                        // Another session for this same device took over: stop reconnecting cleanly (no ping-pong loop).
                        wantsConnection = false
                        pingJob?.cancel()
                        reconnectJob?.cancel()
                        closeUdpFastPath()
                        releaseWifiLock()
                        gestureSwitcherActive = false
                        _state.value = _state.value.copy(
                            phase = ConnPhase.Offline(message),
                            fileToken = null,
                            appSwitcherActive = false,
                        )
                    }
                    "busy" -> {
                        wantsConnection = false
                        _toasts.tryEmit(message)
                        _state.value = _state.value.copy(phase = ConnPhase.Busy(message), fileToken = null)
                    }
                    "no_accessibility" -> {
                        _state.value = _state.value.copy(hostTrusted = false)
                        _toasts.tryEmit(message)
                    }
                    else -> _toasts.tryEmit(message)
                }
            }
        }
    }

    private fun parsePrefs(obj: JSONObject?): HostPrefsState {
        if (obj == null) return _state.value.hostPrefs
        return HostPrefsState(
            naturalScroll = obj.optBoolean("natural_scroll", true),
            g3Up = obj.optString("g3_up", "mission_control"),
            g3Down = obj.optString("g3_down", "app_expose"),
            g3Left = obj.optString("g3_left", "app_prev"),
            g3Right = obj.optString("g3_right", "app_next"),
        )
    }

    fun destroy() {
        stopInternal(clearIntent = true)
    }

    companion object {
        @Volatile
        private var instance: PalmConnection? = null

        fun shared(context: Context, store: PrefsStore): PalmConnection =
            instance ?: synchronized(this) {
                instance ?: PalmConnection(context.applicationContext, store).also { instance = it }
            }
    }
}
