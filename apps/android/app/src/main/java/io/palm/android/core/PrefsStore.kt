package io.palm.android.core

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.util.UUID

enum class ThemeMode { SYSTEM, DARK, LIGHT }

enum class OrientationMode { AUTO, LANDSCAPE, PORTRAIT }

enum class ThreeFingerTapAction(val id: String, val label: String) {
    LOOK_UP("look_up", "查询与预览"),
    MIDDLE_CLICK("middle_click", "中键点击"),
    APP_SWITCHER("app_switcher", "交互式切应用"),
    OFF("off", "关闭"),
    ;

    companion object {
        fun parse(raw: String?): ThreeFingerTapAction = when (raw?.trim()?.lowercase()) {
            "middle_click", "middle" -> MIDDLE_CLICK
            "app_switcher", "switcher" -> APP_SWITCHER
            "off", "none" -> OFF
            else -> LOOK_UP
        }
    }
}

enum class UpdateChannel(val id: String, val label: String, val subtitle: String) {
    STABLE("stable", "稳定版", "仅推送正式发布的稳定版本（推荐）"),
    BETA("beta", "预览版", "包含最新 Beta / RC 预发布版本与正式版"),
    ;

    companion object {
        fun parse(raw: String?): UpdateChannel = when (raw?.trim()?.lowercase()) {
            "beta", "preview", "prerelease", "pre", "nightly" -> BETA
            else -> STABLE
        }
    }
}

data class PairedHost(
    val serverId: String,
    val name: String,
    val address: String,
    val os: String,
    val cred: String,
    val lastUsedMs: Long,
)

data class AppPrefs(
    val sensitivity: Float = 1.0f,
    val scrollSpeed: Float = 1.0f,
    val acceleration: Boolean = true,
    val tapToClick: Boolean = true,
    val tapAndDrag: Boolean = true,
    val longPressDrag: Boolean = true,
    val longPressMs: Int = 420,
    val threeFingerTapAction: ThreeFingerTapAction = ThreeFingerTapAction.LOOK_UP,
    val showGestureBar: Boolean = true,
    val pinchToZoom: Boolean = true,
    val showClickBar: Boolean = false,
    val immersiveFullscreen: Boolean = false,
    val volumeKeysControlHost: Boolean = true,
    val hapticsEnabled: Boolean = true,
    val keepScreenOn: Boolean = true,
    val themeMode: ThemeMode = ThemeMode.SYSTEM,
    val orientationMode: OrientationMode = OrientationMode.AUTO,
    val imeLiveMode: Boolean = true,
    val onboardingDismissed: Boolean = false,
    val gestureConflictTipDismissed: Boolean = false,
    val updateChannel: UpdateChannel = UpdateChannel.STABLE,
    val autoCheckUpdates: Boolean = true,
    val updateSource: String = "",
    val ignoredUpdateVersion: String = "",
    val lastUpdateCheckMs: Long = 0L,
)

/**
 * Reactive persistence for Palm v2 preferences and paired computers.
 */
class PrefsStore(context: Context) {
    private val sp = context.getSharedPreferences("palm_v2", Context.MODE_PRIVATE)

    val deviceId: String = sp.getString("device_id", null)
        ?: UUID.randomUUID().toString().also { sp.edit().putString("device_id", it).apply() }

    private val _prefs = MutableStateFlow(loadPrefs())
    val prefs: StateFlow<AppPrefs> = _prefs.asStateFlow()

    private val _hosts = MutableStateFlow(loadHosts())
    val hosts: StateFlow<List<PairedHost>> = _hosts.asStateFlow()

    var lastServerId: String?
        get() = sp.getString("last_server_id", null)
        set(value) = sp.edit().putString("last_server_id", value).apply()

    fun updatePrefs(transform: (AppPrefs) -> AppPrefs) {
        val next = transform(_prefs.value)
        _prefs.value = next
        sp.edit()
            .putFloat("sens", next.sensitivity)
            .putFloat("scroll_speed", next.scrollSpeed)
            .putBoolean("accel", next.acceleration)
            .putBoolean("tap_click", next.tapToClick)
            .putBoolean("tap_drag", next.tapAndDrag)
            .putBoolean("lp_drag", next.longPressDrag)
            .putInt("lp_ms", next.longPressMs)
            .putString("three_tap_action", next.threeFingerTapAction.id)
            .putBoolean("gesture_bar", next.showGestureBar)
            .putBoolean("pinch_zoom", next.pinchToZoom)
            .putBoolean("click_bar", next.showClickBar)
            .putBoolean("immersive_fs", next.immersiveFullscreen)
            .putBoolean("vol_keys_host", next.volumeKeysControlHost)
            .putBoolean("haptics", next.hapticsEnabled)
            .putBoolean("keep_on", next.keepScreenOn)
            .putString("theme", next.themeMode.name)
            .putString("orientation_mode", next.orientationMode.name)
            .putBoolean("ime_live", next.imeLiveMode)
            .putBoolean("onboarded", next.onboardingDismissed)
            .putBoolean("conflict_tip_dismissed", next.gestureConflictTipDismissed)
            .putString("update_channel", next.updateChannel.id)
            .putBoolean("auto_check_updates", next.autoCheckUpdates)
            .putString("update_source", next.updateSource)
            .putString("ignored_update_ver", next.ignoredUpdateVersion)
            .putLong("last_update_check_ms", next.lastUpdateCheckMs)
            .apply()
    }

