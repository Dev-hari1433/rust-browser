package dev.rustbrowser

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import dev.rustbrowser.engine.BrowserController
import dev.rustbrowser.ui.BrowserScreen
import dev.rustbrowser.ui.BrowserTheme

class MainActivity : ComponentActivity() {
    private val browser: BrowserController
        get() = (application as BrowserApplication).browser

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // When recreated, the link was already opened the first time.
        if (savedInstanceState == null) receive(intent)
        setContent { BrowserTheme { BrowserScreen(browser) } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    override fun onStart() {
        super.onStart()
        browser.setVisible(true)
    }

    override fun onStop() {
        browser.setVisible(false)
        super.onStop()
    }

    /** Other apps can send anything to an exported activity. */
    private fun receive(intent: Intent) {
        val link = intent.data ?: return
        if (intent.action == Intent.ACTION_VIEW && link.scheme?.lowercase() in listOf("http", "https")) {
            browser.open(link.toString())
        }
    }
}
