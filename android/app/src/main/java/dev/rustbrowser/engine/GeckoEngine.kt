package dev.rustbrowser.engine

import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.View
import android.view.accessibility.AccessibilityEvent
import androidx.annotation.AnyThread
import androidx.annotation.MainThread
import androidx.annotation.OptIn
import androidx.annotation.WorkerThread
import dev.rustbrowser.R
import dev.rustbrowser.device.SiteNotifications
import dev.rustbrowser.ffi.BrowserInterface
import dev.rustbrowser.ffi.CookieBlocking
import dev.rustbrowser.ffi.DohMode
import dev.rustbrowser.ffi.EngineCall
import dev.rustbrowser.ffi.EngineNews
import dev.rustbrowser.ffi.EngineReply
import dev.rustbrowser.ffi.EngineSettings
import dev.rustbrowser.ffi.PageOptions
import dev.rustbrowser.ffi.PageTap
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlin.concurrent.thread
import org.json.JSONArray
import org.json.JSONObject
import org.mozilla.geckoview.AllowOrDeny
import org.mozilla.geckoview.ContentBlocking
import org.mozilla.geckoview.ExperimentalGeckoViewApi
import org.mozilla.geckoview.GeckoPreferenceController
import org.mozilla.geckoview.GeckoResult
import org.mozilla.geckoview.GeckoRuntime
import org.mozilla.geckoview.GeckoRuntimeSettings
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.GeckoSession.PermissionDelegate
import org.mozilla.geckoview.GeckoSessionSettings
import org.mozilla.geckoview.GeckoView
import org.mozilla.geckoview.GeckoWebExecutor
import org.mozilla.geckoview.OrientationController
import org.mozilla.geckoview.StorageController.ClearFlags

/**
 * GeckoView, with a session for every tab that has a page.
 *
 * Its runtime can only start once in a process, so there is one of these for the whole
 * app. The constructor throws if that fails. Everything happens on the main thread, apart
 * from [execute], which hands over to it.
 */
@MainThread
class GeckoEngine(private val context: Context, private val host: EngineHost) : Engine {
    private val main = Handler(Looper.getMainLooper())
    private val runtime = GeckoRuntime.create(
        context,
        GeckoRuntimeSettings.Builder()
            // The phone's own DNS, until the settings say something else.
            .trustedRecursiveResolverMode(GeckoRuntimeSettings.TRR_MODE_OFF)
            .contentBlocking(
                ContentBlocking.Settings.Builder()
                    // Every site gets its own set of cookies from the others it includes.
                    .cookieBehavior(ContentBlocking.CookieBehavior.ACCEPT_FIRST_PARTY_AND_ISOLATE_OTHERS)
                    .cookieBehaviorPrivateMode(ContentBlocking.CookieBehavior.ACCEPT_FIRST_PARTY_AND_ISOLATE_OTHERS)
                    .build(),
            )
            .aboutConfigEnabled(false)
            .consoleOutput(false)
            .build(),
    )
    @Volatile
    private var core: BrowserInterface? = null
    private var extension: PageExtension? = null
    private val bodies = Bodies()
    private val connections = GeckoWebExecutor(runtime)
    private val pages = HashMap<ULong, Page>()
    private val prompts = PagePrompts(context, ::news, host, ::forget)
    private val notifications = SiteNotifications(context)
    private val documents = File(context.filesDir, "documents")

    private var view: PageView? = null
    private var visible = false
    private var active: ULong? = null

    /** The page that Android's media controls are about: the last one that played something. */
    private var playing: Page? = null
    private var backgroundPlayback = true
    private var exactSites = emptyList<String>()

    /** What came before [connect]. */
    private val early = ArrayDeque<EngineCall>()

    /** Loads that wait for the extension. Null once it is there, or is not coming. */
    private var held: MutableList<() -> Unit>? = mutableListOf()

    /** What the user chose for pages. Null for the phone's own setting. */
    private var dark: Boolean? = null

    /** Draws the page once more, see [redraw]. */
    private val redraws = List(REDRAWS.size) { Runnable(::redraw) }

