package com.linkforge.app.mirror

import android.app.Activity
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import com.linkforge.app.LinkForgeApp
import com.linkforge.app.service.LinkForgeService

/**
 * Invisible activity that shows Android's screen-capture dialog.
 *
 * Android only returns the consent to an activity. On acceptance the consent
 * goes to [LinkForgeService], which must hold the `mediaProjection` foreground
 * type before the capture can start.
 */
class ProjectionConsentActivity : ComponentActivity() {

    private val consent = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) { result ->
        val data = result.data
        if (result.resultCode == Activity.RESULT_OK && data != null) {
            LinkForgeService.startCapture(this, result.resultCode, data)
        } else {
            (application as LinkForgeApp).graph.mirror.onConsentDenied()
        }
        finish()
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState != null) {
            // The dialog result is delivered to the recreated activity.
            return
        }
        val manager = getSystemService(MediaProjectionManager::class.java)
        val intent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            // Mirroring means the whole screen, not one app.
            manager.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
        } else {
            manager.createScreenCaptureIntent()
        }
        consent.launch(intent)
    }
}
