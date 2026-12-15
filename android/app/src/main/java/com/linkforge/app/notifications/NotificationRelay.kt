package com.linkforge.app.notifications

import android.util.Log
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.linkforge_core.RemoteNotification

/**
 * Holds the newest notification list and the live desktop sink.
 *
 * [NotificationListener] publishes after every change. Sends are debounced so
 * a burst of notifications becomes one message, and the session controller
 * receives the current list as soon as it sets a sink.
 */
object NotificationRelay {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private var sink: ((List<RemoteNotification>) -> Unit)? = null
    private var latest: List<RemoteNotification> = emptyList()
    private var pending: Job? = null
    private var service: NotificationListener? = null

    /** The system bound the listener; commands can reach it now. */
    @Synchronized
    fun attach(listener: NotificationListener) {
        service = listener
    }

    /** The system unbound the listener; commands must fail cleanly. */
    @Synchronized
    fun detach() {
        service = null
    }

    /** True while the system has the listener bound. */
    @Synchronized
    fun isAttached(): Boolean = service != null

    /** Ask the phone to dismiss one notification. */
    fun dismiss(key: String): Boolean {
        val listener = currentService()
        if (listener == null) {
            Log.w(TAG, "no listener attached for dismiss")
            return false
        }
        return listener.dismiss(key)
    }

    /** Send reply text to one notification. */
    fun reply(key: String, actionIndex: Int, text: String): Boolean =
        currentService()?.reply(key, actionIndex, text) ?: false

    @Synchronized
    private fun currentService(): NotificationListener? = service

    /** Set the desktop sender, or clear it when the session ends. */
    @Synchronized
    fun setSink(newSink: ((List<RemoteNotification>) -> Unit)?) {
        sink = newSink
        pending?.cancel()
        pending = null
        if (newSink != null) {
            newSink(latest)
        }
    }

    /** Replace the cached list and send it to the desktop after a short delay. */
    @Synchronized
    fun publish(items: List<RemoteNotification>) {
        latest = items
        val target = sink
        pending?.cancel()
        pending = scope.launch {
            delay(SEND_DELAY_MS)
            target?.invoke(current())
        }
    }

    @Synchronized
    private fun current(): List<RemoteNotification> = latest

    private const val SEND_DELAY_MS = 250L
    private const val TAG = "LinkForgeNotify"
}