    /** How many pictures are being taken of the page on screen, which has to stay there. */
    private var captures = 0

    init {
        runtime.delegate = GeckoRuntime.Delegate { host.onEngineLost("The engine shut down") }
        runtime.webNotificationDelegate = notifications
        runtime.orientationController.delegate = object : OrientationController.OrientationDelegate {
            override fun onOrientationLock(orientation: Int): GeckoResult<AllowOrDeny> {
                host.onOrientation(orientation)
                return GeckoResult.allow()
            }

            override fun onOrientationUnlock() = host.onOrientation(null)
        }
        // Left behind when Android ended the app.
        documents.deleteRecursively()
        forgetPermissions()
    }

    override fun connect(core: BrowserInterface) {
        this.core = core
        extension = PageExtension(runtime, core, { pages.values }, host, ::releaseLoads).also { it.install() }
        main.postDelayed(::releaseLoads, EXTENSION_PATIENCE)
        while (true) run(early.removeFirstOrNull() ?: break)
    }

    private fun releaseLoads() {
        val loads = held ?: return
        held = null
        loads.forEach { it() }
    }

    // --- The view ---

    override fun createView(context: Context): View {
        view?.releaseSession()
        return PageView(context).also {
            view = it
            it.addOnLayoutChangeListener { _, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom ->
                if (right - left != oldRight - oldLeft || bottom - top != oldBottom - oldTop) redrawSoon()
            }
            show(active)
        }
    }

    override fun releaseView(view: View) {
        if (this.view === view) {
            this.view?.releaseSession()
            this.view = null
        }
    }

    override fun exitFullScreen() {
        active?.let(pages::get)?.session?.exitFullScreen()
    }

    override fun control(command: MediaCommand) {
        // The video may have ended in the small window, and its page must not stay covered.
        if (command == MediaCommand.Fill(false)) return pages.values.forEach { extension?.fill(it, on = false) }
        val page = playing ?: return
        if (command is MediaCommand.Fill) extension?.fill(page, command.on)
        if (command is MediaCommand.Skip && extension?.skip(page, command.seconds) == true) return
        page.media.carryOut(command)
    }

    override fun onIntent(intent: Intent) = notifications.open(intent)

    override fun preconnect(url: String) = connections.speculativeConnect(url)

    /** The controls belong to whatever began to play last. */
    private fun onMedia(page: Page) {
        val playback = page.media.playback
        when {
            playback?.playing == true && playing !== page -> {
                // Two pages at once are only noise.
                playing?.takeIf { it.media.playback?.playing == true }?.media?.carryOut(MediaCommand.Do(MediaAction.PAUSE))
                playing = page
            }
            playing == null && playback != null -> playing = page
            playing !== page -> return
        }
        if (playback == null) {
            playing = null
            if (page.playsUnseen) {
                page.playsUnseen = false
                show(active)
            }
        }
        keep(page)
        tellPlayback()
    }

    /** Gecko silences a page that is covered by the start page or by another tab, and does not say so. */
    private fun tellPlayback() = host.onPlayback(playing?.takeIf { it.tab == active }?.media?.playback)

    private fun show(tab: ULong?) {
        active = tab
        tellPlayback()
        // The picture of the page before would be of nothing.
        if (captures > 0) return
        val session = tab?.let(pages::get)?.session
        pages.values.forEach { page -> setActive(page, page.playsUnseen || visible && page.session === session) }
        val view = view ?: return
        if (view.session === session) return
        view.releaseSession()
        if (session != null) {
            // Otherwise the page before stays visible until this one draws.
            view.coverUntilFirstPaint(if (isDark()) Color.BLACK else Color.WHITE)
            view.setSession(session)
            redrawSoon()
        }
    }

    /**
     * A page that does not move is drawn once after its surface changed. If Android still had
     * the old surface at that moment, part of the page would stay empty.
     */
    private fun redrawSoon() = redraws.forEachIndexed { index, redraw ->
        main.removeCallbacks(redraw)
        main.postDelayed(redraw, REDRAWS[index])
    }

