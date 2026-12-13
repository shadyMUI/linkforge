package com.linkforge.app.data

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import uniffi.linkforge_core.DiscoveredPeerInfo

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

    private companion object {
        const val POLL_INTERVAL_MS = 1_000L
    }
}
