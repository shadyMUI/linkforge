package com.linkforge.app.pc

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import com.linkforge.app.LinkForgeApp

/** Keeps the PC control stream across screen rotations. */
class PcRemoteViewModel(application: Application) : AndroidViewModel(application) {

    private val controller = (application as LinkForgeApp).graph.pcRemote

    val state = controller.state
    val frame = controller.frame

    fun start() = controller.start()

    fun stop() = controller.stop()

    fun restart() = controller.restart()

    fun pointerMove(x: Float, y: Float) = controller.pointerMove(x, y)

    fun pointerButton(x: Float, y: Float, button: Int, down: Boolean) =
        controller.pointerButton(x, y, button, down)

    fun wheel(x: Float, y: Float, notches: Float) = controller.wheel(x, y, notches)

    fun key(name: String, down: Boolean, modifiers: Int = 0) = controller.key(name, down, modifiers)

    fun text(value: String) = controller.text(value)

    fun shortcut(combo: String) = controller.shortcut(combo)

    override fun onCleared() {
        controller.stop()
    }
}