    /** Taking a picture is the one way to have Gecko draw everything again. */
    private fun redraw() {
        val view = view ?: return
        // What screen readers know is still from the page that was in the view before.
        view.parent?.notifySubtreeAccessibilityStateChanged(
            view, view, AccessibilityEvent.CONTENT_CHANGE_TYPE_SUBTREE,
        )
        if (visible && captures == 0 && view.session?.isOpen == true) view.capturePixels().accept({}, {})
    }

    /**
     * GeckoView hides a page by itself as soon as its surface is gone, which happens before Rust
     * hears that the app was left. So it has to know in advance that this one goes on.
     */
    @OptIn(ExperimentalGeckoViewApi::class)
    private fun keep(page: Page) {
        val isKept = backgroundPlayback && (page.playsUnseen || page.media.playback?.playing == true)
        if (page.isKept == isKept) return
        page.isKept = isKept
        val missed = page.session.sessionPictureInPicture.setKeepActive(isKept)
        if (missed && !visible) {
            page.active = null
            setActive(page, page.playsUnseen)
        }
    }

    private fun setActive(page: Page, active: Boolean) {
        if (page.active == active) return
        page.active = active
        page.session.setActive(active)
    }

    // --- Calls from Rust ---

    override fun execute(call: EngineCall) {
        main.post { if (core == null) early += call else run(call) }
    }

    private fun run(call: EngineCall) {
        try {
            carryOut(call)
        } catch (error: Exception) {
            Log.e(TAG, "The engine could not do what it was asked for", error)
            requestOf(call)?.let { reply(it, EngineReply.Failed(error.message ?: error.toString())) }
            host.onMessage(Message.Resource(R.string.contained_fault))
        }
    }

    private fun requestOf(call: EngineCall): ULong? = when (call) {
        is EngineCall.ReadPage -> call.request
        is EngineCall.Thumbnail -> call.request
        is EngineCall.Cookies -> call.request
        is EngineCall.SaveBody -> call.request
        is EngineCall.ClearBrowsingData -> call.request
        is EngineCall.ClearSite -> call.request
        else -> null
    }

    private fun carryOut(call: EngineCall) {
        when (call) {
            is EngineCall.Configure -> configure(call.settings)
            is EngineCall.SetVisible -> {
                visible = call.visible
                // To the page it looks as if it stayed on screen, because many stop by themselves
                // otherwise. A page that is paused stays ready for the controls.
                pages.values.forEach { page ->
                    page.playsUnseen = !visible && backgroundPlayback && page === playing && page.media.playback?.playing == true
                }
                show(active)
                pages.values.forEach(::keep)
            }
            is EngineCall.Load -> load(call.tab, call.url, call.options, call.state)
            is EngineCall.Reload -> afresh(call.tab)?.reload()
            is EngineCall.Stop -> pages[call.tab]?.let { page ->
                // It may not even have begun.
                page.expected = null
                page.session.stop()
            }
            is EngineCall.GoBack -> afresh(call.tab)?.goBack(ANY_PAGE)
            is EngineCall.GoForward -> afresh(call.tab)?.goForward(ANY_PAGE)
            is EngineCall.GoTo -> afresh(call.tab)?.gotoHistoryIndex(call.index.toInt())
            is EngineCall.ActivateTab -> show(call.tab)
            is EngineCall.CloseTab -> close(call.tab)
            is EngineCall.AnswerPrompt -> prompts.answer(call.id, call.answer)
            is EngineCall.SetZoom -> pages[call.tab]?.let { page ->
                page.zoom = call.zoom
                extension?.zoom(page)
            }
            is EngineCall.SetDesktopMode -> pages[call.tab]?.let { setDesktop(it, call.enabled) }
            is EngineCall.Find -> find(call.text)
            is EngineCall.FindNext -> find(null, if (call.forward) 0 else GeckoSession.FINDER_FIND_BACKWARDS)
            is EngineCall.ReadPage -> read(call.request)
            is EngineCall.ShowReader -> pages[call.tab]?.let { showDocument(it, call.html, replace = true) }
            is EngineCall.ShowSaved -> showDocument(prepare(call.tab, call.options), call.html, call.options.replace)
            is EngineCall.Thumbnail -> capture(call.request, call.maxWidth.toInt())
            is EngineCall.Cookies -> cookies(call)
            is EngineCall.SaveBody -> save(call)
            is EngineCall.DropBody -> bodies.drop(call.body)
            is EngineCall.ClearBrowsingData -> clear(call)
            is EngineCall.ClearSite -> clearSite(call)
            // Gecko forgets them itself together with the last private session.
            EngineCall.ClearPrivateData -> Unit
        }
    }

