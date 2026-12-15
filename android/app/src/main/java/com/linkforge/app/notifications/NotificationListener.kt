package com.linkforge.app.notifications

import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import com.linkforge.app.LinkForgeApp
import com.linkforge.app.service.ServiceRepair
import uniffi.linkforge_core.RemoteNotification

/**
 * Reads the active notifications and hands them to [NotificationRelay].
 *
 * Android binds this service only after the user turns on "Notification
 * access" for LinkForge in the system settings. The service reads no content
 * while that access is off.
 */
class NotificationListener : NotificationListenerService() {

    override fun onListenerConnected() {
        Log.i(TAG, "notification access granted")
        NotificationRelay.attach(this)
        (application as LinkForgeApp).graph.phone.media.onAccessGranted()
        refresh()
    }

    override fun onListenerDisconnected() {
        Log.i(TAG, "notification access lost")
        NotificationRelay.detach()
        NotificationRelay.publish(emptyList())
        // Android does not bind the listener again by itself.
        ServiceRepair.checkNotifications(this)
    }

    /** Remove one notification. Android refuses ongoing ones. */
    fun dismiss(key: String): Boolean = try {
        cancelNotification(key)
        Log.i(TAG, "dismiss sent for $key")
        true
    } catch (error: Exception) {
        Log.w(TAG, "dismiss failed", error)
        false
    }

    /** Send reply text through the notification's own reply action. */
    fun reply(key: String, actionIndex: Int, text: String): Boolean {
        val active = try {
            activeNotifications
        } catch (error: SecurityException) {
            Log.w(TAG, "cannot read notifications", error)
            return false
        } ?: return false
        val posted = active.firstOrNull { it.key == key }
        if (posted == null) {
            Log.w(TAG, "reply target is gone")
            return false
        }
        val action = posted.notification.actions?.getOrNull(actionIndex)
        if (action == null) {
            Log.i(TAG, "notification has no action at index $actionIndex")
            return false
        }
        val inputs = action.remoteInputs ?: return false
        if (inputs.isEmpty()) {
            Log.i(TAG, "no reply action on this notification")
            return false
        }
        val intent = Intent()
        val results = Bundle()
        for (input in inputs) {
            results.putCharSequence(input.resultKey, text)
        }
        RemoteInput.addResultsToIntent(inputs, intent, results)
        return try {
            action.actionIntent.send(this, 0, intent)
            Log.i(TAG, "reply sent")
            true
        } catch (error: PendingIntent.CanceledException) {
            Log.w(TAG, "reply failed", error)
            false
        }
    }

    override fun onNotificationPosted(sbn: StatusBarNotification) {
        refresh()
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification) {
        refresh()
    }

    private fun refresh() {
        val active = try {
            activeNotifications
        } catch (error: SecurityException) {
            Log.w(TAG, "cannot read notifications", error)
            return
        } ?: return
        // A group summary ("10 messages from 4 chats") repeats what its own
        // notifications say. Keep it only when it stands alone.
        val grouped = active
            .filterNot { it.isSummary() }
            .mapTo(HashSet()) { it.groupKey }
        val items = active
            .asSequence()
            .filter { it.packageName != packageName }
            .filterNot { it.isSummary() && it.groupKey in grouped }
            .sortedByDescending { it.postTime }
            .take(MAX_ITEMS)
            .mapNotNull { it.toRemote() }
            .toList()
        NotificationRelay.publish(items)
    }

    private fun StatusBarNotification.isSummary(): Boolean =
        notification.flags and Notification.FLAG_GROUP_SUMMARY != 0

    private fun StatusBarNotification.toRemote(): RemoteNotification? {
        val extras = notification.extras ?: return null
        val title = extras.getCharSequence(Notification.EXTRA_TITLE)
            ?.toString()
            ?.trim()
            .orEmpty()
        val text = (
            extras.getCharSequence(Notification.EXTRA_TEXT)
                ?: extras.getCharSequence(Notification.EXTRA_BIG_TEXT)
            )
            ?.toString()
            ?.trim()
            .orEmpty()
        if (title.isEmpty() && text.isEmpty()) {
            return null
        }
        val ongoing = notification.flags and Notification.FLAG_ONGOING_EVENT != 0
        val replyIndex = notification.actions
            ?.indexOfFirst { action -> !action.remoteInputs.isNullOrEmpty() }
            ?: -1
        return RemoteNotification(
            key = key,
            `package` = packageName,
            appLabel = labelOf(packageName),
            title = title.take(MAX_TITLE_CHARS),
            text = text.take(MAX_TEXT_CHARS),
            postedAtUnixMs = postTime.toULong(),
            ongoing = ongoing,
            clearable = !ongoing,
            replyActionIndex = replyIndex,
        )
    }

    private fun labelOf(pkg: String): String = try {
        val info = packageManager.getApplicationInfo(pkg, 0)
        packageManager.getApplicationLabel(info).toString()
    } catch (_: PackageManager.NameNotFoundException) {
        pkg
    }

    private companion object {
        const val TAG = "LinkForgeNotify"
        const val MAX_ITEMS = 100
        const val MAX_TITLE_CHARS = 120
        const val MAX_TEXT_CHARS = 500
    }
}
