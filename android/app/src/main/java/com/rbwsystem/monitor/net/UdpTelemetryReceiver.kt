package com.rbwsystem.monitor.net

import android.content.Context
import android.net.wifi.WifiManager
import android.util.Log
import com.rbwsystem.monitor.model.TelemetryParser
import com.rbwsystem.monitor.model.TelemetryPayload
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.Inet4Address
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.SocketException
import java.net.SocketTimeoutException

const val DEFAULT_UDP_PORT = 9876
private const val RECEIVE_BUFFER_BYTES = 8192
private const val SOCKET_TIMEOUT_MS = 1000
private const val STALE_THRESHOLD_MS = 2500L

sealed interface ConnectionStatus {
    data object Waiting : ConnectionStatus
    data class Live(val senderIp: String) : ConnectionStatus
    data class Stale(val senderIp: String, val secondsOffline: Int) : ConnectionStatus
}

/**
 * Receives UDP JSON telemetry packets on port 9876.
 * Acquires a `WifiManager.MulticastLock` so MIUI on Redmi 7A does not drop LAN broadcast packets.
 */
class UdpTelemetryReceiver(
    context: Context,
    private val listenPort: Int = DEFAULT_UDP_PORT,
) {
    private val appContext = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    private var listenJob: Job? = null
    private var activeSocket: DatagramSocket? = null

    private val _payload = MutableStateFlow<TelemetryPayload?>(null)
    val payload: StateFlow<TelemetryPayload?> = _payload.asStateFlow()

    private val _status = MutableStateFlow<ConnectionStatus>(ConnectionStatus.Waiting)
    val status: StateFlow<ConnectionStatus> = _status.asStateFlow()

    private val _localIp = MutableStateFlow<String?>(null)
    val localIp: StateFlow<String?> = _localIp.asStateFlow()

    fun start() {
        if (listenJob?.isActive == true) return
        Log.i(TAG, "Starting UDP listener on port $listenPort")

        listenJob = scope.launch {
            _localIp.value = findLocalLanIpv4()
            Log.i(TAG, "Local IP detected: ${_localIp.value}")

            val wifiManager = appContext.getSystemService(Context.WIFI_SERVICE) as? WifiManager
            val multicastLock = wifiManager?.createMulticastLock("rbw_udp_multicast")?.apply {
                setReferenceCounted(false)
            }
            @Suppress("DEPRECATION")
            val wifiLock = wifiManager?.createWifiLock(
                WifiManager.WIFI_MODE_FULL_HIGH_PERF,
                "rbw_wifi_lock"
            )?.apply {
                setReferenceCounted(false)
            }

            runCatching { multicastLock?.acquire() }
                .onFailure { Log.w(TAG, "MulticastLock acquire failed", it) }
            runCatching { wifiLock?.acquire() }
                .onFailure { Log.w(TAG, "WifiLock acquire failed", it) }

            var socket: DatagramSocket? = null
            try {
                socket = DatagramSocket(null).apply {
                    reuseAddress = true
                    broadcast = true
                    soTimeout = SOCKET_TIMEOUT_MS
                    bind(InetSocketAddress("0.0.0.0", listenPort))
                }
                activeSocket = socket
                Log.i(TAG, "Bound UDP socket to ${socket.localSocketAddress}")

                val buffer = ByteArray(RECEIVE_BUFFER_BYTES)
                val packet = DatagramPacket(buffer, buffer.size)
                var lastSenderIp: String? = null
                var lastPacketAtMs = 0L

                while (isActive) {
                    try {
                        packet.length = buffer.size
                        socket.receive(packet)
                        val json = String(packet.data, packet.offset, packet.length, Charsets.UTF_8)
                        val parsed = TelemetryParser.parse(json).getOrNull()
                        if (parsed != null) {
                            val sender = packet.address?.hostAddress ?: "PC"
                            if (lastSenderIp != sender) {
                                Log.i(TAG, "Receiving telemetry from $sender (${packet.length} bytes)")
                            }
                            lastSenderIp = sender
                            lastPacketAtMs = System.currentTimeMillis()
                            _payload.value = parsed
                            _status.value = ConnectionStatus.Live(sender)
                        } else {
                            Log.w(TAG, "Failed to parse JSON packet (${packet.length} bytes)")
                        }
                    } catch (_: SocketTimeoutException) {
                        val sender = lastSenderIp
                        if (sender != null && lastPacketAtMs > 0L) {
                            val elapsedMs = System.currentTimeMillis() - lastPacketAtMs
                            if (elapsedMs >= STALE_THRESHOLD_MS) {
                                _status.value = ConnectionStatus.Stale(
                                    senderIp = sender,
                                    secondsOffline = (elapsedMs / 1000L).toInt().coerceAtLeast(1),
                                )
                            }
                        }
                        if (_localIp.value == null) {
                            _localIp.value = findLocalLanIpv4()
                        }
                    } catch (e: SocketException) {
                        Log.i(TAG, "Socket closed: ${e.message}")
                        break
                    }
                }
            } catch (e: Exception) {
                Log.e(TAG, "UDP listener failed on port $listenPort", e)
            } finally {
                activeSocket = null
                runCatching { socket?.close() }
                runCatching {
                    if (multicastLock?.isHeld == true) {
                        multicastLock.release()
                    }
                }
                runCatching {
                    if (wifiLock?.isHeld == true) {
                        wifiLock.release()
                    }
                }
            }
        }
    }

    fun stop() {
        val job = listenJob
        listenJob = null
        runCatching { activeSocket?.close() }
        activeSocket = null
        job?.cancel()
    }

    fun refreshLocalIp() {
        scope.launch {
            _localIp.value = findLocalLanIpv4()
        }
    }

    companion object {
        private const val TAG = "RBW_UDP"
    }
}

fun findLocalLanIpv4(): String? {
    return runCatching {
        val interfaces = NetworkInterface.getNetworkInterfaces() ?: return null
        val candidates = ArrayList<Pair<Int, String>>()
        for (iface in interfaces) {
            if (!iface.isUp || iface.isLoopback) continue
            val name = iface.name.lowercase()
            val priority = when {
                name.startsWith("wlan") -> 0
                name.startsWith("rndis") || name.startsWith("usb") -> 1
                name.startsWith("eth") -> 2
                else -> 3
            }
            val addrs = iface.inetAddresses
            while (addrs.hasMoreElements()) {
                val addr = addrs.nextElement()
                if (addr is Inet4Address && !addr.isLoopbackAddress && !addr.isLinkLocalAddress) {
                    addr.hostAddress?.let { candidates.add(priority to it) }
                }
            }
        }
        candidates.minByOrNull { it.first }?.second
    }.getOrNull()
}
