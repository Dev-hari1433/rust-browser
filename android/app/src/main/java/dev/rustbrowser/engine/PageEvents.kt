package dev.rustbrowser.engine

import android.net.Uri
import android.util.Log
import dev.rustbrowser.ffi.EngineNews
import dev.rustbrowser.ffi.PageEvent
import java.io.File
import org.mozilla.geckoview.AllowOrDeny
import org.mozilla.geckoview.GeckoResult
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.GeckoSession.ContentDelegate
import org.mozilla.geckoview.GeckoSession.HistoryDelegate
import org.mozilla.geckoview.GeckoSession.NavigationDelegate
import org.mozilla.geckoview.GeckoSession.PermissionDelegate.ContentPermission
import org.mozilla.geckoview.GeckoSession.ProgressDelegate
import org.mozilla.geckoview.WebRequestError
import org.mozilla.geckoview.WebResponse

/** Passes on what happens to a page. */
class PageEvents(
    private val page: Page,
    private val news: (EngineNews) -> Unit,
    private val bodies: Bodies,
    private val prompts: PagePrompts,
    private val host: EngineHost,
    private val openPopup: (Page, String) -> GeckoSession?,
    /** Whether an empty window may not go to an address. */
    private val refuses: (Opener, String) -> Boolean,
) : ProgressDelegate, NavigationDelegate, ContentDelegate, HistoryDelegate {
    private fun report(event: PageEvent) {
        // Without addresses: what somebody visits is no business of the log.
        if (event !is PageEvent.Progress) Log.i(TAG, "Tab ${page.tab}: ${event.javaClass.simpleName}")
        news(EngineNews.Page(page.tab, event))
    }

    // --- Loading ---

    override fun onPageStart(session: GeckoSession, url: String) = report(PageEvent.Started(url))

    override fun onProgressChange(session: GeckoSession, progress: Int) =
        report(PageEvent.Progress(progress.coerceIn(0, 100).toUByte()))

    override fun onPageStop(session: GeckoSession, success: Boolean) {
        // Nothing of a private page stays in a file for longer than necessary.
        if (page.private) page.document?.let(File::delete)
        report(PageEvent.Ended(success))
        session.flushSessionState()
    }

    override fun onSecurityChange(session: GeckoSession, securityInfo: ProgressDelegate.SecurityInformation) =
        report(PageEvent.Security(securityInfo.isSecure))

    override fun onSessionStateChange(session: GeckoSession, sessionState: GeckoSession.SessionState) {
        page.state = sessionState
    }

    override fun onLocationChange(
        session: GeckoSession,
        url: String?,
        perms: List<ContentPermission>,
        hasUserGesture: Boolean,
    ) {
        if (url == null) return
        val host = Uri.parse(url).host
        if (host != page.host) prompts.left(page)
        page.host = host
        page.url = url
        if (url != "about:blank") page.opener = null
        report(PageEvent.Location(url))
        // Otherwise Gecko tells the new history only after ten seconds, and going back
        // would lead somewhere else until then.
        session.flushSessionState()
    }

    override fun onLoadRequest(session: GeckoSession, request: NavigationDelegate.LoadRequest): GeckoResult<AllowOrDeny>? {
        val scheme = request.uri.substringBefore(':').lowercase()
        if (scheme in SCHEMES) {
            // Opened empty, and only now it says where it goes.
            val opener = page.opener ?: return GeckoResult.allow()
            if (!refuses(opener, request.uri)) return GeckoResult.allow()
            page.opener = null
            news(EngineNews.CloseRequested(page.tab))
            return GeckoResult.deny()
        }
        // Pages cannot lead to files, but the app shows its own documents this way.
        if (scheme == "file" && page.document?.name == request.uri.substringAfterLast('/')) return GeckoResult.allow()
        // An answer of a server can take a moment, but a page that asks out of nothing is an ad.
        val isWanted = page.tap?.let { it.isYoungerThan(ANSWER_MS) && (it.link != null || it.onControl) } ?: request.hasUserGesture
        news(EngineNews.ForeignLink(page.tab, request.uri, isWanted))
        return GeckoResult.deny()
    }

    override fun onNewSession(session: GeckoSession, uri: String): GeckoResult<GeckoSession>? =
        openPopup(page, uri)?.let { GeckoResult.fromValue(it) }

    /** Returning nothing keeps the engine from showing an error page of its own. */
    override fun onLoadError(session: GeckoSession, uri: String?, error: WebRequestError): GeckoResult<String>? {
        val known = EngineError.of(error.code)
        report(PageEvent.Failed(uri, known.error, known.name))
        return null
    }

    // --- The page itself ---

    override fun onTitleChange(session: GeckoSession, title: String?) = report(PageEvent.Title(title))

    override fun onFirstContentfulPaint(session: GeckoSession) = report(PageEvent.Painted)

    override fun onFullScreen(session: GeckoSession, fullScreen: Boolean) = host.onFullScreen(fullScreen)

    override fun onCloseRequest(session: GeckoSession) = news(EngineNews.CloseRequested(page.tab))

    override fun onCrash(session: GeckoSession) = ended(PageEvent.Crashed)

    override fun onKill(session: GeckoSession) = ended(PageEvent.Killed)

    /** The session is closed by now, but can be opened again. */
    private fun ended(event: PageEvent) {
        page.forgetConnection()
        host.onFullScreen(false)
        report(event)
    }

    override fun onContextMenu(session: GeckoSession, screenX: Int, screenY: Int, element: ContentDelegate.ContextElement) {
        val image = element.srcUri.takeIf { element.type == ContentDelegate.ContextElement.TYPE_IMAGE }
        if (element.linkUri == null && image == null) return
        prompts.contextMenu(page, element.linkUri, image)
    }

    override fun onExternalResponse(session: GeckoSession, response: WebResponse) {
        fun header(name: String) = response.headers.entries.find { it.key.equals(name, ignoreCase = true) }?.value
        // The length is that of what was sent, which Gecko has unpacked already.
        val isPacked = header("Content-Encoding").let { it != null && it != "identity" }
        news(
            EngineNews.Download(
                tab = page.tab,
                url = response.uri,
                disposition = header("Content-Disposition"),
                mime = header("Content-Type")?.substringBefore(';')?.trim()?.ifEmpty { null },
                total = header("Content-Length")?.toULongOrNull().takeUnless { isPacked },
                tag = header("ETag"),
                // Without one, Rust asks for the file itself.
                body = response.body?.let(bodies::keep),
            ),
        )
    }

    // --- History ---

    override fun onVisited(session: GeckoSession, url: String, lastVisitedURL: String?, flags: Int): GeckoResult<Boolean>? {
        val isPage = flags and HistoryDelegate.VISIT_TOP_LEVEL != 0
        val isDetour = flags and
            (HistoryDelegate.VISIT_REDIRECT_SOURCE or HistoryDelegate.VISIT_REDIRECT_SOURCE_PERMANENT or HistoryDelegate.VISIT_UNRECOVERABLE_ERROR) != 0
        if (!isPage || isDetour || page.private || !url.startsWith("http")) return GeckoResult.fromValue(false)
        news(EngineNews.Visited(page.tab, url))
        return GeckoResult.fromValue(true)
    }

    override fun onHistoryStateChange(session: GeckoSession, historyList: HistoryDelegate.HistoryList) {
        val current = historyList.currentIndex
        if (current !in historyList.indices) return
        val urls = historyList.map { it.uri }
        // Documents of the app are gone by the time the state is needed.
        val state = page.state?.toString()?.takeUnless { state ->
            state.length > MAX_STATE || urls.any { it.startsWith("file:") }
        }
        news(EngineNews.HistoryChanged(page.tab, urls, current.toUInt(), historyList[current].title, state))
    }

    private companion object {
        const val TAG = "RustBrowser"

        /** Everything else belongs to other apps or to the engine itself. */
        val SCHEMES = setOf("http", "https", "about", "data", "blob", "javascript")

        /** How long after a tap a page may ask to open another app. */
        const val ANSWER_MS = 15_000L

        /** Pages can put a lot into their history. */
        const val MAX_STATE = 1 shl 20
    }
}
