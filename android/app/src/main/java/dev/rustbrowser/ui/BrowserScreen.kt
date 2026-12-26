package dev.rustbrowser.ui

import android.app.Activity
import android.content.pm.ActivityInfo
import android.content.res.Resources
import android.view.View
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import dev.rustbrowser.BrowserApplication
import dev.rustbrowser.R
import dev.rustbrowser.device.VideoWindow
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Engine
import dev.rustbrowser.engine.Message
import dev.rustbrowser.engine.PermissionRequest
import dev.rustbrowser.ffi.Bookmark
import dev.rustbrowser.ffi.InternalPage
import dev.rustbrowser.ffi.ToolbarPosition
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** What can cover the page. */
enum class Screen {
    TABS, BOOKMARKS, HISTORY, DOWNLOADS, SAVED_PAGES, SETTINGS, SEARCH_ENGINES, USER_CONTENT,
    PERFORMANCE, NETWORK, ADBLOCK, ABOUT, INSPECTOR, CRASH_REPORTS,
}

/** What opens over all of that. */
private enum class Overlay { MENU, SITE_INFO, PAGE_DETAILS, EDIT_BOOKMARK, CLEAR_DATA }

@Composable
fun BrowserScreen(engine: BrowserEngine) {
    val state by engine.state.collectOnMainThread()
    val settings by engine.settings.collectOnMainThread()
    val failure by engine.failure.collectOnMainThread()
    val pages by engine.engine.collectOnMainThread()
    val fullScreen by engine.fullScreen.collectOnMainThread()
    val context = LocalContext.current
    val resources = LocalResources.current
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    var page by remember { mutableStateOf<View?>(null) }
    /** The latest one is on top, and going back leads to the one before. */
    var screens by rememberSaveable { mutableStateOf(ArrayList<Screen>()) }
    var overlay by remember { mutableStateOf<Overlay?>(null) }
    /** What is being typed into the address bar, if anything. */
    var draft by remember { mutableStateOf<Draft?>(null) }
    /** Which kind of tabs the tab switcher shows. */
    var privateTabs by rememberSaveable { mutableStateOf(false) }
    var finding by remember { mutableStateOf(false) }
    val tab = state.activeTab
    val screen = screens.lastOrNull()

    fun show(next: Screen) {
        screens = ArrayList(screens - next + next)
    }
    val back = { screens = ArrayList(screens.dropLast(1)) }
    val toPage = { screens = ArrayList() }

    LaunchedEffect(engine, resources) {
        // A new message replaces an older one, instead of waiting behind it.
        engine.messages.collectLatest { snackbar.showSnackbar(it.text(resources)) }
    }
    LaunchedEffect(engine) { engine.internalPages.collect { show(it.screen) } }
    failure?.let { reason ->
        FailureScreen(reason) { scope.launch { copyFailure(context, engine, reason) } }
        return
    }
    HidePrivateTabs(tab?.private == true || (screen == Screen.TABS && privateTabs))

    fun stopEditing() {
        // Give the focus to the page. Merely clearing it would hand it straight back to
        // the first field before Android 9, and keep the keyboard open.
        page?.requestFocus()
        draft = null
    }
    fun open(typed: Draft) {
        stopEditing()
        toPage()
        val (text, searchEngine) = typed
        engine.send { if (searchEngine == null) this.open(text.text) else searchWith(searchEngine, text.text) }
    }
    fun openAddress(address: String) = open(Draft(TextFieldValue(address)))
    fun stopFinding() {
        page?.requestFocus()
        finding = false
        engine.send { find("") }
    }
    // The search belongs to one page.
    LaunchedEffect(tab?.id, tab.shownUrl) { if (finding) stopFinding() }

    // The later ones go first. With none of them, the app is left but goes on. Android 12 and
    // later do that by themselves, but only if the app was started from the home screen.
    val activity = LocalActivity.current
    BackHandler { activity?.moveTaskToBack(true) }
    BackHandler(enabled = tab.canLeavePage) { engine.send { goBack() } }
    BackHandler(enabled = tab?.readerActive == true && !tab.home) { engine.send { toggleReader() } }
    BackHandler(enabled = finding, onBack = ::stopFinding)
    BackHandler(enabled = draft != null, onBack = ::stopEditing)
    BackHandler(enabled = fullScreen, onBack = engine::exitFullScreen)
    FullScreen(engine, activity, fullScreen)

    val atBottom = settings?.toolbarPosition == ToolbarPosition.BOTTOM
    val toolbar = @Composable {
        val typed = draft
        when {
            typed != null -> AddressField(
                typed, { draft = it },
                // Not `typed`: Go can come before the last letters are drawn.
                onGo = { draft?.takeIf { it.text.text.isNotBlank() }?.let(::open) ?: stopEditing() },
                ::stopEditing,
            )
            finding -> FindBar(engine, state.find, ::stopFinding)
            else -> Toolbar(
                tab,
                state.tabs.count { it.private == (tab?.private ?: false) },
                engine,
                ToolbarActions(
                    onEdit = { draft = Draft(editable(tab.shownUrl.orEmpty(), selectAll = true)) },
                    onSiteInfo = { overlay = Overlay.SITE_INFO },
                    onTabs = {
                        engine.send { updateThumbnail() }
                        privateTabs = tab?.private == true
                        show(Screen.TABS)
                    },
                    onMenu = { overlay = Overlay.MENU },
                ),
            )
        }
    }

    val themeColor = MaterialTheme.colorScheme.surface
    // The names are how tests of the finished app find things.
    Box(Modifier.fillMaxSize().semantics { testTagsAsResourceId = true }) {
        PrivateColors(tab?.private == true) {
            SystemBars(if (screen == null) MaterialTheme.colorScheme.surface else themeColor)
            // What a screen covers is not there for screen readers either.
            Surface(if (screen == null) Modifier.fillMaxSize() else Modifier.fillMaxSize().clearAndSetSemantics {}) {
                Column(if (fullScreen) Modifier else Modifier.windowInsetsPadding(pageInsets())) {
                    if (!atBottom && !fullScreen) {
                        toolbar()
                        LoadProgress(tab)
                    }
                    val status = tab?.takeUnless { it.home || fullScreen }?.httpError
                    if (tab != null && status != null) {
                        HttpNotice(tab, status.toInt()) { overlay = Overlay.PAGE_DETAILS }
                    }
                    Box(Modifier.weight(1f).fillMaxWidth()) {
                        // Stays while something covers it, because a new surface takes time.
                        pages?.let { PageView(it, engine, typing = draft != null) { view -> page = view } }
                        val error = tab?.error
                        when {
                            // The suggestions cover it.
                            tab?.home == true -> if (draft == null) StartPage(
                                engine, state,
                                onOpen = ::openAddress,
                                onSearch = { draft = Draft(TextFieldValue(), searchEngine = it) },
                                onShow = ::show,
                            )
                            tab == null || draft != null -> Unit
                            error != null -> ErrorPage(tab, error, engine) {
                                scope.launch { copyErrorReport(context, engine) }
                            }
                            tab.slow -> SlowNotice(
                                tab, { engine.send { stop() } }, { overlay = Overlay.PAGE_DETAILS },
                                Modifier.align(Alignment.BottomCenter),
                            )
                        }
                        draft?.let { typed ->
                            Suggestions(
                                typed, tab, engine,
                                nearBottom = atBottom,
                                onChange = { draft = it },
                                onSubmit = ::open,
                                onDismiss = ::stopEditing,
                            )
                        }
                        // Inside the page, so that it never covers the toolbar, nor what is there
                        // to choose from while typing.
                        if (screen == null && draft == null) SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
                    }
                    if (atBottom && !fullScreen) {
                        LoadProgress(tab)
                        toolbar()
                    }
                }
            }
        }

        if (screen != null) BackHandler(onBack = back)
        when (screen) {
            null -> Unit
            Screen.TABS -> TabsScreen(engine, state, privateTabs, { privateTabs = it }, back)
            Screen.BOOKMARKS -> BookmarksScreen(engine, back, ::openAddress)
            Screen.HISTORY -> HistoryScreen(engine, back, ::openAddress)
            Screen.DOWNLOADS -> DownloadsScreen(engine, back)
            Screen.SAVED_PAGES -> SavedPagesScreen(engine, back, onOpened = toPage)
            Screen.SETTINGS -> SettingsScreen(engine, back, ::show, onClearData = { overlay = Overlay.CLEAR_DATA })
            Screen.SEARCH_ENGINES -> SearchEnginesScreen(engine, back)
            Screen.USER_CONTENT -> UserContentScreen(engine, back)
            Screen.PERFORMANCE -> PerformanceScreen(engine, state, back)
            Screen.NETWORK -> NetworkScreen(engine, tab, back)
            Screen.ADBLOCK -> AdblockScreen(engine, state, back)
            Screen.ABOUT -> AboutScreen(engine, back, ::show)
            Screen.INSPECTOR -> InspectorScreen(engine, back)
            Screen.CRASH_REPORTS -> CrashReportsScreen(engine, back)
        }
        if (screen != null) {
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).safeDrawingPadding())
        }
    }

    val close = { overlay = null }
    when (overlay) {
        Overlay.MENU -> MenuSheet(
            engine, tab, close,
            MenuActions(
                onShow = ::show,
                onFind = { finding = true },
                onDetails = { overlay = Overlay.PAGE_DETAILS },
                onEditBookmark = { overlay = Overlay.EDIT_BOOKMARK },
                onClearData = { overlay = Overlay.CLEAR_DATA },
            ),
        )
        Overlay.SITE_INFO -> if (tab != null) SiteInfoSheet(engine, tab, onDismiss = close)
        Overlay.PAGE_DETAILS -> DetailsDialog(engine, tab, close)
        Overlay.EDIT_BOOKMARK -> tab.shownUrl?.let { EditBookmark(engine, it, close) }
        Overlay.CLEAR_DATA -> ClearDataDialog(engine, close)
        null -> Unit
    }
    Prompts(engine)
    DownloadPermissions(engine)
    PagePermissions(engine)
    CrashNotice(engine, onView = { show(Screen.CRASH_REPORTS) })
}

