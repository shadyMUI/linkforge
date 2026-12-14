package com.linkforge.app.session

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Ends a wait early when the desktop may be reachable again: the phone joins a
 * Wi-Fi network, its screen turns on, or the app asks for it.
 *
 * A sleeping phone does not run timers, so waiting alone could take hours.
 */
class LinkWaker(private val context: Context) {

    private val signals = Channel<Unit>(Channel.CONFLATED)
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)

    fun wake() {
        signals.trySend(Unit)
    }

    /** True when a signal came before [timeoutMs]. */
    suspend fun await(timeoutMs: Long): Boolean =
        withTimeoutOrNull(timeoutMs) { signals.receive() } != null

    /** Listen to the system while [block] runs. */
    suspend fun <T> listening(block: suspend () -> T): T {
        val wifi = NetworkRequest.Builder()
            .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
            // A home network without internet access is enough for LinkForge.
            .removeCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .build()
        // Objects of this call: a new wait can start before the old one ended.
        val network = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = wake()
        }
        val screen = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = wake()
        }
        connectivity.registerNetworkCallback(wifi, network)
        context.registerReceiver(screen, IntentFilter(Intent.ACTION_SCREEN_ON))
        try {
            return block()
        } finally {
            connectivity.unregisterNetworkCallback(network)
            context.unregisterReceiver(screen)
        }
    }
}
