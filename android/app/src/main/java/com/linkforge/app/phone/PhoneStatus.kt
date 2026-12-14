package com.linkforge.app.phone

import android.app.NotificationManager
import android.app.WallpaperManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.MediaPlayer
import android.media.RingtoneManager
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.wifi.WifiInfo
import android.os.BatteryManager
import android.os.Environment
import android.os.Handler
import android.os.Looper
import android.os.StatFs
import android.telephony.TelephonyManager
import android.util.Log
import androidx.core.content.ContextCompat
import uniffi.linkforge_core.PhoneTelemetry
import uniffi.linkforge_core.QuickAction
import uniffi.linkforge_core.RingerState

/**
 * Battery, network and sound state, and the settings the desktop can change.
 *
 * Android sends a broadcast for each change, so nothing is polled. A slow
 * timer only refreshes the Wi-Fi signal and the free space.
 */
class PhoneStatus(context: Context, private val wallpapers: WallpaperStore) {

    private val appContext = context.applicationContext
    private val handler = Handler(Looper.getMainLooper())
    private val audio = appContext.getSystemService(AudioManager::class.java)
    private val notifications = appContext.getSystemService(NotificationManager::class.java)

    private var sink: ((PhoneTelemetry) -> Unit)? = null
    private var last: PhoneTelemetry? = null
    private var player: MediaPlayer? = null
    private var volumeBeforeRing: Int? = null

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            schedule()
        }
    }

    // The system calls this after each new wallpaper.
    private val wallpaperListener =
        WallpaperManager.OnColorsChangedListener { _, _ -> schedule() }

    private val publish = Runnable { publishNow() }
    private val refresh = object : Runnable {
        override fun run() {
            publishNow()
            handler.postDelayed(this, REFRESH_MS)
        }
    }
    private val stopRinging = Runnable { stopRing() }

    /** Send the state now and after each change, until [stop]. */
    fun start(target: (PhoneTelemetry) -> Unit) {
        handler.post {
            if (sink == null) {
                val filter = IntentFilter().apply {
                    addAction(Intent.ACTION_BATTERY_CHANGED)
                    addAction(AudioManager.RINGER_MODE_CHANGED_ACTION)
                    addAction(NotificationManager.ACTION_INTERRUPTION_FILTER_CHANGED)
                    addAction(VOLUME_CHANGED)
                }
                ContextCompat.registerReceiver(
                    appContext,
                    receiver,
                    filter,
                    ContextCompat.RECEIVER_EXPORTED,
                )
                WallpaperManager.getInstance(appContext)
                    .addOnColorsChangedListener(wallpaperListener, handler)
            }
            sink = target
            last = null
            handler.removeCallbacks(refresh)
            refresh.run()
        }
    }

    fun stop() {
        handler.post {
            if (sink != null) {
                appContext.unregisterReceiver(receiver)
                WallpaperManager.getInstance(appContext)
                    .removeOnColorsChangedListener(wallpaperListener)
            }
            sink = null
            last = null
            handler.removeCallbacks(refresh)
            handler.removeCallbacks(publish)
            stopRing()
        }
    }

    /** Change one setting. Returns an empty text, or why it did not work. */
    fun apply(action: QuickAction, volume: Int, ringMs: Long): String = try {
        when (action) {
            QuickAction.DND_ON -> setDnd(true)
            QuickAction.DND_OFF -> setDnd(false)
            QuickAction.RINGER_SILENT -> setRinger(AudioManager.RINGER_MODE_SILENT)
            QuickAction.RINGER_VIBRATE -> setRinger(AudioManager.RINGER_MODE_VIBRATE)
            QuickAction.RINGER_NORMAL -> setRinger(AudioManager.RINGER_MODE_NORMAL)
            QuickAction.SET_MEDIA_VOLUME -> {
                val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
                audio.setStreamVolume(AudioManager.STREAM_MUSIC, volume.coerceIn(0, max), 0)
                ""
            }
            QuickAction.RING_START -> {
                handler.post { startRing(if (ringMs > 0) ringMs else DEFAULT_RING_MS) }
                ""
            }
            QuickAction.RING_STOP -> {
                handler.post { stopRing() }
                ""
            }
        }
    } catch (error: SecurityException) {
        Log.w(TAG, "setting refused", error)
        NEEDS_ACCESS
    }

    private fun setDnd(on: Boolean): String {
        if (!notifications.isNotificationPolicyAccessGranted) {
            return NEEDS_ACCESS
        }
        notifications.setInterruptionFilter(
            if (on) {
                NotificationManager.INTERRUPTION_FILTER_PRIORITY
            } else {
                NotificationManager.INTERRUPTION_FILTER_ALL
            },
        )
        return ""
    }

    private fun setRinger(mode: Int): String {
        audio.ringerMode = mode
        return ""
    }

    fun snapshot(): PhoneTelemetry {
        val battery = appContext.registerReceiver(
            null,
            IntentFilter(Intent.ACTION_BATTERY_CHANGED),
        )
        val level = battery?.getIntExtra(BatteryManager.EXTRA_LEVEL, 0) ?: 0
        val scale = battery?.getIntExtra(BatteryManager.EXTRA_SCALE, 100) ?: 100
        val plugged = battery?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0
        val percent = if (scale > 0) (level * 100 / scale).coerceIn(0, 100) else 0
        val wifi = wifi()
        val filter = notifications.currentInterruptionFilter
        return PhoneTelemetry(
            batteryPercent = percent.toUInt(),
            charging = plugged != 0,
            batteryLow = percent <= LOW_BATTERY && plugged == 0,
            wifiName = wifi?.first.orEmpty(),
            wifiRssiDbm = wifi?.second ?: 0,
            operatorName = operator(),
            ringer = when (audio.ringerMode) {
                AudioManager.RINGER_MODE_SILENT -> RingerState.SILENT
                AudioManager.RINGER_MODE_VIBRATE -> RingerState.VIBRATE
                else -> RingerState.NORMAL
            },
            dndEnabled = filter != NotificationManager.INTERRUPTION_FILTER_ALL &&
                filter != NotificationManager.INTERRUPTION_FILTER_UNKNOWN,
            mediaVolume = audio.getStreamVolume(AudioManager.STREAM_MUSIC).toUInt(),
            mediaVolumeMax = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC).toUInt(),
            storageFreeBytes = freeBytes().toULong(),
            wallpaperId = wallpapers.id(),
        )
    }

    /** Wi-Fi label and signal. Android hides the network name without location access. */
    private fun wifi(): Pair<String, Int>? {
        val manager = appContext.getSystemService(ConnectivityManager::class.java)
        val capabilities = manager.getNetworkCapabilities(manager.activeNetwork) ?: return null
        if (!capabilities.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)) {
            return null
        }
        val info = capabilities.transportInfo as? WifiInfo
        val signal = info?.rssi?.takeIf { it in DBM } ?: capabilities.signalStrength
        // Round, or the list would be sent again for every tiny change.
        return "Wi-Fi" to (signal.takeIf { it in DBM }?.let { it / 5 * 5 } ?: 0)
    }

    private fun operator(): String {
        val phone = appContext.getSystemService(TelephonyManager::class.java) ?: return ""
        return phone.networkOperatorName.orEmpty()
    }

    private fun freeBytes(): Long = try {
        val free = StatFs(Environment.getExternalStorageDirectory().path).availableBytes
        free / STORAGE_STEP * STORAGE_STEP
    } catch (_: RuntimeException) {
        0L
    }

    /** Volume and battery broadcasts come in bursts; send one state per burst. */
    private fun schedule() {
        handler.removeCallbacks(publish)
        handler.postDelayed(publish, SEND_DELAY_MS)
    }

    private fun publishNow() {
        val target = sink ?: return
        val state = snapshot()
        if (state != last) {
            last = state
            target(state)
        }
    }

    /** Ring on the alarm channel, which sounds even in silent mode. */
    private fun startRing(durationMs: Long) {
        stopRing()
        val sound = RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE)
            ?: RingtoneManager.getDefaultUri(RingtoneManager.TYPE_ALARM)
            ?: return
        try {
            volumeBeforeRing = audio.getStreamVolume(AudioManager.STREAM_ALARM)
            audio.setStreamVolume(
                AudioManager.STREAM_ALARM,
                audio.getStreamMaxVolume(AudioManager.STREAM_ALARM),
                0,
            )
            player = MediaPlayer().apply {
                setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_ALARM)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
                        .build(),
                )
                setDataSource(appContext, sound)
                isLooping = true
                prepare()
                start()
            }
            handler.postDelayed(stopRinging, durationMs.coerceAtMost(MAX_RING_MS))
        } catch (error: Exception) {
            Log.w(TAG, "cannot ring", error)
            stopRing()
        }
    }

    private fun stopRing() {
        handler.removeCallbacks(stopRinging)
        player?.release()
        player = null
        volumeBeforeRing?.let { audio.setStreamVolume(AudioManager.STREAM_ALARM, it, 0) }
        volumeBeforeRing = null
    }

    private companion object {
        const val TAG = "LinkForgeStatus"
        const val VOLUME_CHANGED = "android.media.VOLUME_CHANGED_ACTION"
        const val SEND_DELAY_MS = 250L
        const val REFRESH_MS = 30_000L
        const val DEFAULT_RING_MS = 30_000L
        const val MAX_RING_MS = 120_000L
        const val LOW_BATTERY = 15
        const val STORAGE_STEP = 100_000_000L
        val DBM = -126..-1
        const val NEEDS_ACCESS =
            "Turn on notification access for LinkForge on the phone, then try again."
    }
}
