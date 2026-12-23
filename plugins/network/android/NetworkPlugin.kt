package dev.nilk.plugins.network

import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import dev.nilk.NilkCall
import dev.nilk.NilkPlugin
import dev.nilk.NilkPluginHost

/** nilk-network on Android: the default network, from ConnectivityManager. */
class NetworkPlugin : NilkPlugin {
    override val channel = "nilk.network"
    private lateinit var host: NilkPluginHost

    /** Set and cleared on the main thread. */
    private var callback: ConnectivityManager.NetworkCallback? = null
    /** The status last sent, so a change that doesn't alter it isn't sent. */
    private val lock = Any()
    private var last: Map<String, Any>? = null

    override fun attach(host: NilkPluginHost) {
        this.host = host
    }

    private val manager: ConnectivityManager
        get() = host.context.getSystemService(ConnectivityManager::class.java)

    override fun onCall(call: NilkCall) {
        when (call.method) {
            "get" -> call.success(current())
            else -> call.error("unimplemented", "nilk.network has no ${call.method}")
        }
    }

    override fun onListen(event: String) {
        if (event != "change" || callback != null) return
        val cb = object : ConnectivityManager.NetworkCallback() {
            // Called on ConnectivityThread.
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                send(status(caps))
            }

            // The default network may already be another one, so ask.
            override fun onLost(network: Network) {
                send(current())
            }
        }
        synchronized(lock) { last = null }
        manager.registerDefaultNetworkCallback(cb)
        callback = cb
        // The callback reports a network that is up, but not that there is
        // none: send what there is now.
        send(current())
    }

    override fun onCancel(event: String) {
        if (event != "change") return
        callback?.let { manager.unregisterNetworkCallback(it) }
        callback = null
    }

    private fun current(): Map<String, Any> {
        val m = manager
        return status(m.activeNetwork?.let { m.getNetworkCapabilities(it) })
    }

    private fun send(status: Map<String, Any>) {
        val changed = synchronized(lock) {
            if (last == status) false else { last = status; true }
        }
        if (changed) host.emit(channel, "change", status)
    }

    companion object {
        /** As `NetworkStatus` in Rust. */
        fun status(caps: NetworkCapabilities?): Map<String, Any> {
            // INTERNET, not VALIDATED: a network whose check never passes
            // (a firewall blocking Google's check server) would leave the
            // app offline for good. A captive portal counts as online.
            val online = caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
            val connection = when {
                !online || caps == null -> "none"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
                else -> "other"
            }
            val metered = online &&
                caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) != true
            return mapOf("online" to online, "connection" to connection, "metered" to metered)
        }
    }
}
