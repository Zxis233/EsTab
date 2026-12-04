package esing.estab.tablet

import android.app.Activity
import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.util.Log
import android.view.KeyEvent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.edit
import java.net.Inet4Address
import org.json.JSONArray
import org.json.JSONException

internal enum class LinkMode(val title: String, val usesWifi: Boolean = true) {
    WIFI_CONNECT("连接电脑"),
    WIFI_WAIT("等待电脑"),
    USB("USB", usesWifi = false),
}

internal enum class LinkPhase {
    IDLE, CONNECTING, WAITING, CONNECTED, FAILED;

    val active: Boolean
        get() = this == CONNECTING || this == WAITING || this == CONNECTED
}

internal data class LinkStatus(val phase: LinkPhase, val detail: String)

internal class TabletSession(private val activity: Activity) {
    private val preferences = activity.getSharedPreferences("connections", Context.MODE_PRIVATE)
    private val events = ArrayDeque<String>()
    private var surface: PenSurface? = null
    private var link: TabletLink? = null

    var status by mutableStateOf(LinkStatus(LinkPhase.IDLE, "在电脑上启动 EsTab 接收器"))
        private set
    var diagnosticsVisible by mutableStateOf(false)

    val lastMode: LinkMode?
        get() = LinkMode.entries.find { it.name == preferences.getString("link_mode", "") }
    val wifiHost: String
        get() = preferences.getString("wifi_host", "").orEmpty()
    val hasWifiCredential: Boolean
        get() = wifiCredential().isNotEmpty()
    val fullPressure: Float
        get() = preferences.getFloat("full_pressure", 0f)
    val sendAngles: Boolean
        get() = preferences.getBoolean("send_pen_angles", false)

    val canReconnect: Boolean
        get() = when (lastMode) {
            LinkMode.WIFI_CONNECT -> hasWifiCredential && wifiHost.isNotEmpty()
            LinkMode.WIFI_WAIT -> hasWifiCredential
            LinkMode.USB -> true
            null -> false
        }

    fun createPenSurface(): PenSurface {
        val pen = PenSurface(activity, object : PenSurface.Listener {
            override fun onLog(message: String) = record(message)

            override fun onSample(report: ByteArray) {
                if (link?.offer(report) == false) {
                    disconnect("笔事件发送已停止", LinkPhase.FAILED)
                }
            }

            override fun onResize() {
                if (link != null) disconnect("绘写区尺寸已变，请重新连接")
            }
        })
        pen.setFullPressure(fullPressure)
        pen.setSendPenAngles(sendAngles)
        surface = pen
        return pen
    }

    fun dispatchKey(event: KeyEvent): Boolean {
        val pen = surface ?: return false
        val penKey = pen.handlePenKey(event)
        if (penKey || pen.hasFocus()) {
            val device = if (penKey) " XiaomiSmartPen" else ""
            record(
                "${event.eventTime} KEY ${event.action} code=${KeyEvent.keyCodeToString(event.keyCode)}" +
                    " scan=${event.scanCode} repeat=${event.repeatCount} dev=${event.deviceId}" +
                    " src=0x${event.source.toString(16)}$device",
            )
        }
        return penKey
    }

    fun port(mode: LinkMode): Int = preferences.getInt(portKey(mode), 27183)

    fun hostHistory(): List<String> {
        val hosts = linkedSetOf<String>()
        if (wifiHost.isNotEmpty()) hosts.add(wifiHost)
        try {
            val saved = JSONArray(preferences.getString("wifi_host_history", "[]"))
            for (index in 0 until saved.length()) {
                val address = saved.optString(index).trim()
                if (address.isNotEmpty()) hosts.add(address)
            }
        } catch (error: JSONException) {
            Log.w("EsTab", "Could not read Wi-Fi connection history", error)
        }
        return hosts.toList()
    }

    fun reconnect() {
        val mode = lastMode ?: return
        connect(mode, wifiHost, port(mode).toString(), "")?.let { error ->
            status = LinkStatus(LinkPhase.FAILED, error)
            record(error)
        }
    }

