package dev.rustbrowser.engine

import android.content.Context
import android.content.Intent
import android.util.Log
import android.view.View
import androidx.annotation.MainThread
import androidx.annotation.StringRes
import dev.rustbrowser.R
import dev.rustbrowser.device.Favicons
import dev.rustbrowser.ffi.AppFacts
import dev.rustbrowser.ffi.BrowserException
import dev.rustbrowser.ffi.BrowserInterface
import dev.rustbrowser.ffi.BrowserListener
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ffi.EnginePort
import dev.rustbrowser.ffi.InternalPage
import dev.rustbrowser.ffi.Prompt
import dev.rustbrowser.ffi.PromptAnswer
import dev.rustbrowser.ffi.Settings
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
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

/** A short text for the user: one of the app's, or one that Rust wrote. */
sealed interface Message {
    data class Resource(@param:StringRes val id: Int, val argument: String? = null) : Message

    data class Text(val text: String) : Message
}

/** Android's permissions that a page needs. Has to be answered once. */
class PermissionRequest(val permissions: List<String>, val answer: (Boolean) -> Unit)

/** What the app needs from a browser engine, apart from the calls that Rust makes. */
@MainThread
interface Engine : EnginePort {
    /** Everything the engine reports goes to Rust from now on, and its calls are carried out. */
    fun connect(core: BrowserInterface)

    fun createView(context: Context): View

    fun releaseView(view: View)

    fun exitFullScreen()

    /** Does something with what plays. */
    fun control(command: MediaCommand)

    /** Connects to a site that is likely to be opened next. Nothing is sent to it yet. */
    fun preconnect(url: String)

    /** Returns whether it was about something that the engine showed outside of the app. */
    fun onIntent(intent: Intent): Boolean
}

/** A page with a long text to read. */
data class Article(val tab: ULong, val url: String)

/** What the engine tells the app rather than Rust. */
@MainThread
interface EngineHost {
    fun onFullScreen(fullScreen: Boolean)

    /** One of the constants of `ActivityInfo` that the page wants, or null for any. */
    fun onOrientation(orientation: Int?)

    /** Null once nothing plays. */
    fun onPlayback(playback: Playback?)

    fun onAndroidPermissions(request: PermissionRequest)

    /** The icon of a site, as a PNG file. */
    fun onIcon(host: String, picture: ByteArray)

    /** The page of a tab has a text that the reader mode could show. */
    fun onArticle(tab: ULong, url: String)

    /** Stored data of sites is about to go, and what the app keeps about them has to go too. */
    fun onForget()

    fun onMessage(message: Message)

    /** The engine is gone and only comes back in a new process. */
    fun onEngineLost(reason: String)
}

/**
 * The app's view of the browser: connects the screens, the Rust core and the engine.
 *
 * Nothing here blocks: loading the library happens in the background, and calls made with
 * [send] before that finishes are replayed in order. No fault in the core or the engine
 * ends the app: a call that goes wrong is reported and skipped, and if one of them cannot
 * run at all, [failure] says why and a new process is the way out.
 */
