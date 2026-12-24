package dev.rustbrowser.engine

import android.util.Log
import android.view.Surface
import androidx.annotation.MainThread
import dev.rustbrowser.ffi.Browser
import dev.rustbrowser.ffi.BrowserException
import dev.rustbrowser.ffi.BrowserListener
import dev.rustbrowser.ffi.BrowserOptions
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.Key
import dev.rustbrowser.ffi.Touch
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

sealed interface KeyboardRequest {
    data class Show(val multiline: Boolean) : KeyboardRequest

    data object Hide : KeyboardRequest
}

/**
 * The app's view of the Rust browser.
 *
 * Every method returns immediately: loading the library and starting the engine
 * happen in the background, and calls made before that finishes are replayed in
 * order. After that, a call only puts a message in a queue.
 */
@MainThread
class BrowserEngine(private val dataDir: File) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val waiting = ArrayDeque<(Browser) -> Unit>()
    private var browser: Browser? = null

    private val _state = MutableStateFlow(BrowserState(activeTab = null, tabCount = 0u, blockedRequests = 0uL))
    val state: StateFlow<BrowserState> = _state.asStateFlow()

    private val _failure = MutableStateFlow<String?>(null)
    val failure: StateFlow<String?> = _failure.asStateFlow()

    private val _messages = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val messages: SharedFlow<String> = _messages.asSharedFlow()

    private val _keyboard = MutableSharedFlow<KeyboardRequest>(extraBufferCapacity = 8)
    val keyboard: SharedFlow<KeyboardRequest> = _keyboard.asSharedFlow()

    /** Called on a Rust thread. Flows are safe to update from there. */
    private val listener = object : BrowserListener {
        override fun onStateChanged(state: BrowserState) {
            _state.value = state
        }

        override fun onKeyboardRequested(multiline: Boolean) {
            _keyboard.tryEmit(KeyboardRequest.Show(multiline))
        }

        override fun onKeyboardDismissed() {
            _keyboard.tryEmit(KeyboardRequest.Hide)
        }

        override fun onMessage(message: String) {
            _messages.tryEmit(message)
        }

        override fun onEngineFailed(reason: String) {
            _failure.value = reason
        }
    }

    init {
        scope.launch {
            val started = try {
                withContext(Dispatchers.IO) {
                    Browser(BrowserOptions(File(dataDir, "browser").path), listener)
                }
            } catch (error: BrowserException) {
                fail(error)
                return@launch
            } catch (error: UnsatisfiedLinkError) {
                fail(error)
                return@launch
            }
            browser = started
            while (true) {
                val action = waiting.removeFirstOrNull() ?: break
                action(started)
            }
        }
    }

    fun open(input: String) = run { it.open(input) }

    fun openInNewTab(input: String) = run { it.openInNewTab(input) }

    fun reload() = run { it.reload() }

    fun stop() = run { it.stop() }

    fun goBack() = run { it.goBack() }

    fun goForward() = run { it.goForward() }

    fun closeTab() = run { it.closeTab() }

    fun setVisible(visible: Boolean) = run { it.setVisible(visible) }

    fun attachSurface(surface: Surface, width: Int, height: Int, density: Float) = run {
        if (!NativeSurface.attach(it.surfaceToken().toLong(), surface, width, height, density)) {
            Log.w(TAG, "The surface was gone before the engine could use it")
        }
    }

    fun resizeSurface(width: Int, height: Int) = run { it.resizeSurface(width.toUInt(), height.toUInt()) }

    fun detachSurface() = run { it.detachSurface() }

    fun touch(pointer: Int, phase: Touch, x: Float, y: Float) {
        // Not worth replaying: there was nothing on screen to touch.
        browser?.touch(pointer, phase, x, y)
    }

    fun insertText(text: String) = run { it.insertText(text) }

    fun pressKey(key: Key) = run { it.pressKey(key) }

    private fun run(action: (Browser) -> Unit) {
        val browser = browser
        if (browser != null) action(browser) else if (_failure.value == null) waiting += action
    }

    private fun fail(error: Throwable) {
        Log.e(TAG, "The browser engine could not start", error)
        waiting.clear()
        _failure.value = error.message ?: error.toString()
    }

    private companion object {
        const val TAG = "RustBrowser"
    }
}
