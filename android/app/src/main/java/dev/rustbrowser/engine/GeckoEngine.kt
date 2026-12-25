package dev.rustbrowser.engine

import android.content.Context
import android.net.Uri
import android.util.Log
import android.view.View
import androidx.annotation.MainThread
import dev.rustbrowser.ffi.EngineEvent
import kotlin.concurrent.thread
import org.json.JSONObject
import org.mozilla.geckoview.AllowOrDeny
import org.mozilla.geckoview.GeckoResult
import org.mozilla.geckoview.GeckoRuntime
import org.mozilla.geckoview.GeckoRuntimeSettings
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.GeckoView
import org.mozilla.geckoview.WebExtension
import org.mozilla.geckoview.WebRequestError
import org.mozilla.geckoview.WebResponse

/**
 * GeckoView, with one page at a time.
 *
 * Its runtime can only start once in a process, so there is one of these for the whole
 * app. The constructor throws if that fails.
 */
@MainThread
class GeckoEngine(private val context: Context, private val listener: EngineListener) : EnginePort {
    private val runtime = GeckoRuntime.create(
        context,
        GeckoRuntimeSettings.Builder()
            // The phone's own DNS. Mode 2 (first, with fallback) would do too, but never
            // mode 3 (only): then a network that blocks the DNS server blocks every page.
            .trustedRecursiveResolverMode(GeckoRuntimeSettings.TRR_MODE_OFF)
            .aboutConfigEnabled(false)
            .consoleOutput(false)
            .build(),
    )
    private var session = newSession()
    private var view: GeckoView? = null
    private var visible = false

    init {
        runtime.delegate = GeckoRuntime.Delegate { listener.onEngineLost("The engine shut down") }
        observeRequests()
    }

    override fun load(url: String) {
        // A page that crashed leaves a closed session behind, which can be used again.
        if (!session.isOpen) open(session)
        session.load(GeckoSession.Loader().uri(url))
    }

    override fun stop() = session.stop()

    override fun goBack() = session.goBack()

    override fun reset() {
        val old = session
        view?.releaseSession()
        session = newSession()
        session.setActive(visible)
        view?.setSession(session)
        old.close()
    }

    override fun exitFullScreen() = session.exitFullScreen()

    override fun setVisible(visible: Boolean) {
        this.visible = visible
        if (session.isOpen) session.setActive(visible)
    }

    override fun createView(context: Context): View {
        view?.releaseSession()
        return GeckoView(context).also {
            it.setSession(session)
            view = it
        }
    }

    override fun releaseView(view: View) {
        if (this.view === view) {
            this.view?.releaseSession()
            this.view = null
        }
    }

    private fun newSession() = GeckoSession().also { session ->
        val events = SessionEvents()
        session.progressDelegate = events
        session.navigationDelegate = events
        session.contentDelegate = events
        session.promptDelegate = events
        open(session)
    }

    private fun open(session: GeckoSession) {
        session.open(runtime)
        session.setActive(visible)
    }

    /** Installs the extension that reports HTTP answers. Pages load without it as well. */
    private fun observeRequests() {
        val messages = object : WebExtension.MessageDelegate {
            override fun onMessage(app: String, message: Any, sender: WebExtension.MessageSender): GeckoResult<Any>? {
                if (message is JSONObject) report(message)
                return GeckoResult.fromValue("received")
            }
        }
        runtime.webExtensionController.ensureBuiltIn("resource://android/assets/observer/", "observer@rustbrowser.dev")
            .accept(
                { extension -> extension?.setMessageDelegate(messages, "browser") },
                { error -> Log.w(TAG, "HTTP answers will be missing from error reports", error) },
            )
    }

    private fun report(message: JSONObject) {
        val server = message.optString("server").takeIf { it.isNotEmpty() && it != "null" }
        val error = message.optString("error")
        if (error.isNotEmpty()) {
            listener.onEvent(EngineEvent.RequestFailed(error))
        } else {
            val status = message.optInt("status")
            if (status in 100..999) listener.onEvent(EngineEvent.Response(status.toUShort(), server))
        }
    }

