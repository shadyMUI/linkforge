package com.linkforge.app

import android.app.Application
import com.linkforge.app.data.AppGraph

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
    }
}
