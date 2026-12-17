package com.linkforge.app.input

import android.accessibilityservice.AccessibilityService
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.graphics.PixelFormat
import android.util.Log
import android.view.KeyEvent
import android.view.View
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.annotation.RequiresApi
import com.linkforge.app.LinkForgeApp
import com.linkforge.app.service.ServiceRepair

/**
 * Base Mode remote control: injects the desktop's taps, drags, wheel steps,
 * keys and text while the screen is mirrored.
 *
 * The user turns this service on in the Accessibility settings. It reads no
 * screen content on Android 13+; it only dispatches gestures, global actions
 * (Back, Home, Recents) and editor input through the accessibility input
 * method. Android 11–12 have no accessibility input method, so there the
 * service finds the focused text field to type into.
 *
 * [RemoteControl] forwards events only while a mirror session runs.
 */
class LinkForgeAccessibilityService : AccessibilityService() {

    private val handler = Handler(Looper.getMainLooper())
    private lateinit var injector: GestureInjector
    private var dimView: View? = null

    override fun onServiceConnected() {
        super.onServiceConnected()
        injector = GestureInjector(this, handler)
        (application as LinkForgeApp).graph.remote.attach(this)
        ServiceRepair.onRemoteConnected(this)
        Log.i(TAG, "remote control service connected")
    }

    override fun onUnbind(intent: android.content.Intent?): Boolean {
        removeScreenOff()
        (application as LinkForgeApp).graph.remote.detach(this)
        // A clean unbind means the user turned the service off.
        ServiceRepair.onRemoteUnbound(this)
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        removeScreenOff()
        super.onDestroy()
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) = Unit

    override fun onInterrupt() {
        if (::injector.isInitialized) {
            injector.cancel()
        }
    }

    /** Main thread only. */
    fun touch(action: Int, points: List<TouchPoint>, timeMs: Long) {
        injector.touch(action, points, timeMs)
    }

    /** Main thread only. */
    fun scroll(x: Float, y: Float, dx: Float, dy: Float) {
        injector.scroll(x, y, dx, dy)
    }

    /** Main thread only. */
    fun key(keycode: Int, down: Boolean, metaState: Int) {
        globalAction(keycode)?.let { action ->
            if (down) {
                performGlobalAction(action)
            }
            return
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            sendEditorKey(keycode, down, metaState)
        } else if (down) {
            legacyEditorKey(keycode, metaState)
        }
    }

    /**
     * Main thread only. Blacks out the display while Base screen capture keeps
     * running: an opaque black accessibility overlay covers the whole screen,
     * asks the window manager for the minimum brightness and swallows touches.
     * The display is not put to sleep because Android stops screen capture when
     * it sleeps; the desktop also draws the stream black while this is on.
     *
     * Returns an empty string on success, or a message for the desktop.
     */
    fun setScreenOff(off: Boolean): String {
        if (!off) {
            removeScreenOff()
            return ""
        }
        if (dimView != null) {
            return ""
        }
        return try {
            val view = View(this).apply {
                setBackgroundColor(Color.BLACK)
                isClickable = true
                setOnTouchListener { _, _ -> true }
            }
            val params = WindowManager.LayoutParams(
                WindowManager.LayoutParams.MATCH_PARENT,
                WindowManager.LayoutParams.MATCH_PARENT,
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                    WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                    WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                PixelFormat.OPAQUE,
            )
            params.screenBrightness = 0f
            params.layoutInDisplayCutoutMode =
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            getSystemService(WindowManager::class.java).addView(view, params)
            dimView = view
            ""
        } catch (error: RuntimeException) {
            Log.w(TAG, "screen off overlay failed", error)
            "The phone could not turn the screen off."
        }
    }

    private fun removeScreenOff() {
        val view = dimView ?: return
        dimView = null
        try {
            getSystemService(WindowManager::class.java).removeView(view)
        } catch (error: RuntimeException) {
            Log.d(TAG, "screen dim overlay was already gone", error)
        }
    }

