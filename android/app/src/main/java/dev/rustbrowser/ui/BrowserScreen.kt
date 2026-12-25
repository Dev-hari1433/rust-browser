package dev.rustbrowser.ui

import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import dev.rustbrowser.BrowserApplication
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.BrowserSurfaceView
import dev.rustbrowser.ffi.Bookmark
import dev.rustbrowser.ffi.InternalPage
import dev.rustbrowser.ffi.LoadState
import dev.rustbrowser.ffi.ToolbarPosition
import kotlinx.coroutines.flow.collectLatest

/** What can cover the page. */
enum class Screen {
    TABS, BOOKMARKS, HISTORY, DOWNLOADS, SAVED_PAGES, SETTINGS, SEARCH_ENGINES, USER_CONTENT,
    PERFORMANCE, ADBLOCK, ABOUT, INSPECTOR, CRASH_REPORTS,
}

/** What opens over all of that. */
private enum class Overlay { MENU, SITE_INFO, EDIT_BOOKMARK, CLEAR_DATA }

@Composable
fun BrowserScreen(engine: BrowserEngine) {
    val state by engine.state.collectOnMainThread()
    val settings by engine.settings.collectOnMainThread()
    val failure by engine.failure.collectOnMainThread()
    val snackbar = remember { SnackbarHostState() }
    var page by remember { mutableStateOf<BrowserSurfaceView?>(null) }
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

    LaunchedEffect(engine) {
        // A new message replaces an older one, instead of waiting behind it.
        engine.messages.collectLatest { snackbar.showSnackbar(it) }
    }
    LaunchedEffect(engine) { engine.internalPages.collect { show(it.screen) } }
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

    val atBottom = settings?.toolbarPosition == ToolbarPosition.BOTTOM
    val toolbar = @Composable {
        val typed = draft
        when {
            typed != null -> AddressField(typed, { draft = it }, ::open, ::stopEditing)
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
    Box(Modifier.fillMaxSize()) {
        PrivateColors(tab?.private == true) {
            SystemBars(if (screen == null) MaterialTheme.colorScheme.surface else themeColor)
            // What a screen covers is not there for screen readers either.
            Surface(if (screen == null) Modifier.fillMaxSize() else Modifier.fillMaxSize().clearAndSetSemantics {}) {
                Column(Modifier.windowInsetsPadding(pageInsets())) {
                    if (!atBottom) {
                        toolbar()
                        LoadProgress(tab)
                    }
                    Box(Modifier.weight(1f).fillMaxWidth()) {
                        AndroidView(
                            factory = { BrowserSurfaceView(it, engine).also { view -> page = view } },
                            // Before Android 10, a SurfaceView makes everything transparent that
                            // it is not kept from, including the toolbar.
                            modifier = Modifier.fillMaxSize().clipToBounds(),
                        )
                        page?.let { PullIndicator(it, Modifier.align(Alignment.TopCenter)) }
                        when {
                            failure != null -> Notice(stringResource(R.string.engine_failed))
                            // The suggestions cover it.
                            tab?.home == true -> if (draft == null) StartPage(
                                engine, state,
                                onOpen = ::openAddress,
                                onSearch = { draft = Draft(TextFieldValue(), searchEngine = it) },
                                onShow = ::show,
                            )
                            tab?.state == LoadState.CRASHED -> Notice(stringResource(R.string.page_crashed)) {
                                Button(onClick = { engine.send { reload() } }) { Text(stringResource(R.string.reload)) }
                            }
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
                    if (atBottom) {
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
                onEditBookmark = { overlay = Overlay.EDIT_BOOKMARK },
                onClearData = { overlay = Overlay.CLEAR_DATA },
            ),
        )
        Overlay.SITE_INFO -> if (tab != null) SiteInfoSheet(engine, tab, onDismiss = close)
        Overlay.EDIT_BOOKMARK -> tab.shownUrl?.let { EditBookmark(engine, it, close) }
        Overlay.CLEAR_DATA -> ClearDataDialog(engine, close)
        null -> Unit
    }
    Prompts(engine)
    DownloadPermissions(engine)
    CrashNotice(engine, onView = { show(Screen.CRASH_REPORTS) })
}

private val InternalPage.screen
    get() = when (this) {
        InternalPage.PERFORMANCE -> Screen.PERFORMANCE
        InternalPage.ADBLOCK -> Screen.ADBLOCK
        InternalPage.VERSION -> Screen.ABOUT
        InternalPage.SETTINGS -> Screen.SETTINGS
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
        val reports = engine.query { crashReports() }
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

@Composable
private fun PullIndicator(page: BrowserSurfaceView, modifier: Modifier) {
    val pulled by page.pulled
    if (pulled > 0f) {
        Surface(
            modifier.offset(y = 48.dp * pulled).size(40.dp),
            shape = CircleShape,
            shadowElevation = 4.dp,
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
        ) {
            CircularProgressIndicator(progress = { pulled }, modifier = Modifier.padding(8.dp))
        }
    }
}

@Composable
private fun Notice(text: String, action: @Composable () -> Unit = {}) {
    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.padding(32.dp),
            verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(text, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)
            action()
        }
    }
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
