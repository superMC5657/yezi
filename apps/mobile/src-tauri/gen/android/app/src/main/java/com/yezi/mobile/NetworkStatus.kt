package com.yezi.mobile

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.Proxy
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import androidx.core.content.ContextCompat
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject

internal fun readableProxy(host: String?, port: Int, pac: Boolean): Boolean =
    !pac && !host.isNullOrBlank() && port in 1..65535 &&
        host.none { it.isWhitespace() || it in "@/\\?#" }

// All observations run on the main looper. A queued callback reads the current
// default network, never fields from a network which might have been lost.
internal class NetworkStatus(private val context: Context) {
    private val main = Handler(Looper.getMainLooper())
    private val manager = context.getSystemService(ConnectivityManager::class.java)
    private var channel: Channel? = null

    private val changes = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) = changed()
        override fun onLost(network: Network) = changed()
        override fun onLinkPropertiesChanged(network: Network, properties: LinkProperties) = changed()
        private fun changed() {
            main.post { publish() }
        }
    }

    private val proxies = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = publish()
    }

    private fun proxy(): JSObject {
        val info = checkNotNull(manager).defaultProxy
            ?: return JSObject().apply { put("kind", "direct") }
        val host = info.host
        check(readableProxy(host, info.port, info.pacFileUrl != Uri.EMPTY))
        return JSObject().apply {
            put("kind", "manual")
            put("host", host)
            put("port", info.port)
            put("exclusions", JSArray(info.exclusionList))
        }
    }

    private fun publish() {
        val listener = channel ?: return
        val id = runCatching { manager?.activeNetwork?.networkHandle }.getOrNull() ?: 0L
        val facts = runCatching { proxy() }.getOrElse {
            JSObject().apply { put("kind", "unavailable") }
        }
        listener.send(JSObject().apply {
            put("sequence", SystemClock.elapsedRealtimeNanos())
            put("network", id)
            put("proxy", facts)
        })
    }

    fun start(invoke: Invoke) {
        try {
            val target = invoke.parseArgs(Channel::class.java)
            if (channel?.id != target.id) {
                stop()
                channel = target
                checkNotNull(manager).registerDefaultNetworkCallback(changes)
                ContextCompat.registerReceiver(context, proxies, IntentFilter(Proxy.PROXY_CHANGE_ACTION),
                    ContextCompat.RECEIVER_NOT_EXPORTED)
            }
            publish()
            invoke.resolve(JSObject())
        } catch (_: Exception) {
            stop()
            invoke.reject("network_unavailable")
        }
    }

    fun stop() {
        if (channel == null) return
        channel = null
        runCatching { manager?.unregisterNetworkCallback(changes) }
        runCatching { context.unregisterReceiver(proxies) }
    }
}
