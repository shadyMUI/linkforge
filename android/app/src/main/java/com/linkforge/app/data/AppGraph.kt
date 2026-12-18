package com.linkforge.app.data

import android.content.Context
import com.linkforge.app.clipboard.ClipboardBridge
import com.linkforge.app.input.RemoteControl
import com.linkforge.app.mirror.MirrorController
import com.linkforge.app.pc.PcRemoteController
import com.linkforge.app.phone.PhoneFeatures
import com.linkforge.app.pro.ProManager
import com.linkforge.app.session.SessionController
import com.linkforge.app.update.UpdateManager

/** Dependency holder created once by [com.linkforge.app.LinkForgeApp]. */
class AppGraph(context: Context) {

    private val appContext = context.applicationContext

    val identityStore = IdentityStore(appContext)
    val pinStore = PinStore(appContext)
    val mirror = MirrorController(appContext)
    val remote = RemoteControl(mirror)
    val clipboard = ClipboardBridge(appContext)

    init {
        mirror.setBaseOverlayReset { remote.resetScreenOff() }
    }
    val phone = PhoneFeatures(appContext, remote)
    val pro = ProManager(appContext)
    val pcRemote = PcRemoteController(appContext)
    val session = SessionController(
        appContext,
        identityStore,
        pinStore,
        mirror,
        remote,
        clipboard,
        phone,
        pro,
        pcRemote,
    )
    val discovery = DiscoveryController()
    val updates = UpdateManager(appContext)
}
