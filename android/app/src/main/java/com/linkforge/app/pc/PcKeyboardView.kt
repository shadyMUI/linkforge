package com.linkforge.app.pc

import android.content.Context
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager

/**
 * Invisible editor that turns the Android keyboard into keys for the PC.
 *
 * The input type is "visible password": keyboards then skip word suggestions
 * and composing, so every key reaches [commitText] or [deleteSurroundingText]
 * at once and arrives on the PC without delay. Text goes out as Unicode;
 * Backspace, Enter, Tab and the arrows go out as named keys.
 */
class PcKeyboardView(context: Context) : View(context) {

    var onText: (String) -> Unit = {}
    var onKey: (String, Boolean) -> Unit = { _, _ -> }
    var onShortcut: (String) -> Unit = {}

    init {
        isFocusable = true
        isFocusableInTouchMode = true
    }

    /** Focus the editor and open the Android keyboard. */
    fun openKeyboard() {
        requestFocus()
        // Some keyboards ignore showSoftInput until the view has focus.
        post {
            val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            imm?.showSoftInput(this, 0)
        }
    }

    /** Close the Android keyboard and drop the focus. */
    fun closeKeyboard() {
        val imm = context.getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        imm?.hideSoftInputFromWindow(windowToken, 0)
        clearFocus()
    }

    override fun onCreateInputConnection(outAttrs: EditorInfo): InputConnection {
        outAttrs.inputType = InputType.TYPE_CLASS_TEXT or
            InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        // In landscape a keyboard may otherwise cover the whole screen.
        outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or
            EditorInfo.IME_FLAG_NO_EXTRACT_UI or
            EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or
            EditorInfo.IME_ACTION_NONE
        return object : BaseInputConnection(this, false) {
            /** A word that the keyboard still changes. */
            private var composing = ""

            override fun commitText(text: CharSequence?, newCursorPosition: Int): Boolean {
                composing = ""
                val value = text?.toString().orEmpty()
                if (value.isNotEmpty()) {
                    sendText(value)
                }
                return true
            }

            override fun setComposingText(text: CharSequence?, newCursorPosition: Int): Boolean {
                // Most keyboards do not compose in this input type. One that
                // still does gets its word when it commits or finishes it.
                composing = text?.toString().orEmpty()
                return true
            }

            override fun finishComposingText(): Boolean {
                val word = composing
                composing = ""
                if (word.isNotEmpty()) {
                    sendText(word)
                }
                return true
            }

            override fun deleteSurroundingText(beforeLength: Int, afterLength: Int): Boolean {
                repeat(beforeLength.coerceIn(0, 64)) { tap("backspace") }
                repeat(afterLength.coerceIn(0, 64)) { tap("delete") }
                return true
            }

            override fun sendKeyEvent(event: KeyEvent): Boolean {
                if (event.action == KeyEvent.ACTION_DOWN) {
                    handleKeyDown(event)
                }
                return true
            }

            override fun performEditorAction(actionCode: Int): Boolean {
                tap("enter")
                return true
            }
        }
    }

    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (handleKeyDown(event)) {
            return true
        }
        if (event.action == KeyEvent.ACTION_DOWN && !event.isCtrlPressed && !event.isAltPressed) {
            val char = event.unicodeChar
            if (char != 0) {
                onText(String(Character.toChars(char)))
                return true
            }
        }
        return super.onKeyDown(keyCode, event)
    }

    private fun sendText(value: String) {
        val parts = value.split('\n')
        parts.forEachIndexed { index, part ->
            if (part.isNotEmpty()) {
                onText(part)
            }
            if (index < parts.size - 1) {
                tap("enter")
            }
        }
    }

    private fun handleKeyDown(event: KeyEvent): Boolean {
        if (event.isCtrlPressed) {
            val combo = comboFor(event)
            if (combo != null) {
                onShortcut(combo)
                return true
            }
        }
        when (event.keyCode) {
            KeyEvent.KEYCODE_DEL -> tap("backspace")
            KeyEvent.KEYCODE_FORWARD_DEL -> tap("delete")
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> tap("enter")
            KeyEvent.KEYCODE_TAB -> tap("tab")
            KeyEvent.KEYCODE_ESCAPE -> tap("escape")
            KeyEvent.KEYCODE_DPAD_UP -> tap("up")
            KeyEvent.KEYCODE_DPAD_DOWN -> tap("down")
            KeyEvent.KEYCODE_DPAD_LEFT -> tap("left")
            KeyEvent.KEYCODE_DPAD_RIGHT -> tap("right")
            KeyEvent.KEYCODE_MOVE_HOME -> tap("home")
            KeyEvent.KEYCODE_MOVE_END -> tap("end")
            KeyEvent.KEYCODE_PAGE_UP -> tap("pageup")
            KeyEvent.KEYCODE_PAGE_DOWN -> tap("pagedown")
            else -> {
                val char = event.unicodeChar
                if (char != 0) {
                    onText(String(Character.toChars(char)))
                } else {
                    return false
                }
            }
        }
        return true
    }

    private fun tap(key: String) {
        onKey(key, true)
        onKey(key, false)
    }

    /** Ctrl plus a letter, digit or navigation key from a hardware keyboard. */
    private fun comboFor(event: KeyEvent): String? {
        val code = event.keyCode
        val base = when {
            code in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z ->
                ('a' + (code - KeyEvent.KEYCODE_A)).toString()
            code in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9 ->
                ('0' + (code - KeyEvent.KEYCODE_0)).toString()
            code == KeyEvent.KEYCODE_TAB -> "tab"
            code == KeyEvent.KEYCODE_DEL -> "backspace"
            code == KeyEvent.KEYCODE_ENTER -> "enter"
            code == KeyEvent.KEYCODE_FORWARD_DEL -> "delete"
            code == KeyEvent.KEYCODE_DPAD_LEFT -> "left"
            code == KeyEvent.KEYCODE_DPAD_RIGHT -> "right"
            code == KeyEvent.KEYCODE_DPAD_UP -> "up"
            code == KeyEvent.KEYCODE_DPAD_DOWN -> "down"
            else -> return null
        }
        val parts = mutableListOf<String>()
        parts += "ctrl"
        if (event.isShiftPressed) {
            parts += "shift"
        }
        if (event.isAltPressed) {
            parts += "alt"
        }
        parts += base
        return parts.joinToString("+")
    }
}