    /** Passes on what happens in a session, as long as it is the current one. */
    private inner class SessionEvents :
        GeckoSession.ProgressDelegate,
        GeckoSession.NavigationDelegate,
        GeckoSession.ContentDelegate,
        GeckoSession.PromptDelegate {

        private fun send(from: GeckoSession, event: EngineEvent) {
            if (from === session) listener.onEvent(event)
        }

        override fun onPageStart(session: GeckoSession, url: String) = send(session, EngineEvent.Started(url))

        override fun onProgressChange(session: GeckoSession, progress: Int) =
            send(session, EngineEvent.Progress(progress.coerceIn(0, 100).toUByte()))

        override fun onPageStop(session: GeckoSession, success: Boolean) = send(session, EngineEvent.Ended(success))

        override fun onSecurityChange(
            session: GeckoSession,
            securityInfo: GeckoSession.ProgressDelegate.SecurityInformation,
        ) = send(session, EngineEvent.Security(securityInfo.isSecure))

        override fun onLocationChange(
            session: GeckoSession,
            url: String?,
            perms: List<GeckoSession.PermissionDelegate.ContentPermission>,
            hasUserGesture: Boolean,
        ) {
            if (url != null) send(session, EngineEvent.Location(url))
        }

        override fun onCanGoBack(session: GeckoSession, canGoBack: Boolean) =
            send(session, EngineEvent.CanGoBack(canGoBack))

        override fun onLoadRequest(
            session: GeckoSession,
            request: GeckoSession.NavigationDelegate.LoadRequest,
        ): GeckoResult<AllowOrDeny>? {
            val scheme = request.uri.substringBefore(':').lowercase()
            if (scheme !in SCHEMES) {
                listener.onForeignLink(scheme)
                return GeckoResult.deny()
            }
            if (request.target == GeckoSession.NavigationDelegate.TARGET_WINDOW_NEW) {
                // There is only one page so far, so links to new windows open in it.
                session.loadUri(request.uri)
                return GeckoResult.deny()
            }
            return GeckoResult.allow()
        }

        override fun onNewSession(session: GeckoSession, uri: String): GeckoResult<GeckoSession>? {
            if (uri.isNotEmpty() && uri != "about:blank") session.loadUri(uri)
            return null
        }

        /** Returning nothing keeps the engine from showing an error page of its own. */
        override fun onLoadError(session: GeckoSession, uri: String?, error: WebRequestError): GeckoResult<String>? {
            val known = EngineError.of(error.code)
            send(session, EngineEvent.Failed(uri, known.error, known.name))
            return null
        }

        override fun onTitleChange(session: GeckoSession, title: String?) = send(session, EngineEvent.Title(title))

        override fun onFirstContentfulPaint(session: GeckoSession) = send(session, EngineEvent.Painted)

        override fun onFullScreen(session: GeckoSession, fullScreen: Boolean) = listener.onFullScreen(fullScreen)

        override fun onCrash(session: GeckoSession) = send(session, EngineEvent.Crashed)

        override fun onKill(session: GeckoSession) = send(session, EngineEvent.Killed)

        override fun onExternalResponse(session: GeckoSession, response: WebResponse) {
            // Closing may wait for the network.
            thread { runCatching { response.body?.close() } }
            send(session, EngineEvent.Download)
        }

        override fun onFilePrompt(
            session: GeckoSession,
            prompt: GeckoSession.PromptDelegate.FilePrompt,
        ): GeckoResult<GeckoSession.PromptDelegate.PromptResponse> {
            val result = GeckoResult<GeckoSession.PromptDelegate.PromptResponse>()
            val request = FileRequest(
                mimeTypes = prompt.mimeTypes.orEmpty().toList(),
                multiple = prompt.type == GeckoSession.PromptDelegate.FilePrompt.Type.MULTIPLE,
            ) { files: List<Uri> ->
                result.complete(if (files.isEmpty()) prompt.dismiss() else prompt.confirm(context, files.toTypedArray()))
            }
            listener.onFilePicker(request)
            return result
        }
    }

    private companion object {
        const val TAG = "RustBrowser"

        /** Everything else belongs to other apps or to the engine itself. */
        val SCHEMES = setOf("http", "https", "about", "data", "blob", "javascript")
    }
}
