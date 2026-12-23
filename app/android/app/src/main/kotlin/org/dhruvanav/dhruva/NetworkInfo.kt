// SPDX-License-Identifier: GPL-3.0-or-later

package org.dhruvanav.dhruva

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.Handler
import android.os.Looper

/**
 * Whether the network in use is metered (mobile data), for the chart
 * downloader. Needs ACCESS_NETWORK_STATE. Changes are reported on the
 * main thread, once per change.
 */
class NetworkInfo(context: Context) {
    private val cm =
        context.applicationContext.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager
    private val main = Handler(Looper.getMainLooper())
    private var callback: ConnectivityManager.NetworkCallback? = null
    private var last: Boolean? = null

    /** True on mobile data or another metered network. */
    fun isMetered(): Boolean = cm.isActiveNetworkMetered

    /** Call [onChange] with the new flag each time it changes. */
    fun start(onChange: (Boolean) -> Unit) {
        stop()
        last = isMetered()
        val cb = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                val metered = !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
                main.post {
                    if (callback == null || last == metered) return@post
                    last = metered
                    onChange(metered)
                }
            }
        }
        callback = cb
        try {
            cm.registerDefaultNetworkCallback(cb)
        } catch (_: Exception) {
            // Refused (too many callbacks, or no permission): no changes
            // are reported; isMetered() still answers.
            callback = null
        }
    }

    fun stop() {
        val cb = callback ?: return
        callback = null
        try { cm.unregisterNetworkCallback(cb) } catch (_: Exception) {}
    }
}