    private fun isDark() = dark
        ?: (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES)

    private fun configure(settings: EngineSettings) {
        runtime.settings.setGlobalPrivacyControl(settings.globalPrivacyControl)
        if (settings.dohMode != DohMode.OFF) runtime.settings.setTrustedRecursiveResolverUri(settings.dohEndpoint)
        runtime.settings.setTrustedRecursiveResolverMode(
            when (settings.dohMode) {
                DohMode.OFF -> GeckoRuntimeSettings.TRR_MODE_OFF
                DohMode.OPPORTUNISTIC -> GeckoRuntimeSettings.TRR_MODE_FIRST
                // Only ever because the user chose it.
                DohMode.STRICT -> GeckoRuntimeSettings.TRR_MODE_ONLY
            },
        )
        runtime.settings.setPreferredColorScheme(
            when (settings.dark) {
                null -> GeckoRuntimeSettings.COLOR_SCHEME_SYSTEM
                true -> GeckoRuntimeSettings.COLOR_SCHEME_DARK
                false -> GeckoRuntimeSettings.COLOR_SCHEME_LIGHT
            },
        )
        dark = settings.dark
        extension?.console = settings.console
        extension?.rules = settings.pages
        backgroundPlayback = settings.backgroundPlayback
        pages.values.forEach(::keep)
        prompts.blockPopups = settings.blockPopups
        prompts.protectedMedia = settings.protectedMedia
        runtime.settings.setForceUserScalableEnabled(settings.forceZoom)
        val cookies = when (settings.cookies) {
            CookieBlocking.OFF -> ContentBlocking.CookieBehavior.ACCEPT_ALL
            // Every site gets its own set of cookies from the others it includes.
            CookieBlocking.CROSS_SITE -> ContentBlocking.CookieBehavior.ACCEPT_FIRST_PARTY_AND_ISOLATE_OTHERS
            CookieBlocking.ALL -> ContentBlocking.CookieBehavior.ACCEPT_NONE
        }
        runtime.settings.contentBlocking.setCookieBehavior(cookies).setCookieBehaviorPrivateMode(cookies)
        runtime.settings.setFingerprintingProtection(settings.blockFingerprinting)
        runtime.settings.setFingerprintingProtectionPrivateBrowsing(settings.blockFingerprinting)
        if (settings.exactSites != exactSites) answerExactly(settings.exactSites)
    }

    /**
     * Sites that get exact answers about this device although others do not. Only in memory, as
     * some may have been visited in a private tab.
     */
    @OptIn(ExperimentalGeckoViewApi::class)
    private fun answerExactly(sites: List<String>) {
        exactSites = sites
        val rules = JSONArray(
            sites.map { JSONObject().put("firstPartyDomain", it).put("overrides", "-AllTargets") },
        )
        GeckoPreferenceController.setGeckoPref(
            "privacy.fingerprintingProtection.granularOverrides", rules.toString(), GeckoPreferenceController.PREF_BRANCH_DEFAULT,
        ).accept({}, { error -> Log.w(TAG, "The sites with exact answers could not be set", error) })
    }

    // --- Pages ---

    /** The app itself leads to another page, so what was touched in the one before says nothing about it. */
    private fun afresh(tab: ULong): GeckoSession? = pages[tab]?.also { it.tap = null }?.session

