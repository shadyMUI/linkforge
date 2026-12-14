package com.linkforge.app.ui

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.linkforge.app.LinkForgeApp
import com.linkforge.app.data.Pin
import com.linkforge.app.session.ConnectionState
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/** Survives rotation; owns no Android views. */
class OnboardingViewModel(application: Application) : AndroidViewModel(application) {

    private val graph = (application as LinkForgeApp).graph

    val connection = graph.session.state
    val peers = graph.discovery.peers
    val mirroring = graph.mirror.active
    val remoteEnabled = graph.remote.enabled

    private val _pins = MutableStateFlow(graph.pinStore.all())
    val pins: StateFlow<List<Pin>> = _pins.asStateFlow()

    fun refreshPins() {
        _pins.value = graph.pinStore.all()
    }

    fun startDiscovery() {
        graph.discovery.start(viewModelScope)
    }

    fun stopDiscovery() {
        graph.discovery.stop()
    }

    fun connect(uri: String) {
        graph.session.connectWithPairing(uri)
    }

    fun connect(pin: Pin) {
        // The desktop picks a new UDP port on every start. Prefer the address
        // it advertises now; the session still checks the full pinned
        // fingerprint, so a spoofed advertisement cannot redirect it.
        val live = graph.discovery.peers.value.firstOrNull { peer ->
            peer.fingerprintPrefix.isNotEmpty() &&
                pin.fingerprint.startsWith(peer.fingerprintPrefix) &&
                peer.addresses.isNotEmpty()
        }
        val target = if (live != null) {
            val address = live.addresses.firstOrNull { !it.contains(':') } ?: live.addresses.first()
            pin.copy(lastAddress = address, lastPort = live.port.toInt())
        } else {
            pin
        }
        graph.session.connectPinned(target)
    }

    /** Return to the last desktop when the app opens. */
    fun connectLast() {
        val pin = graph.pinStore.all().maxByOrNull { it.pairedAtEpochMs } ?: return
        if (graph.session.stayDisconnected || !graph.session.state.value.isOffline()) {
            return
        }
        viewModelScope.launch {
            // Give mDNS a moment: the desktop may have a new address.
            delay(DISCOVERY_WAIT_MS)
            if (graph.session.state.value.isOffline()) {
                connect(pin)
            }
        }
    }

    fun disconnect() {
        graph.session.disconnect()
    }

    fun stopMirror() {
        graph.mirror.stop("stopped on the phone")
    }

    fun sendClipboard() {
        graph.session.sendClipboard()
    }

    override fun onCleared() {
        graph.discovery.stop()
    }

    private companion object {
        const val DISCOVERY_WAIT_MS = 1_500L

        fun ConnectionState.isOffline(): Boolean =
            this is ConnectionState.Idle || this is ConnectionState.Failed
    }
}