    /** Returns a validation message when a connection cannot start. */
    fun connect(mode: LinkMode, host: String, portText: String, pin: String): String? {
        if (link != null) return "请先断开当前连接"
        val port = portText.trim().toIntOrNull()
        if (port == null || port !in 1..65535) return "端口需在 1 到 65535 之间"

        val address = when (mode) {
            LinkMode.WIFI_CONNECT -> host.trim().ifEmpty { return "请输入电脑的局域网 IP" }
            LinkMode.WIFI_WAIT -> wifiAddress() ?: return "请先让平板接入 Wi-Fi"
            LinkMode.USB -> "127.0.0.1"
        }
        val code = if (mode.usesWifi) {
            if (pin.isNotEmpty() && !WifiPairing.isPin(pin)) return "请输入 6 位数字 PIN"
            pin.ifEmpty { wifiCredential() }.ifEmpty { return "请输入电脑端显示的 6 位 PIN" }
        } else {
            null
        }
        val pen = surface ?: return "绘写区正在准备，请稍后重试"
        if (pen.width !in 2..65535 || pen.height !in 2..65535) {
            return "绘写区正在准备，请稍后重试"
        }

        pen.clearPen()
        pen.requestFocus()
        val wait = mode == LinkMode.WIFI_WAIT
        val target = if (mode.usesWifi) "$address:$port" else "USB · 端口 $port"
        val header = Wire.header(pen.width, pen.height)
        val pending = TabletLink(address, port, code, wait, header, object : TabletLink.Listener {
            override fun onConnected(source: TabletLink, credential: String?) {
                activity.runOnUiThread {
                    if (link != source) return@runOnUiThread
                    preferences.edit {
                        putString("link_mode", mode.name)
                        putInt(portKey(mode), port)
                        if (credential != null) putString("wifi_code", credential)
                        if (mode == LinkMode.WIFI_CONNECT) {
                            val history = linkedSetOf(address)
                            history.addAll(hostHistory())
                            putString("wifi_host", address)
                            putString("wifi_host_history", JSONArray(history).toString())
                        }
                    }
                    val detail = when (mode) {
                        LinkMode.WIFI_CONNECT -> "Wi-Fi · $target"
                        LinkMode.WIFI_WAIT -> "Wi-Fi 等待模式 · $target"
                        LinkMode.USB -> target
                    }
                    status = LinkStatus(LinkPhase.CONNECTED, detail)
                    record("已连接 · $detail")
                }
            }

            override fun onClosed(source: TabletLink, reason: String) {
                activity.runOnUiThread {
                    if (link == source) disconnect(reason, LinkPhase.FAILED)
                }
            }
        })
        link = pending
        status = LinkStatus(if (wait) LinkPhase.WAITING else LinkPhase.CONNECTING, target)
        pending.start()
        return null
    }

    fun disconnect(reason: String = "已断开", phase: LinkPhase = LinkPhase.IDLE) {
        val previous = link
        link = null
        previous?.close()
        surface?.clearPen()
        status = LinkStatus(phase, reason)
        record(reason)
    }

    fun pause() {
        if (link != null) disconnect("App 离开前台，连接已结束")
        else surface?.clearPen()
    }

    // A Wi-Fi link can still be suitable when it is not Android's default network.
    @Suppress("DEPRECATION")
    fun wifiAddress(): String? {
        val manager = activity.getSystemService(ConnectivityManager::class.java)
        for (network in manager.allNetworks) {
            val capabilities = manager.getNetworkCapabilities(network) ?: continue
            if (!capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) continue
            val properties = manager.getLinkProperties(network) ?: continue
            for (linkAddress in properties.linkAddresses) {
                val address = linkAddress.address
                if (address is Inet4Address && !address.isLinkLocalAddress) return address.hostAddress
            }
        }
        return null
    }

    fun savePenSettings(maximum: Float, angles: Boolean) {
        preferences.edit {
            putBoolean("send_pen_angles", angles)
            if (PressureMapping.isCustomMaximum(maximum)) {
                putFloat("full_pressure", maximum)
            } else {
                remove("full_pressure")
            }
        }
        surface?.setFullPressure(maximum)
        surface?.setSendPenAngles(angles)
    }

    fun logSnapshot(): List<String> = events.toList()

    fun clearLog() {
        events.clear()
        surface?.resetLoggedDevice()
    }

    private fun record(message: String) {
        if (events.size == 180) events.removeFirst()
        events.addLast(message)
    }

    private fun wifiCredential(): String =
        WifiPairing.normalizeCredential(preferences.getString("wifi_code", "").orEmpty())

    private fun portKey(mode: LinkMode): String = if (mode.usesWifi) "wifi_port" else "usb_port"
}