    private fun load(tab: ULong, url: String, options: PageOptions, saved: String?) {
        val page = prepare(tab, options)
        page.expected = url
        val state = saved?.let { runCatching { GeckoSession.SessionState.fromString(it) }.getOrNull() }
        val load = {
            // The user may have closed the tab, or asked for something else meanwhile.
            if (pages[tab] === page && page.expected == url) {
                if (state != null && state.getOrNull(state.currentIndex)?.uri == url) {
                    // Also brings back the pages before and after it.
                    page.session.restoreState(state)
                } else {
                    val flags =
                        if (options.replace) GeckoSession.LOAD_FLAGS_REPLACE_HISTORY else GeckoSession.LOAD_FLAGS_NONE
                    page.session.load(GeckoSession.Loader().uri(url).flags(flags))
                }
            }
        }
        held?.add(load) ?: load()
    }

    /** The page of a tab, ready to load something: a new one, or one that crashed, is opened. */
    private fun prepare(tab: ULong, options: PageOptions): Page {
        val page = pages[tab] ?: adopt(tab, options.private)
        page.zoom = options.zoom
        setDesktop(page, options.desktop)
        if (!page.session.isOpen) {
            // After a crash it has lost the surface of the view, and only asks for one when it
            // comes into a view. Without that, the next page would stay white.
            if (view?.session === page.session) view?.releaseSession()
            page.session.open(runtime)
            page.active = null
            setActive(page, visible && active == tab)
        }
        if (active == tab) show(tab)
        return page
    }

    /** Makes the session for a tab without opening it. */
    private fun adopt(tab: ULong, private: Boolean): Page {
        val settings = GeckoSessionSettings.Builder()
            .usePrivateMode(private)
            // Videos do not go on where nobody sees them, see `playsUnseen`.
            .suspendMediaWhenInactive(true)
            .build()
        val page = Page(tab, private, GeckoSession(settings))
        page.media = PageMedia(page, ::onMedia)
        val events = PageEvents(page, ::news, bodies, prompts, host, ::openPopup, ::refuses)
        page.session.progressDelegate = events
        page.session.navigationDelegate = events
        page.session.contentDelegate = events
        page.session.historyDelegate = events
        page.session.mediaSessionDelegate = page.media
        page.session.promptDelegate = prompts.of(page)
        page.session.permissionDelegate = prompts.permissionsOf(page)
        val input = page.session.textInput
        input.setDelegate(CursorWatch(input.delegate) { if (view?.session === page.session) view?.onCursor() })
        extension?.watch(page)
        // Creates it. Gecko leaves out every page that arrives before it is there, and the view
        // would only ask for it later: such a page would be empty for screen readers.
        page.session.accessibility
        pages[tab] = page
        return page
    }

    /** A page opens a new tab. Gecko opens the session itself and loads the address. */
    private fun openPopup(opener: Page, url: String): GeckoSession? {
        val address = url.takeUnless { it.isEmpty() || it == "about:blank" }
        val touched = opener.tap?.takeIf { it.isYoungerThan(TAP_MS) }
        val asker = opener.url?.let { Opener(opener.tab, it, touched?.run { PageTap(link, onControl, isUsed) }) }
        // Without a word: it is an ad, and a question about it would be no better.
        if (asker != null && refuses(asker, address)) return null
        touched?.isUsed = true
        val tab = core?.nextTabId() ?: return null
        val popup = adopt(tab, opener.private)
        if (address == null) popup.opener = asker
        // A link to another app may lead through a window of its own.
        if (touched?.link != null) popup.tap = touched
        popup.expected = address
        announce(popup, opener.tab, address, POPUP_PATIENCE)
        return popup.session
    }

    private fun refuses(opener: Opener, address: String?): Boolean =
        prompts.blockPopups && core?.refusesWindow(opener.tab, opener.url, address, opener.tap) == true

    /** Only once Gecko has opened it: before that, nothing may be done with the session. */
    private fun announce(popup: Page, opener: ULong, address: String?, patience: Int) {
        when {
            popup.session.isOpen -> news(EngineNews.PopupOpened(popup.tab, opener, address))
            patience > 0 -> main.postDelayed({ announce(popup, opener, address, patience - 1) }, 10)
            else -> close(popup.tab)
        }
    }

