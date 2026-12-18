package com.linkforge.app.pc

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.viewmodel.compose.viewModel
import com.linkforge.app.ui.LinkForgeTheme

/** Shows the PC screen and controls the PC from the phone. */
class PcRemoteActivity : ComponentActivity() {

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            LinkForgeTheme {
                val viewModel: PcRemoteViewModel = viewModel()
                PcRemoteScreen(viewModel = viewModel, onClose = { finish() })
            }
        }
    }
}
