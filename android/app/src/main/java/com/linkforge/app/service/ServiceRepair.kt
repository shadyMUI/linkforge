package com.linkforge.app.service

import android.Manifest
import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationManagerCompat
import com.linkforge.app.LinkForgeApp
import com.linkforge.app.input.LinkForgeAccessibilityService
import com.linkforge.app.notifications.NotificationListener
import com.linkforge.app.notifications.NotificationRelay

/**
 * Brings back the notification listener and the remote-control service after
 * the system dropped them.
 *
 * Some phones (Xiaomi, among others) force-stop apps in the background. A
 * force-stop unbinds the notification listener, which stays allowed but is
 * not bound again until its component changes, and removes the accessibility
 * service from the enabled list; a plain process death leaves it listed but
 * marked crashed. The listener can be repaired without any extra permission.
 * The accessibility service can be turned back on only with
 * WRITE_SECURE_SETTINGS, which the user grants once over ADB:
 *
 *     adb shell pm grant com.linkforge.app android.permission.WRITE_SECURE_SETTINGS
 *
 * The accessibility service is restored only if the user had it on: a clean
 * unbind (the user turned it off in Settings) clears [KEY_REMOTE_WANTED],
 * while a force-stop leaves it set because the process gets no callback.
 */
object ServiceRepair {

    /** Repair both services. Safe to call often. */
    fun run(context: Context) {
        checkNotifications(context)
        checkRemoteControl(context)
    }

    /**
     * Check the listener a few seconds from now and bind it again if Android
     * left it unbound. The delay lets a normal bind finish first, and absorbs
     * the disconnect that the repair itself causes.
     */
    fun checkNotifications(context: Context) {
        val app = context.applicationContext
        handler.removeCallbacksAndMessages(NOTIFY_TOKEN)
        handler.postAtTime(
            { rebindNotifications(app) },
            NOTIFY_TOKEN,
            SystemClock.uptimeMillis() + CHECK_DELAY_MS,
        )
    }

    /**
     * NotificationListenerService.requestRebind only undoes requestUnbind, so
     * after a force-stop it does nothing. Turning the component off and on
     * makes Android bind it again, the same as the user flipping the switch.
     */
    private fun rebindNotifications(context: Context) {
        if (NotificationRelay.isAttached()) {
            return
        }
        if (!NotificationManagerCompat.getEnabledListenerPackages(context).contains(context.packageName)) {
            return
        }
        val component = ComponentName(context, NotificationListener::class.java)
        val packages = context.packageManager
        try {
            packages.setComponentEnabledSetting(
                component,
                PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
                PackageManager.DONT_KILL_APP,
            )
            packages.setComponentEnabledSetting(
                component,
                PackageManager.COMPONENT_ENABLED_STATE_DEFAULT,
                PackageManager.DONT_KILL_APP,
            )
            Log.i(TAG, "notification listener was unbound; component toggled")
        } catch (error: Exception) {
            Log.w(TAG, "notification listener rebind failed", error)
        }
    }

    /** The remote-control service connected: remember that the user wants it. */
    fun onRemoteConnected(context: Context) {
        prefs(context).edit().putBoolean(KEY_REMOTE_WANTED, true).apply()
    }

    /** The service was unbound cleanly, so the user turned it off. */
    fun onRemoteUnbound(context: Context) {
        prefs(context).edit().putBoolean(KEY_REMOTE_WANTED, false).apply()
    }

    /** Check the remote-control service a few seconds from now. */
    fun checkRemoteControl(context: Context) {
        val app = context.applicationContext
        handler.removeCallbacksAndMessages(REMOTE_TOKEN)
        handler.postAtTime(
            { restoreRemoteControl(app) },
            REMOTE_TOKEN,
            SystemClock.uptimeMillis() + CHECK_DELAY_MS,
        )
    }

    /**
     * Turn the accessibility service back on if the user had it on and it is
     * not bound. A force-stop removes it from the enabled list. A process
     * death leaves it listed but marked crashed, and Android binds a crashed
     * service again only after it leaves the list, so it is removed first.
     */
    private fun restoreRemoteControl(context: Context) {
        if ((context as LinkForgeApp).graph.remote.enabled.value) {
            return
        }
        if (!prefs(context).getBoolean(KEY_REMOTE_WANTED, false)) {
            return
        }
        if (!canWriteSecureSettings(context)) {
            Log.i(TAG, "remote control unbound; WRITE_SECURE_SETTINGS not granted")
            return
        }
        val ours = ComponentName(context, LinkForgeAccessibilityService::class.java)
        val resolver = context.contentResolver
        val raw = Settings.Secure.getString(resolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES)
        val others = raw.orEmpty().split(':')
            .filter { it.isNotBlank() && ComponentName.unflattenFromString(it) != ours }
        val enable: () -> Unit = {
            try {
                Settings.Secure.putString(
                    resolver,
                    Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
                    (others + ours.flattenToString()).joinToString(":"),
                )
                Settings.Secure.putInt(resolver, Settings.Secure.ACCESSIBILITY_ENABLED, 1)
                Log.i(TAG, "remote control service re-enabled")
            } catch (error: SecurityException) {
                Log.w(TAG, "cannot re-enable remote control", error)
            }
        }
        if (raw.orEmpty().split(':').none { ComponentName.unflattenFromString(it) == ours }) {
            enable()
            return
        }
        try {
            // Two writes in a row reach the system as one change, so wait.
            Settings.Secure.putString(
                resolver,
                Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
                others.joinToString(":"),
            )
        } catch (error: SecurityException) {
            Log.w(TAG, "cannot reset remote control", error)
            return
        }
        handler.postAtTime(enable, REMOTE_TOKEN, SystemClock.uptimeMillis() + RELIST_DELAY_MS)
    }

    fun canWriteSecureSettings(context: Context): Boolean =
        context.checkSelfPermission(Manifest.permission.WRITE_SECURE_SETTINGS) ==
            PackageManager.PERMISSION_GRANTED

    private fun prefs(context: Context) =
        context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    private val handler = Handler(Looper.getMainLooper())
    private val NOTIFY_TOKEN = Any()
    private val REMOTE_TOKEN = Any()

    private const val CHECK_DELAY_MS = 5_000L
    private const val RELIST_DELAY_MS = 1_000L
    private const val PREFS = "linkforge_repair"
    private const val KEY_REMOTE_WANTED = "remote_wanted"
    private const val TAG = "LinkForgeRepair"
}