    private fun setDesktop(page: Page, enabled: Boolean) {
        page.session.settings.userAgentMode =
            if (enabled) GeckoSessionSettings.USER_AGENT_MODE_DESKTOP else GeckoSessionSettings.USER_AGENT_MODE_MOBILE
        page.session.settings.viewportMode =
            if (enabled) GeckoSessionSettings.VIEWPORT_MODE_DESKTOP else GeckoSessionSettings.VIEWPORT_MODE_MOBILE
    }

    private fun close(tab: ULong) {
        val page = pages.remove(tab) ?: return
        page.document?.delete()
        prompts.left(page)
        prompts.drop(page)
        page.media.forget()
        if (view?.session === page.session) view?.releaseSession()
        page.session.close()
    }

    /** Shows HTML that the app wrote. Its file is not called by the address of the page. */
    private fun showDocument(page: Page, html: String, replace: Boolean) {
        documents.mkdirs()
        val file = File(documents, "${UUID.randomUUID()}.html")
        thread(name = "document") {
            val written = runCatching { file.writeText(html) }.isSuccess
            main.post {
                if (!written) return@post host.onMessage(Message.Resource(R.string.contained_fault))
                if (pages[page.tab] !== page) {
                    file.delete()
                    return@post
                }
                page.document?.delete()
                page.document = file
                page.expected = null
                val flags = if (replace) GeckoSession.LOAD_FLAGS_REPLACE_HISTORY else GeckoSession.LOAD_FLAGS_NONE
                page.session.load(GeckoSession.Loader().uri(Uri.fromFile(file)).flags(flags))
            }
        }
    }

    // --- Questions about the page on screen ---

    private fun activePage(): Page? = active?.let(pages::get)

    private fun read(request: ULong) {
        val page = activePage()
        val extension = extension
        if (page == null || extension == null) return reply(request, EngineReply.Failed("There is no page"))
        extension.read(page) { html ->
            reply(request, html?.let(EngineReply::Text) ?: EngineReply.Failed("This page cannot be read"))
        }
    }

    private fun cookies(call: EngineCall.Cookies) {
        val extension = extension ?: return reply(call.request, EngineReply.Done)
        extension.cookies(call.url, call.private) { value ->
            reply(call.request, if (value.isNullOrEmpty()) EngineReply.Done else EngineReply.Text(value))
        }
    }

    private fun find(text: String?, flags: Int = 0) {
        val page = activePage() ?: return
        if (text != null && text.isEmpty()) return page.session.finder.clear()
        page.session.finder.displayFlags = GeckoSession.FINDER_DISPLAY_HIGHLIGHT_ALL
        page.session.finder.find(text, flags).accept(
            { result ->
                if (result != null) {
                    news(EngineNews.FindResult(page.tab, result.current.coerceAtLeast(0).toUInt(), result.total.coerceAtLeast(0).toUInt()))
                }
            },
            { error -> Log.w(TAG, "The search in the page failed", error) },
        )
    }

    private fun capture(request: ULong, maxWidth: Int) {
        val view = view
        if (view == null || view.session == null || view.session !== activePage()?.session || view.width == 0) {
            return reply(request, EngineReply.Failed("The page is not on screen"))
        }
        var over = false
        val done = {
            if (!over) {
                over = true
                captures--
                if (captures == 0) show(active)
            }
        }
        captures++
        // The next page must not wait long for the picture of this one.
        main.postDelayed(done, CAPTURE_PATIENCE)
        view.capturePixels().accept(
            { bitmap ->
                done()
                if (bitmap == null) {
                    reply(request, EngineReply.Failed("There is no picture"))
                } else {
                    thread(name = "thumbnail") { reply(request, encode(bitmap, maxWidth)) }
                }
            },
            { error ->
                done()
                reply(request, EngineReply.Failed(error?.message ?: "There is no picture"))
            },
        )
    }

