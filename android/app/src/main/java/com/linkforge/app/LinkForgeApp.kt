package com.linkforge.app

import android.app.Application
import com.linkforge.app.data.AppGraph
import com.linkforge.app.service.ServiceRepair

/**
 * Process-wide holder of the core objects. One identity, one session controller
 * and one discovery browser exist for the whole process.
 */
class LinkForgeApp : Application() {

    lateinit var graph: AppGraph
        private set

    override fun onCreate() {
        super.onCreate()
        graph = AppGraph(this)
        graph.updates.startAutoCheck()
        // A force-stop leaves both services unbound until the app runs again.
        ServiceRepair.run(this)
    }
}
