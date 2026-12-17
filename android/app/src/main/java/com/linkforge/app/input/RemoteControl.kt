package com.linkforge.app.input

import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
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
 * Routes the desktop's input to [LinkForgeAccessibilityService] (Base Mode)
 * or to the Pro shell window that owns the display session tag.
 *
 * Events arrive on a Rust runtime thread. They are dropped unless their
 * display session runs. Base events are mapped from encoder pixels to screen
 * pixels and posted to the main thread; Pro events already carry encoder
 * pixels, which match the shell virtual display.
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
                    service?.setScreenOff(false)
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

    fun onTouch(tag: Int, action: Int, points: List<TouchPoint>, eventTimeMs: Long) {
        if (points.isEmpty()) {
            return
        }
        val pro = mirror.proMirrorFor(tag)
        if (pro != null) {
            pro.touch(tag, action, points, eventTimeMs)
            return
        }
        if (!mirror.isBaseActive(tag)) {
            return
        }
        val mapped = ArrayList<TouchPoint>(points.size)
        for (point in points) {
            val screen = mirror.toScreen(point.x, point.y, clamp = action != ACTION_DOWN)
            if (screen == null) {
                Log.d(TAG, "touch dropped outside the shared screen at ${point.x},${point.y}")
                return
            }
            mapped.add(TouchPoint(point.id, screen.x, screen.y))
        }
        Log.d(TAG, "touch action=$action fingers=${mapped.size}")
        post { it.touch(action, mapped, eventTimeMs) }
    }

    fun onScroll(tag: Int, x: Float, y: Float, dx: Float, dy: Float) {
        val pro = mirror.proMirrorFor(tag)
        if (pro != null) {
            pro.scroll(tag, x, y, dx, dy, SystemClock.uptimeMillis())
            return
        }
        if (!mirror.isBaseActive(tag)) {
            return
        }
        val point = mirror.toScreen(x, y) ?: return
        val scale = mirror.screenScale() ?: return
        post { it.scroll(point.x, point.y, dx * scale, dy * scale) }
    }

    fun onKey(tag: Int, keycode: Int, down: Boolean, metaState: Int) {
        if (tag == 0) {
            // Keys from the phone pane are not tied to a mirror window.
            val pro = mirror.anyProMirror()
            if (pro != null) {
                pro.key(keycode, down, metaState)
                return
            }
            if (!mirror.isAnyBaseActive()) {
                return
            }
            post { it.key(keycode, down, metaState) }
            return
        }
        val pro = mirror.proMirrorFor(tag)
        if (pro != null) {
            pro.key(keycode, down, metaState)
            return
        }
        if (!mirror.isBaseActive(tag)) {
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

    fun onText(tag: Int, text: String) {
        if (text.isEmpty()) {
            return
        }
        val pro = mirror.proMirrorFor(tag)
        if (pro != null) {
            pro.text(text)
            return
        }
        if (!mirror.isBaseActive(tag)) {
            return
        }
        post { it.text(text) }
    }

    /**
     * Base Mode screen off: black out the phone with an opaque accessibility
     * overlay while screen capture keeps running. Main thread only. Returns an
     * empty string on success, or a message for the desktop.
     */
    fun setScreenOff(off: Boolean): String {
        val target = service ?: return if (off) {
            "Turn on LinkForge remote control on the phone to turn the screen off."
        } else {
            ""
        }
        return target.setScreenOff(off)
    }

    /** Remove the screen-off overlay from any thread. */
    fun resetScreenOff() {
        post { it.setScreenOff(false) }
    }

    private fun post(block: (LinkForgeAccessibilityService) -> Unit) {
        handler.post {
            service?.let(block)
        }
    }

    private companion object {
        const val TAG = "LinkForgeRemote"
        const val ACTION_DOWN = 0
        const val ACTION_CANCEL = 3
    }
}