@MainThread
class BrowserEngine(
    private val scope: CoroutineScope,
    startCore: (BrowserListener, EnginePort) -> BrowserInterface,
    startEngine: (EngineHost) -> Engine,
    val icons: Favicons,
    private val background: CoroutineDispatcher = Dispatchers.IO,
) {
    private val waiting = ArrayDeque<BrowserInterface.() -> Unit>()
    private var core: BrowserInterface? = null
    private val started = CompletableDeferred<BrowserInterface>()

    private val _engine = MutableStateFlow<Engine?>(null)
    /** Null until pages can be shown. */
    val engine: StateFlow<Engine?> = _engine.asStateFlow()

    private val _state = MutableStateFlow(
        BrowserState(
            activeTab = null, tabs = emptyList(), canUndoClose = false,
            groups = emptyList(), blockedRequests = 0uL, blockedTotal = 0uL, savedBytes = 0uL, savedMillis = 0uL, find = null,
        ),
    )
    val state: StateFlow<BrowserState> = _state.asStateFlow()

    private val _settings = MutableStateFlow<Settings?>(null)
    /** Null until Rust has read them. */
    val settings: StateFlow<Settings?> = _settings.asStateFlow()

    private val _downloads = MutableStateFlow<List<DownloadInfo>>(emptyList())
    val downloads: StateFlow<List<DownloadInfo>> = _downloads.asStateFlow()

    private val _knownDownloads = MutableStateFlow<List<DownloadInfo>?>(null)
    /** The same, but null until the core has said what there is. */
    val knownDownloads: StateFlow<List<DownloadInfo>?> = _knownDownloads.asStateFlow()

    private val _prompts = MutableStateFlow<List<Prompt>>(emptyList())
    /** What pages wait for the user to answer, oldest first. */
    val prompts: StateFlow<List<Prompt>> = _prompts.asStateFlow()

    private val _permissions = MutableStateFlow<List<PermissionRequest>>(emptyList())
    /** What Android has to ask the user before a page can go on, oldest first. */
    val permissions: StateFlow<List<PermissionRequest>> = _permissions.asStateFlow()

    private val _failure = MutableStateFlow<String?>(null)
    /** Why the browser cannot run in this process any more. */
    val failure: StateFlow<String?> = _failure.asStateFlow()

    private val _fullScreen = MutableStateFlow(false)
    /** Whether a page, mostly a video, covers everything. */
    val fullScreen: StateFlow<Boolean> = _fullScreen.asStateFlow()

    private val _orientation = MutableStateFlow<Int?>(null)
    /** How the page in full screen wants the phone to be held, if it says so. */
    val orientation: StateFlow<Int?> = _orientation.asStateFlow()

    private val _playback = MutableStateFlow<Playback?>(null)
    /** What pages play. */
    val playback: StateFlow<Playback?> = _playback.asStateFlow()

    private val _messages = MutableSharedFlow<Message>(extraBufferCapacity = 8)
    /** Arrive on the main thread. */
    val messages: SharedFlow<Message> = _messages.asSharedFlow()

    private val _articles = MutableSharedFlow<Article>(extraBufferCapacity = 1, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    /** Pages with a long text, as they finish loading. */
    val articles: SharedFlow<Article> = _articles.asSharedFlow()

    private val _internalPages = Channel<InternalPage>(Channel.UNLIMITED)
    /** Pages of the app itself that were asked for by address, such as `about:perf`. */
    val internalPages: Flow<InternalPage> = _internalPages.receiveAsFlow()

    /** Called on a Rust thread. Flows are safe to update from there. */
    private val listener = object : BrowserListener {
        override fun onStateChanged(state: BrowserState) {
            _state.value = state
        }

        override fun onDownloadsChanged(downloads: List<DownloadInfo>) {
            _downloads.value = downloads
            _knownDownloads.value = downloads
        }

        override fun onSettingsChanged(settings: Settings) {
            _settings.value = settings
        }

        override fun onMessage(message: String) = showMessage(message)

        override fun onEngineFailed(reason: String) = fail(reason)

        override fun onPrompt(prompt: Prompt) = _prompts.update { it + prompt }

        override fun onPromptDismissed(id: ULong) = forgetPrompt(id)

        override fun onInternalPage(page: InternalPage) {
            _internalPages.trySend(page)
        }
    }

    private val host = object : EngineHost {
        override fun onFullScreen(fullScreen: Boolean) {
            _fullScreen.value = fullScreen
            if (!fullScreen) _orientation.value = null
        }

        override fun onOrientation(orientation: Int?) {
            _orientation.value = orientation
        }

        override fun onPlayback(playback: Playback?) {
            _playback.value = playback
        }

        override fun onAndroidPermissions(request: PermissionRequest) = _permissions.update { it + request }

        override fun onIcon(host: String, picture: ByteArray) = icons.store(host, picture)

        override fun onArticle(tab: ULong, url: String) {
            _articles.tryEmit(Article(tab, url))
        }

        override fun onForget() = icons.clear()

        override fun onMessage(message: Message) = show(message)

        override fun onEngineLost(reason: String) = fail(reason)
    }

    init {
        scope.launch {
            try {
                val engine = startEngine(host)
                val browser = withContext(background) {
                    startCore(listener, engine).also { _settings.value = it.settings() }
                }
                engine.connect(browser)
                core = browser
                _engine.value = engine
                while (true) call(waiting.removeFirstOrNull() ?: break)
                started.complete(browser)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                // Also errors, such as a native library that does not fit the phone.
                Log.e(TAG, "The browser could not start", error)
                fail(error.message ?: error.toString())
            }
        }
    }

    /** Calls one of the functions of the core that return at once. */
    fun send(action: BrowserInterface.() -> Unit) {
        if (core != null) call(action) else if (_failure.value == null) waiting += action
    }

    /** A panic in Rust arrives as an exception that no declaration mentions. */
    private fun call(action: BrowserInterface.() -> Unit) {
        try {
            core?.action()
        } catch (error: Exception) {
            contained(error)
        }
    }

    private fun contained(error: Exception) {
        if (error is BrowserException) return showMessage(error.message.orEmpty())
        Log.e(TAG, "A call to Rust failed", error)
        show(Message.Resource(R.string.contained_fault))
    }

    /**
     * Asks the core something that may take a while. Returns [fallback] if that goes wrong.
     */
    suspend fun <T> ask(fallback: T, question: BrowserInterface.() -> T): T = try {
        query(question)
    } catch (error: CancellationException) {
        throw error
    } catch (error: Exception) {
        contained(error)
        fallback
    }

    /** Like [ask], for callers that deal with a [BrowserException] themselves. */
    @Throws(BrowserException::class)
    suspend fun <T> query(question: BrowserInterface.() -> T): T {
        val browser = started.await()
        return withContext(background) { browser.question() }
    }

    /** Does something that may fail, and returns whether it worked. */
    suspend fun attempt(onFailure: (String) -> Unit = ::showMessage, action: BrowserInterface.() -> Unit): Boolean = try {
        query(action)
        true
    } catch (error: CancellationException) {
        throw error
    } catch (error: BrowserException) {
        onFailure(error.message.orEmpty())
        false
    } catch (error: Exception) {
        contained(error)
        false
    }

    /**
     * For things the user asked for: finishes even if the screen is left, and shows a
     * message if it fails.
     */
    fun change(action: BrowserInterface.() -> Unit) {
        scope.launch { ask(Unit, action) }
    }

    fun answer(prompt: Prompt, answer: PromptAnswer) {
        forgetPrompt(prompt.id)
        send { answerPrompt(prompt.id, answer) }
    }

    fun answer(request: PermissionRequest, allowed: Boolean) {
        if (request !in _permissions.value) return
        _permissions.update { it - request }
        onEngine { request.answer(allowed) }
    }

    fun exitFullScreen() {
        if (!_fullScreen.value) return
        _fullScreen.value = false
        _orientation.value = null
        onEngine { exitFullScreen() }
    }

    fun control(command: MediaCommand) = onEngine { control(command) }

    fun preconnect(url: String) {
        if (url.startsWith("https://")) onEngine { preconnect(url) }
    }

    fun onIntent(intent: Intent): Boolean = _engine.value?.onIntent(intent) == true

    fun createView(context: Context, engine: Engine): View = engine.createView(context)

    /** Empty if Rust itself is what failed. */
    suspend fun errorReport(app: AppFacts): String = if (core == null) "" else ask("") { errorReport(app) }

    /** Exceptions of the engine must not end the app either. */
    private fun onEngine(action: Engine.() -> Unit) {
        try {
            _engine.value?.action()
        } catch (error: Exception) {
            Log.e(TAG, "A call to the engine failed", error)
            show(Message.Resource(R.string.contained_fault))
        }
    }

    fun showMessage(message: String) = show(Message.Text(message))

    fun show(message: Message) {
        scope.launch { _messages.emit(message) }
    }

    private fun forgetPrompt(id: ULong) = _prompts.update { prompts -> prompts.filter { it.id != id } }

    private fun fail(reason: String) {
        Log.e(TAG, "The browser stopped: $reason")
        scope.launch {
            waiting.clear()
            _failure.compareAndSet(null, reason)
        }
    }

    private companion object {
        const val TAG = "RustBrowser"
    }
}
