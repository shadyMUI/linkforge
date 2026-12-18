package com.linkforge.app.ui

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.linkforge.app.LinkForgeApp
import com.linkforge.app.data.Pin
import com.linkforge.app.data.addressOf
import com.linkforge.app.update.UpdateState
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Survives rotation; owns no Android views. */
class OnboardingViewModel(application: Application) : AndroidViewModel(application) {

    private val graph = (application as LinkForgeApp).graph

    init {
        graph.updates.autoCheck()
    }

    val connection = graph.session.state
    val peers = graph.discovery.peers
    val mirroring = graph.mirror.active
    val remoteEnabled = graph.remote.enabled
    val proState = graph.pro.state
    val update = graph.updates.state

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
        graph.session.connectPinned(graph.discovery.peers.value.addressOf(pin) ?: pin)
    }

    /** Return to the last desktop when the app opens. */
    fun connectLast() {
        graph.session.connectLast()
    }

    fun retryNow() {
        graph.session.retryNow()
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

    fun activatePro() {
        graph.pro.activate()
    }

    fun refreshPro() {
        graph.pro.refresh()
    }

    fun openShizuku() {
        graph.pro.openShizuku()
    }

    fun checkUpdate() {
        graph.updates.check()
    }

    fun downloadUpdate() {
        graph.updates.download()
    }

    fun installUpdate() {
        val current = update.value
        when (current) {
            is UpdateState.Ready -> graph.updates.install(current.file)
            is UpdateState.NeedsPermission -> graph.updates.install(current.file)
            else -> Unit
        }
    }

    fun openUpdateSettings() {
        graph.updates.openInstallSettings()
    }

    fun refreshUpdatePermission() {
        graph.updates.refreshPermission()
    }

    override fun onCleared() {
        graph.discovery.stop()
    }
}
