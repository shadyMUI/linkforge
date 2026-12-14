package com.linkforge.app.service

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.core.content.IntentCompat
import com.linkforge.app.LinkForgeApp
import com.linkforge.app.R
import com.linkforge.app.data.AppGraph
import com.linkforge.app.session.ConnectionState
import com.linkforge.app.ui.OnboardingActivity
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

/**
 * Keeps the process and the QUIC controller alive while a session is active.
 *
 * The service forwards the connection state to a low-importance notification.
 * While the screen is shared it also holds the `mediaProjection` foreground
 * type, which Android requires for capture. It stops itself when the user
 * disconnects, and stays while the phone waits for its desktop to return.
 */
class LinkForgeService : Service() {

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private lateinit var graph: AppGraph
    private var capturing = false

    /** Keeps the processor on: a phone asleep loses the link within a minute. */
    private val wakeLock by lazy {
        getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "linkforge:session")
            .apply { setReferenceCounted(false) }
    }

    override fun onCreate() {
        super.onCreate()
        Log.i(TAG, "onCreate")
        createChannel()
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                buildNotification(getString(R.string.status_connecting)),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE,
            )
            Log.i(TAG, "startForeground ok")
        } catch (error: Throwable) {
            Log.e(TAG, "startForeground failed", error)
            stopSelf()
            return
        }
        graph = (application as LinkForgeApp).graph
        // After Android ended the process it starts only the service again.
        graph.session.connectLast(startService = false)
        scope.launch {
            graph.session.state.combine(graph.mirror.active) { state, mirroring ->
                state to mirroring
            }.collect { (state, mirroring) ->
                if (capturing && !mirroring) {
                    demote()
                }
                stayAwake(state is ConnectionState.Connected || state is ConnectionState.Connecting)
                when (state) {
                    is ConnectionState.Idle, is ConnectionState.Failed -> stopSelf()
                    is ConnectionState.Connecting -> update(getString(R.string.status_connecting))
                    is ConnectionState.Waiting ->
                        update(getString(R.string.status_waiting, state.label))
                    is ConnectionState.Connected -> update(
                        if (mirroring) {
                            getString(R.string.mirror_active, state.info.peerName)
                        } else {
                            state.info.peerName
                        },
                    )
                }
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_START_CAPTURE && ::graph.isInitialized) {
            val resultCode = intent.getIntExtra(EXTRA_RESULT_CODE, 0)
            val data = IntentCompat.getParcelableExtra(intent, EXTRA_DATA, Intent::class.java)
            if (data == null) {
                graph.mirror.onConsentDenied()
            } else {
                startCapture(resultCode, data)
            }
        }
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        if (::graph.isInitialized) {
            graph.mirror.stop("the session service stopped")
        }
        scope.cancel()
        stayAwake(false)
        super.onDestroy()
    }

    @SuppressLint("WakelockTimeout")
    private fun stayAwake(awake: Boolean) {
        if (awake && !wakeLock.isHeld) {
            wakeLock.acquire()
        } else if (!awake && wakeLock.isHeld) {
            wakeLock.release()
        }
    }

    private fun startCapture(resultCode: Int, data: Intent) {
        // Android 14 checks the foreground type when the projection is
        // created, so the promotion must come first.
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                buildNotification(getString(R.string.mirror_active_short)),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE or
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION,
            )
        } catch (error: RuntimeException) {
            Log.e(TAG, "mediaProjection foreground type refused", error)
            graph.mirror.onConsentDenied()
            return
        }
        capturing = true
        try {
            if (!graph.mirror.startCapture(resultCode, data)) {
                demote()
            }
        } catch (error: RuntimeException) {
            Log.e(TAG, "capture start failed", error)
            graph.mirror.onConsentDenied()
            demote()
        }
    }

    /** Drop the `mediaProjection` type once capture ends. */
    private fun demote() {
        capturing = false
        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                buildNotification(getString(R.string.session_running)),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE,
            )
        } catch (error: RuntimeException) {
            Log.w(TAG, "foreground type change failed", error)
        }
    }

    private fun createChannel() {
        val channel = NotificationChannel(
            CHANNEL_ID,
            getString(R.string.session_channel),
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            setShowBadge(false)
            description = getString(R.string.session_running)
        }
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }

    private fun buildNotification(text: String): Notification {
        val open = Intent(this, OnboardingActivity::class.java)
        val pending = PendingIntent.getActivity(
            this,
            0,
            open,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(text)
            .setContentIntent(pending)
            .setOngoing(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .build()
    }

    private fun update(text: String) {
        NotificationManagerCompat.from(this).notify(NOTIFICATION_ID, buildNotification(text))
    }

    companion object {
        private const val TAG = "LinkForgeService"
        private const val CHANNEL_ID = "linkforge_session"
        private const val NOTIFICATION_ID = 41
        private const val ACTION_START_CAPTURE = "com.linkforge.app.action.START_CAPTURE"
        private const val EXTRA_RESULT_CODE = "result_code"
        private const val EXTRA_DATA = "data"

        fun start(context: Context) {
            ContextCompat.startForegroundService(
                context,
                Intent(context, LinkForgeService::class.java),
            )
        }

        /** Hand the screen-capture consent to the running service. */
        fun startCapture(context: Context, resultCode: Int, data: Intent) {
            ContextCompat.startForegroundService(
                context,
                Intent(context, LinkForgeService::class.java)
                    .setAction(ACTION_START_CAPTURE)
                    .putExtra(EXTRA_RESULT_CODE, resultCode)
                    .putExtra(EXTRA_DATA, data),
            )
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, LinkForgeService::class.java))
        }
    }
}