    /** Main thread only. */
    fun text(text: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val connection = inputMethod?.currentInputConnection
            if (connection != null) {
                connection.commitText(text, 1, null)
                return
            }
        }
        legacyAppendText(text)
    }

    private fun globalAction(keycode: Int): Int? = when (keycode) {
        KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_ESCAPE -> GLOBAL_ACTION_BACK
        KeyEvent.KEYCODE_HOME -> GLOBAL_ACTION_HOME
        KeyEvent.KEYCODE_APP_SWITCH -> GLOBAL_ACTION_RECENTS
        KeyEvent.KEYCODE_POWER -> GLOBAL_ACTION_LOCK_SCREEN
        KeyEvent.KEYCODE_SYSRQ -> GLOBAL_ACTION_TAKE_SCREENSHOT
        KeyEvent.KEYCODE_NOTIFICATION -> GLOBAL_ACTION_NOTIFICATIONS
        else -> null
    }

    @RequiresApi(Build.VERSION_CODES.TIRAMISU)
    private fun sendEditorKey(keycode: Int, down: Boolean, metaState: Int) {
        val connection = inputMethod?.currentInputConnection ?: return
        val now = SystemClock.uptimeMillis()
        val action = if (down) KeyEvent.ACTION_DOWN else KeyEvent.ACTION_UP
        connection.sendKeyEvent(KeyEvent(now, now, action, keycode, 0, metaState))
    }

    /** Android 11–12: edit the focused field through node actions. */
    private fun legacyEditorKey(keycode: Int, metaState: Int) {
        val node = focusedEditable() ?: return
        if (metaState and META_CTRL_ON != 0) {
            legacyShortcut(node, keycode)
            return
        }
        when (keycode) {
            KeyEvent.KEYCODE_DEL -> {
                val current = currentText(node)
                if (current.isNotEmpty()) {
                    setText(node, current.dropLast(1))
                }
            }
            KeyEvent.KEYCODE_ENTER -> node.performAction(
                AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id,
            )
        }
    }

    /** Ctrl shortcuts on Android 11–12, through node actions where they exist. */
    private fun legacyShortcut(node: AccessibilityNodeInfo, keycode: Int) {
        when (keycode) {
            KeyEvent.KEYCODE_A -> selectAll(node)
            KeyEvent.KEYCODE_C -> copyNode(node, cut = false)
            KeyEvent.KEYCODE_X -> copyNode(node, cut = true)
            KeyEvent.KEYCODE_V -> pasteNode(node)
            else -> Unit
        }
    }

    private fun selectAll(node: AccessibilityNodeInfo) {
        val text = currentText(node)
        if (text.isEmpty()) {
            return
        }
        val arguments = Bundle().apply {
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, 0)
            putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, text.length)
        }
        node.performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, arguments)
    }

    private fun copyNode(node: AccessibilityNodeInfo, cut: Boolean) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return
        }
        val action = if (cut) {
            AccessibilityNodeInfo.AccessibilityAction.ACTION_CUT.id
        } else {
            AccessibilityNodeInfo.AccessibilityAction.ACTION_COPY.id
        }
        node.performAction(action)
    }

    private fun pasteNode(node: AccessibilityNodeInfo) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return
        }
        node.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_PASTE.id)
    }

    private fun legacyAppendText(text: String) {
        val node = focusedEditable() ?: return
        setText(node, currentText(node) + text)
    }

    private fun focusedEditable(): AccessibilityNodeInfo? =
        findFocus(AccessibilityNodeInfo.FOCUS_INPUT)?.takeIf { it.isEditable }

    private fun currentText(node: AccessibilityNodeInfo): String =
        if (node.isShowingHintText) "" else node.text?.toString().orEmpty()

    private fun setText(node: AccessibilityNodeInfo, text: String) {
        val arguments = Bundle().apply {
            putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text)
        }
        node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments)
    }

    private companion object {
        const val TAG = "LinkForgeRemote"
        const val META_CTRL_ON = 0x1000
    }
}
