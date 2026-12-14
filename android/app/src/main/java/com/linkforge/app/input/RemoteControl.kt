package com.linkforge.app.input

import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.util.Log
import com.linkforge.app.mirror.MirrorController
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/** One finger in a touch packet, in screen pixels. */
data class TouchPoint(val id: Int, val x: Float, val y: Float)

/**
 * Routes the desktop's input to [LinkForgeAccessibilityService].
 *
 * Events arrive on a Rust runtime thread. They are dropped unless a mirror
 * session runs and the user turned the service on; accepted events are
 * mapped from encoder pixels to screen pixels and posted to the main thread,
 * where the service injects them.
 */
class RemoteControl(private val mirror: MirrorController) {

    private val handler = Handler(Looper.getMainLooper())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    @Volatile
    private var service: LinkForgeAccessibilityService? = null

    private val _enabled = MutableStateFlow(false)

    /** True while the user has the remote-control service turned on. */
    val enabled: StateFlow<Boolean> = _enabled.asStateFlow()

    init {
        scope.launch {
            mirror.active.collect { active ->
                if (!active) {
                    // Never leave a remote finger held down after the mirror ends.
                    service?.touch(ACTION_CANCEL, emptyList(), 0L)
                }
            }
        }
    }

    fun attach(connected: LinkForgeAccessibilityService) {
        service = connected
        _enabled.value = true
    }

    fun detach(disconnected: LinkForgeAccessibilityService) {
        if (service === disconnected) {
            service = null
            _enabled.value = false
        }
    }

    fun onTouch(action: Int, points: List<TouchPoint>, eventTimeMs: Long) {
        if (points.isEmpty()) {
            return
        }
        val mapped = ArrayList<TouchPoint>(points.size)
        for (point in points) {
            val screen = mirror.toScreen(point.x, point.y)
            if (screen == null) {
                Log.d(TAG, "touch dropped outside the shared screen at ${point.x},${point.y}")
                return
            }
            mapped.add(TouchPoint(point.id, screen.x, screen.y))
        }
        Log.d(TAG, "touch action=$action fingers=${mapped.size}")
        post { it.touch(action, mapped, eventTimeMs) }
    }

    fun onScroll(x: Float, y: Float, dx: Float, dy: Float) {
        val point = mirror.toScreen(x, y) ?: return
        val scale = (mirror.screenScale() ?: return) * WHEEL_GAIN
        post { it.scroll(point.x, point.y, dx * scale, dy * scale) }
    }

    fun onKey(keycode: Int, down: Boolean, metaState: Int) {
        if (!mirror.active.value) {
            return
        }
        post { it.key(keycode, down, metaState) }
    }

    /**
     * Open one app. Android lets a background app start another one while it
     * has a bound accessibility service, so this needs remote control on.
     */
    fun launch(intent: Intent): Boolean {
        val target = service ?: return false
        return try {
            target.startActivity(intent)
            true
        } catch (error: RuntimeException) {
            Log.w(TAG, "app not started", error)
            false
        }
    }

    fun onText(text: String) {
        if (!mirror.active.value || text.isEmpty()) {
            return
        }
        post { it.text(text) }
    }

    private fun post(block: (LinkForgeAccessibilityService) -> Unit) {
        handler.post {
            service?.let(block)
        }
    }

    private companion object {
        const val TAG = "LinkForgeRemote"
        const val ACTION_CANCEL = 3

        /** One wheel notch (48 encoder px) moves the content about a line of list items. */
        const val WHEEL_GAIN = 2f
    }
}