    fun upsertHost(host: PairedHost) {
        val list = _hosts.value.toMutableList()
        val idx = list.indexOfFirst { it.serverId == host.serverId }
        if (idx >= 0) {
            list[idx] = host
        } else {
            list.add(0, host)
        }
        val sorted = list.sortedByDescending { it.lastUsedMs }
        _hosts.value = sorted
        saveHosts(sorted)
        lastServerId = host.serverId
    }

    fun updateHostAddressIfKnown(serverId: String, newAddress: String, newName: String? = null) {
        val list = _hosts.value.toMutableList()
        val idx = list.indexOfFirst { it.serverId == serverId }
        if (idx < 0) return
        val old = list[idx]
        if (old.address == newAddress && (newName == null || old.name == newName)) return
        list[idx] = old.copy(
            address = newAddress,
            name = newName?.takeIf { it.isNotBlank() } ?: old.name,
        )
        _hosts.value = list
        saveHosts(list)
    }

    fun removeHost(serverId: String) {
        val filtered = _hosts.value.filterNot { it.serverId == serverId }
        _hosts.value = filtered
        saveHosts(filtered)
        if (lastServerId == serverId) {
            lastServerId = null
        }
    }

    fun findHostById(serverId: String): PairedHost? = _hosts.value.firstOrNull { it.serverId == serverId }

    private fun loadPrefs(): AppPrefs = AppPrefs(
        sensitivity = sp.getFloat("sens", 1.0f),
        scrollSpeed = sp.getFloat("scroll_speed", 1.0f),
        acceleration = sp.getBoolean("accel", true),
        tapToClick = sp.getBoolean("tap_click", true),
        tapAndDrag = sp.getBoolean("tap_drag", true),
        longPressDrag = sp.getBoolean("lp_drag", true),
        longPressMs = sp.getInt("lp_ms", 420),
        threeFingerTapAction = sp.getString("three_tap_action", null)?.let {
            ThreeFingerTapAction.parse(it)
        } ?: if (sp.contains("three_mid_click") && !sp.getBoolean("three_mid_click", true)) {
            ThreeFingerTapAction.OFF
        } else {
            ThreeFingerTapAction.LOOK_UP
        },
        showGestureBar = sp.getBoolean("gesture_bar", true),
        pinchToZoom = sp.getBoolean("pinch_zoom", true),
        showClickBar = sp.getBoolean("click_bar", false),
        immersiveFullscreen = sp.getBoolean("immersive_fs", false),
        volumeKeysControlHost = sp.getBoolean("vol_keys_host", true),
        hapticsEnabled = sp.getBoolean("haptics", true),
        keepScreenOn = sp.getBoolean("keep_on", true),
        themeMode = runCatching { ThemeMode.valueOf(sp.getString("theme", "SYSTEM") ?: "SYSTEM") }
            .getOrDefault(ThemeMode.SYSTEM),
        orientationMode = runCatching {
            OrientationMode.valueOf(sp.getString("orientation_mode", "AUTO") ?: "AUTO")
        }.getOrDefault(OrientationMode.AUTO),
        imeLiveMode = sp.getBoolean("ime_live", true),
        onboardingDismissed = sp.getBoolean("onboarded", false),
        gestureConflictTipDismissed = sp.getBoolean("conflict_tip_dismissed", false),
        updateChannel = UpdateChannel.parse(sp.getString("update_channel", "stable")),
        autoCheckUpdates = sp.getBoolean("auto_check_updates", true),
        updateSource = sp.getString("update_source", "") ?: "",
        ignoredUpdateVersion = sp.getString("ignored_update_ver", "") ?: "",
        lastUpdateCheckMs = sp.getLong("last_update_check_ms", 0L),
    )

    private fun loadHosts(): List<PairedHost> {
        val raw = sp.getString("hosts_v2", null) ?: return emptyList()
        return runCatching {
            val arr = JSONArray(raw)
            (0 until arr.length()).map { i ->
                val o = arr.getJSONObject(i)
                PairedHost(
                    serverId = o.getString("serverId"),
                    name = o.optString("name", "Mac"),
                    address = o.getString("address"),
                    os = o.optString("os", "macos"),
                    cred = o.getString("cred"),
                    lastUsedMs = o.optLong("lastUsedMs", 0L),
                )
            }.sortedByDescending { it.lastUsedMs }
        }.getOrDefault(emptyList())
    }

    private fun saveHosts(list: List<PairedHost>) {
        val arr = JSONArray()
        for (h in list) {
            arr.put(JSONObject().apply {
                put("serverId", h.serverId)
                put("name", h.name)
                put("address", h.address)
                put("os", h.os)
                put("cred", h.cred)
                put("lastUsedMs", h.lastUsedMs)
            })
        }
        sp.edit().putString("hosts_v2", arr.toString()).apply()
    }

    companion object {
        @Volatile
        private var instance: PrefsStore? = null

        fun shared(context: Context): PrefsStore =
            instance ?: synchronized(this) {
                instance ?: PrefsStore(context.applicationContext).also { instance = it }
            }
    }
}
