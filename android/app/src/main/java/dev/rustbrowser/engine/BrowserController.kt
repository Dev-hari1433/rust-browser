package dev.rustbrowser.engine

import android.content.Context
import android.os.SystemClock
import android.util.Log
import android.view.View
import androidx.annotation.MainThread
import androidx.annotation.StringRes
import dev.rustbrowser.R
import dev.rustbrowser.ffi.AppFacts
import dev.rustbrowser.ffi.BackAction
import dev.rustbrowser.ffi.BrowserException
import dev.rustbrowser.ffi.BrowserInterface
import dev.rustbrowser.ffi.CrashReport
import dev.rustbrowser.ffi.EngineEvent
import dev.rustbrowser.ffi.LoadError
import dev.rustbrowser.ffi.NetworkState
import dev.rustbrowser.ffi.PageView
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A short text for the user: one of the app's, or one that Rust wrote. */
sealed interface Message {
    data class Resource(@param:StringRes val id: Int, val argument: String? = null) : Message

    data class Text(val text: String) : Message
}

/**
 * Connects the user, the Rust core and the engine.
 *
 * The user's wishes and the engine's events go to Rust, which decides what to show. No
 * fault in either of them ends the app: a call that goes wrong is reported and skipped,
 * and if one of them cannot run at all, [failure] says why and a new process is the way out.
 */
