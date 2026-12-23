package com.linkforge.app.pc

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import com.linkforge.app.LinkForgeApp
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Keeps the PC control stream across screen rotations. */
class PcRemoteViewModel(application: Application) : AndroidViewModel(application) {

    private val controller = (application as LinkForgeApp).graph.pcRemote

    val state = controller.state
    val frame = controller.frame
    val caret = controller.caret

    private val _quality = MutableStateFlow(controller.settings.quality)
    val quality = _quality.asStateFlow()

    private val _autoZoom = MutableStateFlow(controller.settings.autoZoom)
    val autoZoom = _autoZoom.asStateFlow()

    fun start() = controller.start()

    fun stop() = controller.stop()

    fun restart() = controller.restart()

    fun setQuality(value: PcQuality) {
        if (value != _quality.value) {
            _quality.value = value
            controller.settings.quality = value
            controller.applySettings()
        }
    }

    fun setAutoZoom(value: Boolean) {
        if (value != _autoZoom.value) {
            _autoZoom.value = value
            controller.settings.autoZoom = value
            controller.applySettings()
        }
    }

    fun pointerMove(x: Float, y: Float) = controller.pointerMove(x, y)

    fun pointerButton(x: Float, y: Float, button: Int, down: Boolean, tap: Int = 0) =
        controller.pointerButton(x, y, button, down, tap)

    fun wheel(x: Float, y: Float, notches: Float) = controller.wheel(x, y, notches)

    fun key(name: String, down: Boolean, modifiers: Int = 0) = controller.key(name, down, modifiers)

    fun text(value: String) = controller.text(value)

    fun shortcut(combo: String) = controller.shortcut(combo)

    override fun onCleared() {
        controller.stop()
    }
}
