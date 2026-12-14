package com.linkforge.app.service

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.linkforge.app.LinkForgeApp

/** Returns to the last desktop after the phone restarts or the app updates. */
class StartReceiver : BroadcastReceiver() {

    override fun onReceive(context: Context, intent: Intent) {
        when (intent.action) {
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED ->
                (context.applicationContext as LinkForgeApp).graph.session.connectLast()
        }
    }
}