@MainThread
class BrowserController(
    private val scope: CoroutineScope,
    private val startCore: () -> BrowserInterface,
    private val startEngine: (EngineListener) -> EnginePort,
    private val clock: () -> Long = SystemClock::elapsedRealtime,
    private val background: CoroutineDispatcher = Dispatchers.IO,
) {
    private var core: BrowserInterface? = null
    private val _engine = MutableStateFlow<EnginePort?>(null)
    private val waiting = ArrayDeque<() -> Unit>()
    private var ticker: Job? = null
    private var network: NetworkState? = null
    private var visible = false

    private val _page = MutableStateFlow(START_PAGE)
    val page: StateFlow<PageView> = _page.asStateFlow()

    /** Null until pages can be shown. */
    val ready: StateFlow<EnginePort?> = _engine.asStateFlow()

    private val _failure = MutableStateFlow<String?>(null)
    /** Why the browser cannot run in this process any more. */
    val failure: StateFlow<String?> = _failure.asStateFlow()

    private val _fullScreen = MutableStateFlow(false)
    val fullScreen: StateFlow<Boolean> = _fullScreen.asStateFlow()

    private val _files = MutableStateFlow<FileRequest?>(null)
    /** What a page waits for the user to pick. */
    val files: StateFlow<FileRequest?> = _files.asStateFlow()

    private val _messages = Channel<Message>(Channel.BUFFERED)
    val messages: Flow<Message> = _messages.receiveAsFlow()

    private val events = object : EngineListener {
        override fun onEvent(event: EngineEvent) = handle(event)

        override fun onFullScreen(fullScreen: Boolean) {
            _fullScreen.value = fullScreen
        }

        override fun onFilePicker(request: FileRequest) {
            _files.value?.answer(emptyList())
            _files.value = request
        }

        override fun onForeignLink(scheme: String) = show(Message.Resource(R.string.foreign_link, scheme))

        override fun onEngineLost(reason: String) = fail(reason)
    }

    init {
        scope.launch {
            try {
                core = withContext(background) { startCore() }
                network?.let { state -> ask { setNetwork(state) } }
                _engine.value = startEngine(events).also { it.setVisible(visible) }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                // Also errors, such as a native library that does not fit the phone.
                Log.e(TAG, "The browser could not start", error)
                fail(error.message ?: error.toString())
                return@launch
            }
            while (true) (waiting.removeFirstOrNull() ?: break)()
        }
    }

    /** Opens an address or searches, whatever the text looks like. */
    fun open(text: String) = whenReady {
        if (text.trim() == FAILURE_TEST) return@whenReady fail("The user asked for a failure")
        val url = ask { open(text, now()) } ?: return@whenReady
        leaveFullScreen()
        engine { load(url) }
        refresh()
    }

    fun reload() = whenReady {
        val url = ask { retry(now()) } ?: return@whenReady
        engine { load(url) }
        refresh()
    }

    fun stop() = whenReady {
        ask { stop() }
        engine { stop() }
        refresh()
    }

    fun goHome() = whenReady {
        ask { goHome() }
        leaveFullScreen()
        engine { reset() }
        refresh()
    }

    /** Returns false if there is nothing to go back to and the app should be left. */
    fun back(): Boolean {
        if (_fullScreen.value) {
            leaveFullScreen()
            return true
        }
        when (ask { back() }) {
            // The engine may have left only a picture of the page before, so load it afresh.
            BackAction.DISMISSED -> reload()
            BackAction.ENGINE_BACK -> engine { goBack() }
            BackAction.HOME -> engine { reset() }
            BackAction.LEAVE_APP, null -> return false
        }
        refresh()
        return true
    }

    fun setVisible(visible: Boolean) {
        this.visible = visible
        engine { setVisible(visible) }
        // Android ended the page to get memory back, most likely while the app was away.
        if (visible && _page.value.error == LoadError.PAGE_KILLED) reload()
    }

    fun setNetwork(state: NetworkState) {
        network = state
        ask { setNetwork(state) }
    }

    fun answerFiles(request: FileRequest, files: List<android.net.Uri>) {
        request.answer(files)
        if (_files.value === request) _files.value = null
    }

    fun createView(engine: EnginePort, context: Context): View = engine.createView(context)

    fun errorReport(app: AppFacts): String = ask { errorReport(app, now()) }.orEmpty()

    suspend fun crashReports(): List<CrashReport> = withContext(background) { ask { crashReports() }.orEmpty() }

    suspend fun clearCrashReports() {
        withContext(background) { ask { clearCrashReports() } }
    }

    fun show(message: Message) {
        _messages.trySend(message)
    }

    private fun handle(event: EngineEvent) {
        val view = ask { handle(event, now()) } ?: return
        when (event) {
            EngineEvent.Crashed, EngineEvent.Killed -> _fullScreen.value = false
            EngineEvent.Download -> show(Message.Resource(R.string.downloads_later))
            else -> Unit
        }
        if (view.stopEngine) engine { stop() }
        update(view)
    }

    private fun refresh() {
        ask { view(now()) }?.let(::update)
    }

    private fun update(view: PageView) {
        _page.value = view
        if (!view.ticking) {
            ticker?.cancel()
            ticker = null
        } else if (ticker?.isActive != true) {
            ticker = scope.launch {
                while (true) {
                    delay(TICK)
                    handle(EngineEvent.Tick)
                }
            }
        }
    }

    private fun whenReady(action: () -> Unit) {
        when {
            _failure.value != null -> Unit
            _engine.value == null -> waiting += action
            else -> action()
        }
    }

    private fun leaveFullScreen() {
        if (!_fullScreen.value) return
        _fullScreen.value = false
        engine { exitFullScreen() }
    }

    /**
     * Calls Rust. Returns null if that goes wrong. A panic there arrives as an exception
     * that no declaration mentions, so everything is caught.
     */
    private fun <T> ask(question: BrowserInterface.() -> T): T? {
        val core = core ?: return null
        return try {
            core.question()
        } catch (error: BrowserException) {
            show(Message.Text(error.message.orEmpty()))
            null
        } catch (error: Exception) {
            Log.e(TAG, "A call to Rust failed", error)
            show(Message.Resource(R.string.contained_fault))
            null
        }
    }

    /** Calls the engine. Its exceptions must not end the app either. */
    private fun engine(command: EnginePort.() -> Unit) {
        val engine = _engine.value ?: return
        if (_failure.value != null) return
        try {
            engine.command()
        } catch (error: Exception) {
            Log.e(TAG, "A call to the engine failed", error)
            show(Message.Resource(R.string.contained_fault))
        }
    }

    private fun fail(reason: String) {
        waiting.clear()
        ticker?.cancel()
        if (_failure.value == null) _failure.value = reason
    }

    private fun now(): ULong = clock().toULong()

    companion object {
        private const val TAG = "RustBrowser"
        private const val TICK = 500L

        /** Typed by the user, this shows what happens when the engine is lost. */
        private const val FAILURE_TEST = "about:crash-engine"

        private val START_PAGE = PageView(
            home = true, url = "", host = "", title = null, loading = false, progress = 0u, slow = false,
            error = null, httpError = null, secure = false, ticking = false, stopEngine = false,
        )
    }
}