private val InternalPage.screen
    get() = when (this) {
        InternalPage.PERFORMANCE -> Screen.PERFORMANCE
        InternalPage.ADBLOCK -> Screen.ADBLOCK
        InternalPage.VERSION -> Screen.ABOUT
        InternalPage.SETTINGS -> Screen.SETTINGS
        InternalPage.NETWORK -> Screen.NETWORK
        InternalPage.INSPECTOR -> Screen.INSPECTOR
    }

@Composable
private fun EditBookmark(engine: BrowserEngine, url: String, onDismiss: () -> Unit) {
    val bookmark = stored(engine, null as Bookmark?) { bookmarkOf(url) }.value ?: return
    BookmarkDialog(bookmark, onDismiss, onDelete = { engine.change { deleteBookmark(bookmark.id) } }) { changed ->
        engine.change { updateBookmark(changed) }
    }
}

/** Offers the report about a crash, once. Nothing is sent anywhere by itself. */
@Composable
private fun CrashNotice(engine: BrowserEngine, onView: () -> Unit) {
    val crashes = (LocalContext.current.applicationContext as BrowserApplication).crashes
    var open by remember { mutableStateOf(false) }
    LaunchedEffect(engine) {
        val reports = engine.ask(emptyList()) { crashReports() }
        open = crashes.isNews(reports)
        crashes.markSeen(reports)
    }
    if (!open) return
    AlertDialog(
        onDismissRequest = { open = false },
        title = { Text(stringResource(R.string.crashed_before)) },
        text = { Text(stringResource(R.string.crash_reports_details)) },
        confirmButton = {
            TextButton({
                open = false
                onView()
            }) { Text(stringResource(R.string.view_report)) }
        },
        dismissButton = { TextButton({ open = false }) { Text(stringResource(R.string.not_now)) } },
    )
}

