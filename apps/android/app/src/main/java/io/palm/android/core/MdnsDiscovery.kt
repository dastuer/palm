package io.palm.android.core

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.util.Log
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.net.Inet4Address
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

data class DiscoveredHost(
    val serviceName: String,
    val serverId: String,
    val displayName: String,
    val os: String,
    val host: String,
    val port: Int,
) {
    val address: String get() = "$host:$port"
}

/**
 * Native Android mDNS (`_palm._tcp.`) discovery using `NsdManager` + `WifiManager.MulticastLock`.
 * Automatically resolves nearby Palm computers and updates saved host IPs if DHCP changed.
 */
class MdnsDiscovery(
    context: Context,
    private val onHostResolved: (DiscoveredHost) -> Unit = {},
) {
    private val nsd = context.applicationContext.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val wifi = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
    private val executor = Executors.newSingleThreadExecutor()

    private val _hosts = MutableStateFlow<List<DiscoveredHost>>(emptyList())
    val hosts: StateFlow<List<DiscoveredHost>> = _hosts.asStateFlow()

    private val _scanning = MutableStateFlow(false)
    val scanning: StateFlow<Boolean> = _scanning.asStateFlow()

    private val foundMap = ConcurrentHashMap<String, DiscoveredHost>()
    private var multicastLock: WifiManager.MulticastLock? = null
    private var listener: NsdManager.DiscoveryListener? = null

    fun start() {
        if (listener != null) return
        runCatching {
            multicastLock = wifi.createMulticastLock("palm_mdns").apply {
                setReferenceCounted(false)
                acquire()
            }
        }
        foundMap.clear()
        _hosts.value = emptyList()

        val l = object : NsdManager.DiscoveryListener {
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                Log.w(TAG, "mDNS start failed: $errorCode")
                _scanning.value = false
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                _scanning.value = false
            }

            override fun onDiscoveryStarted(serviceType: String) {
                _scanning.value = true
            }

            override fun onDiscoveryStopped(serviceType: String) {
                _scanning.value = false
            }

            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                if (!serviceInfo.serviceType.contains("_palm._tcp")) return
                resolve(serviceInfo)
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                foundMap.remove(serviceInfo.serviceName)
                publish()
            }
        }
        listener = l
        runCatching {
            nsd.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, l)
        }.onFailure {
            Log.w(TAG, "discoverServices threw", it)
            listener = null
            _scanning.value = false
        }
    }

    fun stop() {
        listener?.let { l ->
            runCatching { nsd.stopServiceDiscovery(l) }
        }
        listener = null
        _scanning.value = false
        runCatching {
            if (multicastLock?.isHeld == true) multicastLock?.release()
        }
        multicastLock = null
    }

    @Suppress("DEPRECATION")
    private fun resolve(info: NsdServiceInfo) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            runCatching {
                nsd.registerServiceInfoCallback(
                    info,
                    executor,
                    object : NsdManager.ServiceInfoCallback {
                        override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {}
                        override fun onServiceUpdated(updated: NsdServiceInfo) {
                            handleResolved(updated)
                            runCatching { nsd.unregisterServiceInfoCallback(this) }
                        }
                        override fun onServiceLost() {
                            foundMap.remove(info.serviceName)
                            publish()
                            runCatching { nsd.unregisterServiceInfoCallback(this) }
                        }
                        override fun onServiceInfoCallbackUnregistered() {}
                    },
                )
            }
        } else {
            runCatching {
                nsd.resolveService(
                    info,
                    object : NsdManager.ResolveListener {
                        override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {}
                        override fun onServiceResolved(resolved: NsdServiceInfo) {
                            handleResolved(resolved)
                        }
                    },
                )
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun handleResolved(info: NsdServiceInfo) {
        val ip = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            info.hostAddresses.firstOrNull { it is Inet4Address }?.hostAddress
                ?: info.hostAddresses.firstOrNull()?.hostAddress
        } else {
            info.host?.hostAddress
        } ?: return
        val port = info.port
        if (port <= 0) return

        val attrs = info.attributes
        val proto = attrs["proto"]?.decodeToString()?.toIntOrNull() ?: 0
        if (proto != ProtocolV2.VERSION) return

        val id = attrs["id"]?.decodeToString()?.takeIf { it.isNotBlank() } ?: "$ip:$port"
        val name = attrs["name"]?.decodeToString()?.takeIf { it.isNotBlank() } ?: info.serviceName
        val os = attrs["os"]?.decodeToString()?.takeIf { it.isNotBlank() } ?: "macos"

        val host = DiscoveredHost(
            serviceName = info.serviceName,
            serverId = id,
            displayName = name,
            os = os,
            host = ip,
            port = port,
        )
        foundMap[info.serviceName] = host
        publish()
        onHostResolved(host)
    }

    private fun publish() {
        _hosts.value = foundMap.values
            .distinctBy { it.serverId }
            .sortedBy { it.displayName.lowercase() }
    }

    companion object {
        private const val TAG = "PalmMdns"
        private const val SERVICE_TYPE = "_palm._tcp."
    }
}
