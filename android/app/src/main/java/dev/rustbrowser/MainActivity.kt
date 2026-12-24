package dev.rustbrowser

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ui.BrowserScreen
import dev.rustbrowser.ui.BrowserTheme

class MainActivity : ComponentActivity() {
    private val engine: BrowserEngine
        get() = (application as BrowserApplication).engine

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // When recreated, the link was already opened the first time.
        if (savedInstanceState == null) openLink(intent)
        setContent {
            BrowserTheme { BrowserScreen(engine) }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        openLink(intent)
    }

    private fun openLink(intent: Intent) {
        val link = intent.data?.takeIf { intent.action == Intent.ACTION_VIEW } ?: return
        // Other apps can send any address to an exported activity.
        if (link.scheme?.lowercase() in listOf("http", "https")) {
            engine.openInNewTab(link.toString())
        }
    }
}
