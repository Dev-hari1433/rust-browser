package dev.rustbrowser.engine

import android.os.Process
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import androidx.annotation.MainThread
import dev.rustbrowser.ffi.AccessibleNode
import dev.rustbrowser.ffi.Browser
import dev.rustbrowser.ffi.BrowserException
import dev.rustbrowser.ffi.BrowserListener
import dev.rustbrowser.ffi.BrowserOptions
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ffi.InternalPage
import dev.rustbrowser.ffi.Key
import dev.rustbrowser.ffi.Prompt
import dev.rustbrowser.ffi.PromptAnswer
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.Touch
import java.io.File
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

sealed interface KeyboardRequest {
    data class Show(val multiline: Boolean) : KeyboardRequest

    data object Hide : KeyboardRequest
}

/** What a page needs from the phone, once the user has allowed it. */
sealed interface DeviceRequest {
    data class WriteClipboard(val text: String) : DeviceRequest

    data class ReadClipboard(val id: ULong) : DeviceRequest

    data class StartLocation(val highAccuracy: Boolean) : DeviceRequest

    data object StopLocation : DeviceRequest
}

/**
 * The app's view of the Rust browser.
 *
 * Nothing here blocks: loading the library and starting the engine happen in the
 * background, and calls made with [send] before that finishes are replayed in order.
 * After that, such a call only puts a message in a queue.
 */
