package com.linkforge.app.pc

/** Mouse buttons and keys that the phone holds down on the PC. */
internal class PcHeldInput {
    /** Where a held button was last seen, in picture coordinates (0..1). */
    data class Button(val button: Int, val x: Float, val y: Float)

    data class Key(val name: String, val modifiers: Int)

    private val buttons = LinkedHashMap<Int, Button>()
    private val keys = LinkedHashMap<String, Key>()

    @Synchronized
    fun buttonDown(button: Int, x: Float, y: Float) {
        buttons[button] = Button(button, x, y)
    }

    /** The pointer moved: a later release happens at the new place. */
    @Synchronized
    fun moved(x: Float, y: Float) {
        for (held in buttons.values.toList()) {
            buttons[held.button] = held.copy(x = x, y = y)
        }
    }

    /** True when the button was held, so its release must reach the PC. */
    @Synchronized
    fun buttonUp(button: Int): Boolean = buttons.remove(button) != null

    @Synchronized
    fun keyDown(name: String, modifiers: Int) {
        keys[name] = Key(name, modifiers)
    }

    /** True when the key was held, so its release must reach the PC. */
    @Synchronized
    fun keyUp(name: String): Boolean = keys.remove(name) != null

    /** Take everything that is still held, to release it. */
    @Synchronized
    fun takeAll(): Pair<List<Button>, List<Key>> {
        val held = buttons.values.toList() to keys.values.toList()
        clear()
        return held
    }

    @Synchronized
    fun clear() {
        buttons.clear()
        keys.clear()
    }
}
