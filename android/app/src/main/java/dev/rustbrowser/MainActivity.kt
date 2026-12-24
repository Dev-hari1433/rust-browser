package dev.rustbrowser

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.Theme
import dev.rustbrowser.ui.BrowserScreen
import dev.rustbrowser.ui.BrowserTheme
import dev.rustbrowser.ui.isDark

class MainActivity : ComponentActivity() {
    private val engine: BrowserEngine
        get() = (application as BrowserApplication).engine

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // When recreated, the link was already opened the first time.
        if (savedInstanceState == null) openLink(intent)
        setContent {
            val settings by engine.settings.collectAsStateWithLifecycle()
            val theme = settings?.theme ?: Theme.SYSTEM
            val dark = isDark(theme)
            LaunchedEffect(dark) { engine.send { setDarkTheme(dark) } }
            BrowserTheme(theme) { BrowserScreen(engine) }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openLink(intent)
    }

    private fun openLink(intent: Intent) {
        val link = intent.data?.takeIf { intent.action == Intent.ACTION_VIEW } ?: return
        // Other apps can send any address to an exported activity.
        if (link.scheme?.lowercase() in listOf("http", "https")) {
            engine.send { openInTab(link.toString(), private = false, background = false) }
        }
    }
}
