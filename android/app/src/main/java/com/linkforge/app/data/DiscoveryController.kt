package com.linkforge.app.data

import android.content.Context
import android.net.wifi.WifiManager
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.linkforge_core.DiscoveredPeerInfo
import uniffi.linkforge_core.LinkException

/**
 * [pin] with the address it advertises now, or null when it is not in the
 * list. The session still checks the full pinned fingerprint, so a spoofed
 * advertisement cannot redirect it.
 */
fun List<DiscoveredPeerInfo>.addressOf(pin: Pin): Pin? {
    val live = firstOrNull { peer ->
        peer.fingerprintPrefix.isNotEmpty() &&
            pin.fingerprint.startsWith(peer.fingerprintPrefix) &&
            peer.addresses.isNotEmpty()
    } ?: return null
    val address = live.addresses.firstOrNull { !it.contains(':') } ?: live.addresses.first()
    return pin.copy(lastAddress = address, lastPort = live.port.toInt())
}

/**
 * Runs the Rust mDNS browser while the pairing screen is visible.
 *
 * mDNS only finds candidates. A peer can be dialled after its QR code was
 * scanned once; discovery data alone never pairs a device.
 */
class DiscoveryController {

    private val discovery = uniffi.linkforge_core.Discovery()

    private val _peers = MutableStateFlow<List<DiscoveredPeerInfo>>(emptyList())
    val peers: StateFlow<List<DiscoveredPeerInfo>> = _peers.asStateFlow()

    private var job: Job? = null

    fun start(scope: CoroutineScope) {
        if (job?.isActive == true) {
            return
        }
        job = scope.launch {
            _peers.value = emptyList()
            try {
                discovery.start()
            } catch (error: Exception) {
                _peers.value = emptyList()
                return@launch
            }
            try {
                while (isActive) {
                    _peers.value = discovery.peers()
                    delay(POLL_INTERVAL_MS)
                }
            } finally {
                discovery.stop()
            }
        }
    }

    fun stop() {
        job?.cancel()
        job = null
        discovery.stop()
        _peers.value = emptyList()
    }

    companion object {
        private const val POLL_INTERVAL_MS = 1_000L
        private const val SEARCH_POLL_MS = 300L
        private const val SEARCH_FOR_MS = 4_000L
        private const val MULTICAST_TAG = "linkforge-search"

        /** Look for [pin] on the network; null when it does not show up. */
        suspend fun find(context: Context, pin: Pin): Pin? {
            val lock = context.getSystemService(WifiManager::class.java)
                ?.createMulticastLock(MULTICAST_TAG)
            val browser = uniffi.linkforge_core.Discovery()
            return try {
                lock?.acquire()
                browser.start()
                withTimeoutOrNull(SEARCH_FOR_MS) {
                    var found = browser.peers().addressOf(pin)
                    while (found == null) {
                        delay(SEARCH_POLL_MS)
                        found = browser.peers().addressOf(pin)
                    }
                    found
                }
            } catch (error: LinkException) {
                null
            } finally {
                browser.stop()
                browser.close()
                lock?.let { if (it.isHeld) it.release() }
            }
        }
    }
}