@MainThread
class BrowserEngine(private val directory: File) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val waiting = ArrayDeque<(Browser) -> Unit>()
    private var browser: Browser? = null
    private val started = CompletableDeferred<Browser>()

    private val _state = MutableStateFlow(
        BrowserState(
            activeTab = null, tabs = emptyList(), canUndoClose = false,
            blockedRequests = 0uL, blockedTotal = 0uL, savedBytes = 0uL, find = null,
        ),
    )
    val state: StateFlow<BrowserState> = _state.asStateFlow()

    private val _settings = MutableStateFlow<Settings?>(null)
    /** Null until the engine has read them. */
    val settings: StateFlow<Settings?> = _settings.asStateFlow()

    private val _downloads = MutableStateFlow<List<DownloadInfo>>(emptyList())
    val downloads: StateFlow<List<DownloadInfo>> = _downloads.asStateFlow()

    private val _prompts = MutableStateFlow<List<Prompt>>(emptyList())
    /** What pages wait for the user to answer, oldest first. */
    val prompts: StateFlow<List<Prompt>> = _prompts.asStateFlow()

    private val _accessibleNodes = MutableStateFlow<List<AccessibleNode>>(emptyList())
    /** The page as a screen reader sees it. Empty unless one is running. */
    val accessibleNodes: StateFlow<List<AccessibleNode>> = _accessibleNodes.asStateFlow()

    private val _failure = MutableStateFlow<String?>(null)
    val failure: StateFlow<String?> = _failure.asStateFlow()

    private val _messages = MutableSharedFlow<String>(extraBufferCapacity = 8)
    /** Arrive on the main thread. */
    val messages: SharedFlow<String> = _messages.asSharedFlow()

    private val _keyboard = MutableSharedFlow<KeyboardRequest>(extraBufferCapacity = 8)
    val keyboard: SharedFlow<KeyboardRequest> = _keyboard.asSharedFlow()

    private val _pageAtTop = MutableSharedFlow<Boolean>(extraBufferCapacity = 8)
    /** For every finger put down: whether it can pull to refresh. */
    val pageAtTop: SharedFlow<Boolean> = _pageAtTop.asSharedFlow()

    private val _internalPages = Channel<InternalPage>(Channel.UNLIMITED)
    /** Pages of the app itself that were asked for by address, such as `about:perf`. */
    val internalPages: Flow<InternalPage> = _internalPages.receiveAsFlow()

    private val _deviceRequests = Channel<DeviceRequest>(Channel.UNLIMITED)
    val deviceRequests: Flow<DeviceRequest> = _deviceRequests.receiveAsFlow()

    /** Called on a Rust thread. Flows are safe to update from there. */
    private val listener = object : BrowserListener {
        override fun onStateChanged(state: BrowserState) {
            _state.value = state
        }

        override fun onDownloadsChanged(downloads: List<DownloadInfo>) {
            _downloads.value = downloads
        }

        override fun onSettingsChanged(settings: Settings) {
            _settings.value = settings
        }

        override fun onKeyboardRequested(multiline: Boolean) {
            _keyboard.tryEmit(KeyboardRequest.Show(multiline))
        }

        override fun onKeyboardDismissed() {
            _keyboard.tryEmit(KeyboardRequest.Hide)
        }

        override fun onMessage(message: String) = showMessage(message)

        override fun onEngineFailed(reason: String) {
            Log.e(TAG, "The browser engine stopped: $reason")
            _failure.value = reason
        }

        override fun onPrompt(prompt: Prompt) = _prompts.update { it + prompt }

        override fun onPromptDismissed(id: ULong) = forgetPrompt(id)

        override fun onPageAtTop(atTop: Boolean) {
            _pageAtTop.tryEmit(atTop)
        }

        override fun onClipboardWrite(text: String) = request(DeviceRequest.WriteClipboard(text))

        override fun onClipboardRead(id: ULong) = request(DeviceRequest.ReadClipboard(id))

        override fun onLocationWanted(highAccuracy: Boolean) = request(DeviceRequest.StartLocation(highAccuracy))

        override fun onLocationNotWanted() = request(DeviceRequest.StopLocation)

        override fun onAccessibilityTree(nodes: List<AccessibleNode>) {
            _accessibleNodes.value = nodes
        }

        override fun onInternalPage(page: InternalPage) {
            _internalPages.trySend(page)
        }

        private fun request(request: DeviceRequest) {
            _deviceRequests.trySend(request)
        }
    }

    init {
        scope.launch {
            val browser = try {
                withContext(Dispatchers.IO) {
                    val sinceLaunch = SystemClock.uptimeMillis() - Process.getStartUptimeMillis()
                    val options = BrowserOptions(directory.path, sinceLaunch.toUInt())
                    Browser(options, listener).also { _settings.value = it.settings() }
                }
            } catch (error: BrowserException) {
                fail(error)
                return@launch
            } catch (error: UnsatisfiedLinkError) {
                fail(error)
                return@launch
            }
            this@BrowserEngine.browser = browser
            while (true) {
                val action = waiting.removeFirstOrNull() ?: break
                action(browser)
            }
            started.complete(browser)
        }
    }

    /** Calls one of the functions of [Browser] that return at once. */
    fun send(action: Browser.() -> Unit) {
        val browser = browser
        if (browser != null) browser.action() else if (_failure.value == null) waiting += action
    }

    /**
     * Calls one of the functions of [Browser] that may take a while.
     *
     * Ends on the main thread even for callers without a thread of their own, such as
     * effects under Compose's test rule, which would go on in the background.
     */
    suspend fun <T> query(block: Browser.() -> T): T = withContext(Dispatchers.Main.immediate) {
        val browser = started.await()
        withContext(Dispatchers.IO) { browser.block() }
    }

    /**
     * Like [query], for things the user asked for: finishes even if the screen is left,
     * and shows a message if it fails.
     */
    fun change(block: Browser.() -> Unit) {
        scope.launch {
            try {
                query(block)
            } catch (error: BrowserException) {
                showMessage(error.message.orEmpty())
            }
        }
    }

    fun answer(prompt: Prompt, answer: PromptAnswer) {
        forgetPrompt(prompt.id)
        send { answerPrompt(prompt.id, answer) }
    }

    fun showMessage(message: String) {
        scope.launch { _messages.emit(message) }
    }

    fun attachSurface(surface: Surface, width: Int, height: Int, density: Float) = send {
        if (!NativeSurface.attach(surfaceToken().toLong(), surface, width, height, density)) {
            Log.w(TAG, "The surface was gone before the engine could use it")
        }
    }

    fun touch(pointer: Int, phase: Touch, x: Float, y: Float) {
        // Not worth replaying: there was nothing on screen to touch.
        browser?.touch(pointer, phase, x, y)
    }

    fun insertText(text: String) = send { insertText(text) }

    fun pressKey(key: Key) = send { pressKey(key) }

    private fun forgetPrompt(id: ULong) = _prompts.update { prompts -> prompts.filter { it.id != id } }

    private fun fail(error: Throwable) {
        Log.e(TAG, "The browser engine could not start", error)
        waiting.clear()
        _failure.value = error.message ?: error.toString()
    }

    private companion object {
        const val TAG = "RustBrowser"
    }
}
