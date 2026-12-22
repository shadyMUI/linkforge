package com.linkforge.app.phone

import android.view.KeyEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.linkforge_core.MediaAction

class MediaKeyTest {
    @Test
    fun everyButtonHasItsHeadsetKey() {
        assertEquals(KeyEvent.KEYCODE_MEDIA_PLAY, mediaKey(MediaAction.PLAY))
        assertEquals(KeyEvent.KEYCODE_MEDIA_PAUSE, mediaKey(MediaAction.PAUSE))
        assertEquals(KeyEvent.KEYCODE_MEDIA_NEXT, mediaKey(MediaAction.NEXT))
        assertEquals(KeyEvent.KEYCODE_MEDIA_PREVIOUS, mediaKey(MediaAction.PREVIOUS))
        assertEquals(KeyEvent.KEYCODE_MEDIA_STOP, mediaKey(MediaAction.STOP))
    }

    @Test
    fun seekingHasNoKey() {
        assertNull(mediaKey(MediaAction.SEEK))
    }
}
