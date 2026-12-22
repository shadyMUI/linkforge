package com.linkforge.app.phone

import android.content.ComponentName
import android.content.Context
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.KeyEvent
import com.linkforge.app.notifications.NotificationListener
import uniffi.linkforge_core.MediaAction
import uniffi.linkforge_core.PhoneMedia

/**
 * Reports the track that plays on the phone and sends the player its buttons.
 *
 * Android gives other apps' players only to an app with notification access,
 * the same switch the notification list uses.
 */
class MediaRelay(context: Context) {

    private val appContext = context.applicationContext
    private val handler = Handler(Looper.getMainLooper())
    private val manager = appContext.getSystemService(MediaSessionManager::class.java)
    private val component = ComponentName(appContext, NotificationListener::class.java)

    private var sink: ((PhoneMedia) -> Unit)? = null
    private var controllers: List<MediaController> = emptyList()
    private var listening = false
    private var last: PhoneMedia? = null

    private val sessions =
        MediaSessionManager.OnActiveSessionsChangedListener { watch(it.orEmpty()) }

    private val callback = object : MediaController.Callback() {
        override fun onPlaybackStateChanged(state: PlaybackState?) = schedule()
        override fun onMetadataChanged(metadata: MediaMetadata?) = schedule()
        override fun onSessionDestroyed() = schedule()
    }

    private val publish = Runnable { publishNow() }

    fun start(target: (PhoneMedia) -> Unit) {
        handler.post {
            sink = target
            last = null
            attach()
            publishNow()
        }
    }

    fun stop() {
        handler.post {
            sink = null
            last = null
            watch(emptyList())
            handler.removeCallbacks(publish)
            if (listening) {
                manager.removeOnActiveSessionsChangedListener(sessions)
                listening = false
            }
        }
    }

    /** The user may turn notification access on while a desktop is connected. */
    fun onAccessGranted() {
        handler.post {
            if (sink != null) {
                attach()
                schedule()
            }
        }
    }

    fun control(action: MediaAction, seekMs: Long) {
        handler.post {
            val controller = current() ?: return@post
            val key = mediaKey(action)
            if (key != null && press(controller, key)) {
                return@post
            }
            val controls = controller.transportControls
            when (action) {
                MediaAction.PLAY -> controls.play()
                MediaAction.PAUSE -> controls.pause()
                MediaAction.NEXT -> controls.skipToNext()
                MediaAction.PREVIOUS -> controls.skipToPrevious()
                MediaAction.STOP -> controls.stop()
                MediaAction.SEEK -> controls.seekTo(seekMs)
            }
        }
    }

    /**
     * Press a headset button. Android hides LinkForge from players that do not
     * ask to see it, and players built with Media3 ignore the transport
     * controls of an app they cannot see. They still accept headset buttons.
     */
    private fun press(controller: MediaController, key: Int): Boolean {
        val down = controller.dispatchMediaButtonEvent(KeyEvent(KeyEvent.ACTION_DOWN, key))
        val up = controller.dispatchMediaButtonEvent(KeyEvent(KeyEvent.ACTION_UP, key))
        return down || up
    }

    private fun attach() {
        if (listening) {
            return
        }
        try {
            manager.addOnActiveSessionsChangedListener(sessions, component, handler)
            listening = true
            watch(manager.getActiveSessions(component))
        } catch (error: SecurityException) {
            Log.i(TAG, "no notification access; music is not reported")
        }
    }

    private fun watch(next: List<MediaController>) {
        controllers.forEach { it.unregisterCallback(callback) }
        controllers = next
        controllers.forEach { it.registerCallback(callback, handler) }
        schedule()
    }

    /** The player that plays now, else the one Android ranks first. */
    private fun current(): MediaController? =
        controllers.firstOrNull { it.playbackState?.state == PlaybackState.STATE_PLAYING }
            ?: controllers.firstOrNull { it.metadata != null }

    private fun schedule() {
        handler.removeCallbacks(publish)
        handler.postDelayed(publish, SEND_DELAY_MS)
    }

    private fun publishNow() {
        val target = sink ?: return
        val state = describe(current())
        if (state != last) {
            last = state
            target(state)
        }
    }

    private fun describe(controller: MediaController?): PhoneMedia {
        val metadata = controller?.metadata
        if (controller == null || metadata == null) {
            return PhoneMedia("", "", "", "", 0uL, 0uL, false)
        }
        val playback = controller.playbackState
        val playing = playback?.state == PlaybackState.STATE_PLAYING
        val duration = metadata.getLong(MediaMetadata.METADATA_KEY_DURATION).coerceAtLeast(0L)
        var position = playback?.position?.coerceAtLeast(0L) ?: 0L
        if (playing && playback != null) {
            val elapsed = SystemClock.elapsedRealtime() - playback.lastPositionUpdateTime
            position += (elapsed * playback.playbackSpeed).toLong().coerceAtLeast(0L)
        }
        if (duration > 0) {
            position = position.coerceAtMost(duration)
        }
        fun text(key: String): String =
            metadata.getText(key)?.toString().orEmpty().take(MAX_TEXT_CHARS)
        return PhoneMedia(
            `package` = controller.packageName,
            title = text(MediaMetadata.METADATA_KEY_TITLE)
                .ifBlank { text(MediaMetadata.METADATA_KEY_DISPLAY_TITLE) },
            artist = text(MediaMetadata.METADATA_KEY_ARTIST)
                .ifBlank { text(MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE) },
            album = text(MediaMetadata.METADATA_KEY_ALBUM),
            durationMs = duration.toULong(),
            positionMs = position.toULong(),
            playing = playing,
        )
    }

    private companion object {
        const val TAG = "LinkForgeMedia"
        const val SEND_DELAY_MS = 200L
        const val MAX_TEXT_CHARS = 200
    }
}

/** Headset button for an action, or null when no button does it. */
internal fun mediaKey(action: MediaAction): Int? = when (action) {
    MediaAction.PLAY -> KeyEvent.KEYCODE_MEDIA_PLAY
    MediaAction.PAUSE -> KeyEvent.KEYCODE_MEDIA_PAUSE
    MediaAction.NEXT -> KeyEvent.KEYCODE_MEDIA_NEXT
    MediaAction.PREVIOUS -> KeyEvent.KEYCODE_MEDIA_PREVIOUS
    MediaAction.STOP -> KeyEvent.KEYCODE_MEDIA_STOP
    MediaAction.SEEK -> null
}
