package dev.rustbrowser

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.Theme
import dev.rustbrowser.ui.BrowserScreen
import dev.rustbrowser.ui.BrowserTheme
import dev.rustbrowser.ui.collectOnMainThread
import dev.rustbrowser.ui.isDark

class MainActivity : ComponentActivity() {
    private val engine: BrowserEngine
        get() = (application as BrowserApplication).engine

    override fun onCreate(savedInstanceState: Bundle?) {
        // Until the settings are known, which say how the app looks.
        installSplashScreen().setKeepOnScreenCondition {
            engine.settings.value == null && engine.failure.value == null
        }
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        // When recreated, the link was already opened the first time.
        if (savedInstanceState == null) receive(intent)
        setContent {
            val settings by engine.settings.collectOnMainThread()
            val theme = settings?.theme ?: Theme.SYSTEM
            val dark = isDark(theme)
            LaunchedEffect(dark) { engine.send { setDarkTheme(dark) } }
            BrowserTheme(theme) { BrowserScreen(engine) }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        receive(intent)
    }

    /** Other apps can send anything to an exported activity. */
    private fun receive(intent: Intent) {
        when (intent.action) {
            Intent.ACTION_VIEW -> {
                val link = intent.data ?: return
                if (link.scheme?.lowercase() in listOf("http", "https")) openTab(link.toString())
            }
            Intent.ACTION_SEND -> {
                val text = intent.getStringExtra(Intent.EXTRA_TEXT)?.trim().orEmpty()
                // Apps like to put the title of a page before its address. Text without
                // an address is searched for.
                val shared = ADDRESS.find(text)?.value ?: text.take(MAX_SEARCH)
                if (shared.isNotEmpty()) openTab(shared)
            }
        }
    }

    private fun openTab(text: String) = engine.send {
        val private = engine.state.value.activeTab?.private == true
        // Going back leads to the tab before, but private and normal ones stay apart.
        if (private) openInTab(text, private = false, background = false) else openLink(text, background = false)
    }

    private companion object {
        val ADDRESS = Regex("""https?://\S+""", RegexOption.IGNORE_CASE)
        const val MAX_SEARCH = 500
    }
}