    @WorkerThread
    private fun encode(bitmap: Bitmap, maxWidth: Int): EngineReply = try {
        val width = minOf(maxWidth, bitmap.width)
        val small = Bitmap.createScaledBitmap(bitmap, width, (bitmap.height * width / bitmap.width).coerceAtLeast(1), true)
        val bytes = ByteArrayOutputStream()
        small.compress(Bitmap.CompressFormat.JPEG, JPEG_QUALITY, bytes)
        EngineReply.Bytes(bytes.toByteArray())
    } catch (error: Exception) {
        EngineReply.Failed(error.message ?: error.toString())
    }

    private fun save(call: EngineCall.SaveBody) = bodies.save(
        call.body, call.path,
        onProgress = { bytes -> news(EngineNews.Received(call.body, bytes)) },
        onDone = { result ->
            val reply = result.fold(EngineReply::Size) { error ->
                if (error !is IOException) Log.w(TAG, "A download failed", error)
                EngineReply.Failed(error.message ?: "The connection was cut off")
            }
            reply(call.request, reply)
        },
    )

    // --- Stored data ---

    private fun clear(call: EngineCall.ClearBrowsingData) {
        val sites = if (call.sites) ClearFlags.SITE_DATA or ClearFlags.AUTH_SESSIONS else 0L
        val cache = if (call.cache) ClearFlags.ALL_CACHES else 0L
        val flags = sites or cache
        // Also for the history alone, as they tell the same.
        forgetIcons()
        if (flags == 0L) return reply(call.request, EngineReply.Done)
        runtime.storageController.clearData(flags).accept(
            { reply(call.request, EngineReply.Done) },
            { error -> reply(call.request, EngineReply.Failed(error?.message ?: "The data could not be deleted")) },
        )
    }

    private fun forgetIcons() {
        extension?.forgetIcons()
        host.onForget()
    }

    private fun clearSite(call: EngineCall.ClearSite) {
        val flags = ClearFlags.SITE_DATA or ClearFlags.AUTH_SESSIONS or ClearFlags.ALL_CACHES
        runtime.storageController.clearDataFromHost(call.host, flags).accept(
            { reply(call.request, EngineReply.Done) },
            { error -> reply(call.request, EngineReply.Failed(error?.message ?: "The data could not be deleted")) },
        )
    }

    /** Rust remembers what a site may do. Gecko would do so as well, and disagree some day. */
    private fun forgetPermissions() {
        runtime.storageController.allPermissions.accept(
            { all -> all.orEmpty().filter { it.permission == PermissionDelegate.PERMISSION_GEOLOCATION }.forEach(::forget) },
            { error -> Log.w(TAG, "The permissions could not be read", error) },
        )
    }

    private fun forget(permission: PermissionDelegate.ContentPermission) =
        runtime.storageController.setPermission(permission, PermissionDelegate.ContentPermission.VALUE_PROMPT)

    // --- Reports to Rust ---

    @AnyThread
    private fun reply(request: ULong, reply: EngineReply) = contained { core?.engineReplied(request, reply) }

    @AnyThread
    private fun news(news: EngineNews) = contained { core?.engineNews(news) }

    @AnyThread
    private fun contained(action: () -> Unit) {
        try {
            action()
        } catch (error: Exception) {
            Log.e(TAG, "Rust did not take in what the engine reported", error)
            main.post { host.onMessage(Message.Resource(R.string.contained_fault)) }
        }
    }

    private companion object {
        const val TAG = "RustBrowser"
        const val JPEG_QUALITY = 80

        // In milliseconds.
        /**
         * How long the first page waits for the blocker. A slow phone needs several seconds after
         * a cold start, and if the extension fails, it says so at once.
         */
        const val EXTENSION_PATIENCE = 30_000L
        const val CAPTURE_PATIENCE = 1_000L

        /** When to draw a page again after its surface changed. */
        val REDRAWS = longArrayOf(300, 1_200)

        /** How often to look whether a new window is open. */
        const val POPUP_PATIENCE = 500

        /** Browsers let a page open windows for so long after a tap. */
        const val TAP_MS = 6_000L

        /** Gecko could skip pages that nobody touched, but the user may well mean them. */
        const val ANY_PAGE = false
    }
}