/** Keeps private pages out of screenshots and the list of recent apps. */
@Composable
private fun HidePrivateTabs(private: Boolean) {
    val window = LocalActivity.current?.window
    LaunchedEffect(window, private) {
        if (private) {
            window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        } else {
            window?.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        }
    }
}

/** Where the engine draws the page of the active tab. */
@Composable
private fun PageView(pages: Engine, engine: BrowserEngine, typing: Boolean, onView: (View?) -> Unit) = AndroidView(
    factory = { context -> engine.createView(context, pages).also(onView) },
    // Before Android 10, a SurfaceView makes everything transparent that it is not kept
    // from, including the toolbar.
    modifier = Modifier.fillMaxSize().clipToBounds().keepSize(typing),
    onRelease = {
        onView(null)
        pages.releaseView(it)
    },
)

/**
 * Lets the page keep its size while the user types an address, until the keyboard is gone. The
 * suggestions cover the page then. If its surface became smaller and at once larger again,
 * Android could go on showing only the smaller part of it.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Modifier.keepSize(typing: Boolean): Modifier {
    val keyboard = WindowInsets.imeAnimationTarget
    val kept = remember { KeptSize() }
    return layout { measurable, room ->
        if (typing) kept.keep = true else if (keyboard.getBottom(this) == 0) kept.keep = false
        // Turning the phone gives the page another size in any case.
        if (!kept.keep || kept.size.width != room.maxWidth) kept.size = IntSize(room.maxWidth, room.maxHeight)
        val page = measurable.measure(Constraints.fixed(kept.size.width, kept.size.height))
        layout(room.maxWidth, room.maxHeight) { page.place(0, 0) }
    }
}

private class KeptSize {
    var keep = false
    var size = IntSize.Zero
}

/** What changes around the app while a page, mostly a video, covers the screen. */
@Composable
private fun FullScreen(engine: BrowserEngine, activity: Activity?, on: Boolean) {
    if (!on || activity == null) return
    DisposableEffect(activity) {
        val window = activity.window
        val controller = WindowCompat.getInsetsController(window, window.decorView)
        controller.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller.hide(WindowInsetsCompat.Type.systemBars())
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose {
            window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            controller.show(WindowInsetsCompat.Type.systemBars())
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
    }
    val wanted by engine.orientation.collectOnMainThread()
    val playback by engine.playback.collectOnMainThread()
    val video = playback?.fullScreen
    LaunchedEffect(activity, wanted, video) {
        activity.requestedOrientation = VideoWindow.orientation(wanted, video)
    }
}

/** Has Android ask for what a page needs, after the user allowed the page to have it. */
@Composable
private fun PagePermissions(engine: BrowserEngine) {
    val requests by engine.permissions.collectOnMainThread()
    var asked by remember { mutableStateOf<PermissionRequest?>(null) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { answers ->
        val request = asked ?: return@rememberLauncherForActivityResult
        asked = null
        // A rough location is enough, but a call without one of its two halves is not.
        val (locations, others) = answers.entries.partition { "LOCATION" in it.key }
        val allowed = answers.isNotEmpty() && others.all { it.value } && (locations.isEmpty() || locations.any { it.value })
        engine.answer(request, allowed)
        if (!allowed) engine.show(Message.Resource(R.string.permission_missing))
    }
    val next = requests.firstOrNull()
    LaunchedEffect(next) {
        if (next == null || asked != null) return@LaunchedEffect
        asked = next
        launcher.launch(next.permissions.toTypedArray())
    }
}

private fun Message.text(resources: Resources): String = when (this) {
    is Message.Text -> text
    is Message.Resource -> argument?.let { resources.getString(id, it) } ?: resources.getString(id)
}

/**
 * What the page and the toolbar keep free of. When the keyboard goes, they take its place at
 * once, behind it: the engine needs a moment to draw a larger page, and until then there is
 * nothing to see in the new part of it.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun pageInsets(): WindowInsets =
    WindowInsets.systemBars.union(WindowInsets.displayCutout)
        .union(Smaller(WindowInsets.ime, WindowInsets.imeAnimationTarget))

private data class Smaller(val a: WindowInsets, val b: WindowInsets) : WindowInsets {
    override fun getLeft(density: Density, layoutDirection: LayoutDirection) =
        minOf(a.getLeft(density, layoutDirection), b.getLeft(density, layoutDirection))

    override fun getTop(density: Density) = minOf(a.getTop(density), b.getTop(density))

    override fun getRight(density: Density, layoutDirection: LayoutDirection) =
        minOf(a.getRight(density, layoutDirection), b.getRight(density, layoutDirection))

    override fun getBottom(density: Density) = minOf(a.getBottom(density), b.getBottom(density))
}
