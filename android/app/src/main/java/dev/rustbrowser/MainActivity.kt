package dev.rustbrowser

import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.getValue
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import dev.rustbrowser.device.VideoWindow
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.MediaAction
import dev.rustbrowser.engine.MediaCommand
import dev.rustbrowser.ffi.Theme
import dev.rustbrowser.ui.BrowserScreen
import dev.rustbrowser.ui.BrowserTheme
import dev.rustbrowser.ui.collectOnMainThread
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val engine: BrowserEngine
        get() = (application as BrowserApplication).engine
    private val videoWindow by lazy { VideoWindow(this) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        (application as BrowserApplication).media
        lifecycleScope.launch {
            combine(engine.fullScreen, engine.playback, ::Pair).collect { (fullScreen, playback) ->
                videoWindow.update(fullScreen, playback)
            }
        }
        // When recreated, the link was already opened the first time.
        if (savedInstanceState == null) receive(intent)
        setContent {
            val settings by engine.settings.collectOnMainThread()
            val theme = settings?.theme ?: Theme.SYSTEM
            BrowserTheme(theme) { BrowserScreen(engine) }
        }
    }

    /** The home button, but not when another app comes up by itself. */
    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        videoWindow.onLeaving()
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        // Closing the window stops the video, while making it large again does not.
        if (!isInPictureInPictureMode && !lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
            engine.control(MediaCommand.Do(MediaAction.PAUSE))
        }
    }

    override fun onStart() {
        super.onStart()
        engine.send { setVisible(true) }
    }

    override fun onStop() {
        engine.send { setVisible(false) }
        super.onStop()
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
