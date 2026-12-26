package dev.rustbrowser.ui

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.pm.ActivityInfo
import android.content.res.Resources
import android.graphics.Bitmap
import android.os.Build
import android.view.View
import android.view.WindowManager
import android.view.accessibility.AccessibilityManager
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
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
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.LocalViewConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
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
import dev.rustbrowser.device.Wallpaper
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Engine
import dev.rustbrowser.engine.MediaAction
import dev.rustbrowser.engine.MediaCommand
import dev.rustbrowser.engine.Message
import dev.rustbrowser.engine.PageTouches
import dev.rustbrowser.engine.PageView
import dev.rustbrowser.engine.PermissionRequest
import dev.rustbrowser.ffi.Bookmark
import dev.rustbrowser.ffi.InternalPage
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.TabInfo
import dev.rustbrowser.ffi.ToolbarPosition
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

/** What can cover the page. */
enum class Screen {
    TABS, BOOKMARKS, HISTORY, DOWNLOADS, SAVED_PAGES, SETTINGS, SEARCH_ENGINES, USER_CONTENT,
    PERFORMANCE, NETWORK, ADBLOCK, ABOUT, INSPECTOR, CRASH_REPORTS, MENU_ENTRIES, RECENT_TABS,
}

/** What opens over all of that. */
private enum class Overlay { MENU, SITE_INFO, SHIELDS, CUSTOMIZE, PAGE_DETAILS, EDIT_BOOKMARK, CLEAR_DATA, SHRED_SITE, SCANNER, GROUP, CHOOSE_GROUP }

@Composable
fun BrowserScreen(
    engine: BrowserEngine,
    /** Whether the app is only the small window of a video. */
    smallWindow: StateFlow<Boolean>,
    /** A screen to show, set from outside of the app. */
    wanted: MutableStateFlow<Screen?>,
    /** Leaves the app for the small window, and returns whether there is something to show in it. */
    openSmallWindow: () -> Boolean,
) {
    val small by smallWindow.collectOnMainThread()
    val state by engine.state.collectOnMainThread()
    val settings by engine.settings.collectOnMainThread()
    val failure by engine.failure.collectOnMainThread()
    val pages by engine.engine.collectOnMainThread()
    val fullScreen by engine.fullScreen.collectOnMainThread()
    val context = LocalContext.current
    val resources = LocalResources.current
    val app = context.applicationContext as BrowserApplication
    val wallpaper by app.wallpaper.picture.collectOnMainThread()
    val scope = rememberCoroutineScope()
    val snackbar = remember { SnackbarHostState() }
    var page by remember { mutableStateOf<View?>(null) }
    /** The latest one is on top, and going back leads to the one before. */
    var screens by rememberSaveable { mutableStateOf(ArrayList<Screen>()) }
    var overlay by remember { mutableStateOf<Overlay?>(null) }
    /** What is being typed into the address bar, if anything. */
    var draft by remember { mutableStateOf<Draft?>(null) }
    /** Which kind of tabs the tab switcher shows. */
    var tabKind by rememberSaveable { mutableStateOf(TabKind.NORMAL) }
    var finding by remember { mutableStateOf(false) }
    val tab = state.activeTab
    val screen = screens.lastOrNull()

    fun show(next: Screen) {
        screens = ArrayList(screens - next + next)
    }
    val back = { screens = ArrayList(screens.dropLast(1)) }
    val toPage = { screens = ArrayList() }
    /** Going back leads to the same place in a list. A screen that was left begins at its top again. */
    val places = rememberSaveableStateHolder()
    LaunchedEffect(screens) { (Screen.entries - screens.toSet()).forEach(places::removeState) }

    LaunchedEffect(engine, resources) {
        // A new message replaces an older one, instead of waiting behind it.
        engine.messages.collectLatest { snackbar.showSnackbar(it.text(resources)) }
    }
    LaunchedEffect(app) { app.wallpaper.load() }
    LaunchedEffect(engine) { engine.internalPages.collect { show(it.screen) } }
    LaunchedEffect(wanted) {
        wanted.collect {
            if (it != null) show(it)
            wanted.value = null
        }
    }
    failure?.let { reason ->
        FailureScreen(reason) { scope.launch { copyFailure(context, engine, reason) } }
        return
    }
    val showsPrivate = tab?.private == true || (screen == Screen.TABS && tabKind == TabKind.PRIVATE)
    HidePrivateTabs(showsPrivate && settings?.privateScreenshotsBlocked != false)
    val lock = rememberPrivateLock(engine, enabled = settings?.lockPrivateTabs == true, hasPrivateTabs = state.tabs.any { it.private })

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
    BackHandler { if (!openSmallWindow()) activity?.moveTaskToBack(true) }
    BackHandler(enabled = tab.canLeavePage) { engine.send { goBack() } }
    BackHandler(enabled = tab?.readerActive == true && !tab.home) { engine.send { toggleReader() } }
    BackHandler(enabled = finding, onBack = ::stopFinding)
    BackHandler(enabled = draft != null, onBack = ::stopEditing)
    // One step back is enough to be done with typing, whatever the keyboard makes of it.
    val isFree = overlay == null && screen == null
    BackBeforeKeyboard(activity, enabled = finding && isFree, onBack = ::stopFinding)
    BackBeforeKeyboard(activity, enabled = draft != null && isFree, onBack = ::stopEditing)
    BackHandler(enabled = fullScreen, onBack = engine::exitFullScreen)
    FullScreen(engine, activity, fullScreen || small, small)
    // The window is only for the video.
    LaunchedEffect(small) {
        if (small) {
            toPage()
            overlay = null
            draft = null
        }
    }

    // They tell of the page as well.
    LaunchedEffect(lock.closed) { if (lock.closed) overlay = null }
    ReaderOffer(engine, tab, snackbar, enabled = settings?.offerReader == true && screen == null)
    val gestures = rememberPageGestures()
    gestures.canPull = settings?.pullToRefresh != false
    BarsFollow(gestures, tab, engine, canHide = settings?.hideToolbar != false && screen == null && draft == null && !finding)
    val choices = remember(settings) { BarChoices(settings) }
    val listen = rememberVoiceSearch(engine) { openAddress(it) }
    fun bookmark() {
        val url = tab.shownUrl ?: return
        if (tab?.bookmarked == true) {
            overlay = Overlay.EDIT_BOOKMARK
        } else {
            engine.change { addBookmark(url, tab?.title?.ifBlank { null } ?: url, null, emptyList()) }
        }
    }
    fun exit() {
        engine.control(MediaCommand.Do(MediaAction.PAUSE))
        scope.launch {
            // Only once everything is saved, and gone that has to be.
            engine.ask(Unit) { exit() }
            activity?.finishAndRemoveTask()
        }
    }
    val actions = ToolbarActions(
        onEdit = { draft = Draft(editable(tab.shownUrl.orEmpty(), selectAll = true)) },
        onSearch = { draft = Draft(TextFieldValue()) },
        onSiteInfo = { overlay = Overlay.SITE_INFO },
        onShields = { overlay = Overlay.SHIELDS },
        onTabs = {
            engine.send { updateThumbnail() }
            tabKind = if (tab?.private == true) TabKind.PRIVATE else TabKind.NORMAL
            show(Screen.TABS)
        },
        onBookmarks = { show(Screen.BOOKMARKS) },
        onBookmark = ::bookmark,
        onVoice = listen,
        onCustomizeHome = { overlay = Overlay.CUSTOMIZE },
        onMenu = { overlay = Overlay.MENU },
    )
    val siblings = remember(state.tabs, tab?.private) { state.tabs.filter { it.private == (tab?.private == true) } }
    val group = remember(state.tabs, state.groups, tab?.id, settings?.tabGroups) {
        val id = state.tabs.find { it.id == tab?.id }?.group
        state.groups.find { it.id == id }?.takeIf { settings?.tabGroups != false }
    }
    val addressRow = @Composable { wide: Boolean ->
        val typed = draft
        when {
            typed != null -> AddressField(
                typed, engine, settings, private = tab?.private == true,
                onChange = { draft = it },
                // Not `typed`: Go can come before the last letters are drawn.
                onGo = { draft?.takeIf { it.text.text.isNotBlank() }?.let(::open) ?: stopEditing() },
                onCancel = ::stopEditing,
                onVoice = listen,
                onScan = { overlay = Overlay.SCANNER },
            )
            finding -> FindBar(engine, state.find, ::stopFinding)
            else -> AddressBar(tab, siblings, engine, choices, wide, actions)
        }
    }

    val themeColor = MaterialTheme.colorScheme.surface
    // The names are how tests of the finished app find things.
    Box(Modifier.fillMaxSize().semantics { testTagsAsResourceId = true }) {
        PrivateColors(tab?.private == true) {
            SystemBars(if (screen == null) MaterialTheme.colorScheme.surface else themeColor)
            // What a screen covers is not there for screen readers either.
            Surface(if (screen == null && !(showsPrivate && lock.closed)) Modifier.fillMaxSize() else Modifier.fillMaxSize().clearAndSetSemantics {}) {
                BarsAroundPage(
                    gestures,
                    // There is no space for bars, even if the page has left the full screen.
                    fullScreen = fullScreen || small,
                    atBottom = settings?.toolbarPosition == ToolbarPosition.BOTTOM,
                    canHide = settings?.hideToolbar != false,
                    // While typing, the keyboard takes the place of the buttons.
                    typing = draft != null || finding,
                    hasButtonBar = choices.bottomBar,
                    tab = tab,
                    background = {
                        if (tab?.home == true) StartBackground(tab, settings, wallpaper, dimmed = draft != null)
                    },
                    address = addressRow,
                    strip = if (group == null || tab == null) null else ({
                        GroupStrip(engine, tab.id, group, siblings.filter { it.group == group.id }) { overlay = Overlay.GROUP }
                    }),
                    buttons = { ButtonBar(tab, siblings.size, engine, choices, actions) },
                    notice = {
                        val status = tab?.takeUnless { it.home || fullScreen }?.httpError
                        if (tab != null && status != null) {
                            HttpNotice(tab, status.toInt()) { overlay = Overlay.PAGE_DETAILS }
                        }
                    },
                    page = { modifier, behind ->
                        // Stays while something covers it, because a new surface takes time.
                        pages?.let {
                            EngineView(it, engine, modifier.keepSize(typing = draft != null), gestures, behind) { view -> page = view }
                        }
                    },
                ) {
                    val error = tab?.error
                    when {
                        // The suggestions cover it.
                        tab?.home == true -> if (draft == null) StartPage(
                            engine, state, settings,
                            onOpen = ::openAddress,
                            onCustomize = { overlay = Overlay.CUSTOMIZE },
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
                            nearBottom = settings?.toolbarPosition == ToolbarPosition.BOTTOM,
                            onChange = { draft = it },
                            onSubmit = ::open,
                            onDismiss = ::stopEditing,
                        )
                    }
                    // Between the bars, so that it never covers them, nor what is there to
                    // choose from while typing.
                    if (screen == null && draft == null && !small) SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
                }
            }
        }

        if (screen != null) BackHandler(onBack = back)
        if (screen != null) places.SaveableStateProvider(screen) {
            when (screen) {
                Screen.TABS -> TabsScreen(
                    engine, state, settings, tabKind,
                    locked = showsPrivate && lock.closed,
                    onKind = { tabKind = it },
                    onClearData = { overlay = Overlay.CLEAR_DATA },
                    onShow = ::show,
                    onBack = back,
                )
                Screen.BOOKMARKS -> BookmarksScreen(engine, back, ::openAddress)
                Screen.HISTORY -> HistoryScreen(engine, back, ::openAddress)
                Screen.DOWNLOADS -> DownloadsScreen(engine, back)
                Screen.SAVED_PAGES -> SavedPagesScreen(engine, back, onOpened = toPage)
                Screen.SETTINGS -> SettingsScreen(engine, app.wallpaper, back, ::show, onClearData = { overlay = Overlay.CLEAR_DATA })
                Screen.SEARCH_ENGINES -> SearchEnginesScreen(engine, back)
                Screen.USER_CONTENT -> UserContentScreen(engine, back)
                Screen.PERFORMANCE -> PerformanceScreen(engine, state, back)
                Screen.NETWORK -> NetworkScreen(engine, tab, back)
                Screen.ADBLOCK -> AdblockScreen(engine, state, back)
                Screen.ABOUT -> AboutScreen(engine, back, ::show)
                Screen.INSPECTOR -> InspectorScreen(engine, back)
                Screen.CRASH_REPORTS -> CrashReportsScreen(engine, back)
                Screen.MENU_ENTRIES -> MenuEntriesScreen(engine, back)
                Screen.RECENT_TABS -> RecentTabsScreen(engine, back, onOpened = toPage)
            }
        }
        if (showsPrivate && lock.closed) {
            // The page behind it neither shows nor says anything, and gets no touches.
            LockedTabs(lock) {
                tabKind = TabKind.NORMAL
                toPage()
                val normal = state.tabs.lastOrNull { !it.private }
                engine.send { if (normal != null) activateTab(normal.id) else newTab(false) }
            }
        }
        if (screen != null) {
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).safeDrawingPadding())
        }
    }

    val close = { overlay = null }
    /** The tab that is to go into another group. */
    var groupedTab by remember { mutableStateOf<ULong?>(null) }
    val groupActions = remember(engine) {
        TileActions(
            onOpen = {
                engine.send { activateTab(it.id) }
                overlay = null
            },
            onClose = { engine.send { closeTabById(it.id) } },
            onOpenGroup = {},
            onCloseGroup = { engine.send { closeGroup(it.id) } },
            onChooseGroup = {
                groupedTab = it.id
                overlay = Overlay.CHOOSE_GROUP
            },
            onLeaveGroup = { engine.send { leaveGroup(it.id) } },
        )
    }
    // They belong to the page, and look like it.
    PrivateColors(showsPrivate) {
        when (overlay) {
            Overlay.MENU -> MenuSheet(
                engine, tab, settings, close,
                MenuActions(
                    onShow = ::show,
                    onFind = { finding = true },
                    onSiteInfo = { overlay = Overlay.SITE_INFO },
                    onDetails = { overlay = Overlay.PAGE_DETAILS },
                    onBookmark = ::bookmark,
                    onShred = { overlay = Overlay.SHRED_SITE },
                    onClearData = { overlay = Overlay.CLEAR_DATA },
                    onExit = ::exit,
                ),
            )
            Overlay.SITE_INFO -> if (tab != null) SiteInfoSheet(engine, tab, close) { overlay = Overlay.SHIELDS }
            Overlay.SHIELDS -> if (tab != null) ShieldsSheet(engine, tab, close)
            Overlay.CUSTOMIZE -> settings?.let { StartPageChoices(engine, it, app.wallpaper, wallpaper, close) }
            Overlay.PAGE_DETAILS -> DetailsDialog(engine, tab, close)
            Overlay.EDIT_BOOKMARK -> tab.shownUrl?.let { EditBookmark(engine, it, close) }
            Overlay.CLEAR_DATA -> ClearDataDialog(engine, close)
            Overlay.SHRED_SITE -> tab.shownUrl?.let { url ->
                ConfirmDialog(stringResource(R.string.shred_site_question, shortAddress(url)), R.string.shred, close) {
                    engine.send { clearSiteData() }
                }
            }
            Overlay.GROUP -> if (group != null) CompositionLocalProvider(LocalPictures provides remember { Pictures(engine) }) {
                GroupSheet(engine, state, group, groupActions, onNewTab = {}, onDismiss = close)
            }
            Overlay.CHOOSE_GROUP -> state.tabs.find { it.id == groupedTab }?.let { chosen ->
                ChooseGroupSheet(engine, state, chosen, close)
            }
            Overlay.SCANNER -> Scanner(engine, close) { code ->
                overlay = null
                openAddress(code)
            }
            null -> Unit
        }
        Prompts(engine)
    }
    DownloadPermissions(engine)
    MediaPermission(engine)
    PagePermissions(engine)
    CrashNotice(engine, onView = { show(Screen.CRASH_REPORTS) })
}

/** The sheet behind the start page's own button. Android's picture picker needs no permission. */
@Composable
private fun StartPageChoices(engine: BrowserEngine, settings: Settings, wallpaper: Wallpaper, picture: Bitmap?, onDismiss: () -> Unit) {
    val (pick, remove) = rememberPicturePicker(engine, wallpaper)
    CustomizeSheet(settings, picture, { edit -> engine.change { updateSettings(settings().edit()) } }, pick, remove, onDismiss)
}

/** Chooses the user's own background, and removes it. */
@Composable
fun rememberPicturePicker(engine: BrowserEngine, wallpaper: Wallpaper): Pair<() -> Unit, () -> Unit> {
    val scope = rememberCoroutineScope()
    fun use(name: String) = engine.change { updateSettings(settings().copy(wallpaper = name)) }
    val picker = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri ->
        if (uri != null) scope.launch {
            if (wallpaper.choose(uri)) use(Scenery.OWN) else engine.show(Message.Resource(R.string.file_unreadable))
        }
    }
    return remember(picker, wallpaper) {
        Pair(
            {
                try {
                    picker.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
                } catch (_: ActivityNotFoundException) {
                    engine.show(Message.Resource(R.string.no_file_picker))
                }
            },
            {
                scope.launch { wallpaper.remove() }
                use(Scenery.RANDOM)
            },
        )
    }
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

/** Asks once for every site, and not again before the next start of the app. */
@Composable
private fun ReaderOffer(engine: BrowserEngine, tab: TabInfo?, snackbar: SnackbarHostState, enabled: Boolean) {
    val asked = remember { mutableSetOf<String>() }
    val shown by rememberUpdatedState(tab)
    val text = stringResource(R.string.reader_offer)
    val yes = stringResource(R.string.reader_open)
    LaunchedEffect(engine, enabled) {
        if (enabled) engine.articles.collectLatest { article ->
            val page = shown?.takeIf { it.id == article.tab && it.url == article.url && !it.readerActive } ?: return@collectLatest
            if (!asked.add(page.host)) return@collectLatest
            val answer = snackbar.showSnackbar(text, yes, withDismissAction = true, duration = SnackbarDuration.Short)
            if (answer == SnackbarResult.ActionPerformed && shown?.id == article.tab) engine.send { toggleReader() }
        }
    }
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

/**
 * Lays out the page and the bars. The page is as high as it is without them and lies behind them,
 * so that hiding them only moves it: a page that changed its size with every pixel would jump.
 */
@Composable
private fun BarsAroundPage(
    gestures: PageGestures,
    fullScreen: Boolean,
    atBottom: Boolean,
    canHide: Boolean,
    typing: Boolean,
    /** Whether the user wants the row of buttons. */
    hasButtonBar: Boolean,
    tab: TabInfo?,
    /** Between the page and the bars, and as large as the window. */
    background: @Composable () -> Unit,
    address: @Composable (wide: Boolean) -> Unit,
    /** The other tabs of the group, if the page is in one. */
    strip: (@Composable () -> Unit)?,
    buttons: @Composable () -> Unit,
    notice: @Composable () -> Unit,
    page: @Composable (Modifier, behind: Boolean) -> Unit,
    content: @Composable BoxScope.() -> Unit,
) = Box(Modifier.fillMaxSize()) {
    val bars = gestures.bars
    val density = LocalDensity.current
    val free = (if (fullScreen) Modifier else Modifier.windowInsetsPadding(pageInsets())).fillMaxSize()
    var noticeHeight by remember { mutableIntStateOf(0) }

    /** Tells the page how much of it the bars cover, and returns how they are to be laid out. */
    @Composable
    fun plan(width: Dp): BarPlan {
        val wide = isWide(width)
        // What is typed into a page needs the space more than the buttons do.
        val keyboard = isKeyboardComing()
        val hasButtons = hasButtonBar && !wide && !fullScreen && !typing && !keyboard
        with(density) {
            val row = if (fullScreen) 0 else ADDRESS_ROW.roundToPx()
            bars.top = if (fullScreen) 0 else noticeHeight + if (atBottom) 0 else row
            // Typing an address leaves the page as it is, which comes back soon.
            val lower = if (!hasButtonBar || wide || fullScreen || keyboard && !typing) 0 else BUTTON_ROW.roundToPx()
            val group = if (strip == null || fullScreen || keyboard && !typing) 0 else GROUP_ROW.roundToPx()
            bars.bottom = lower + group + if (atBottom) row else 0
        }
        return BarPlan(wide, hasButtons, hasStrip = strip != null && !fullScreen && !typing && !keyboard)
    }
    // Before Android 10, a SurfaceView makes everything transparent that it is not kept from.
    BoxWithConstraints(free.clipToBounds()) {
        plan(maxWidth)
        page(Modifier.pageBetween(bars, canHide && !fullScreen), canHide && !fullScreen)
        GestureSigns(gestures, Modifier.padding(top = with(density) { bars.top.toDp() }))
    }
    background()
    // Nothing of a hidden bar may be left where the phone has its own bars.
    BoxWithConstraints(free.clipToBounds()) {
        val (wide, hasButtons, hasStrip) = plan(maxWidth)
        var lowerEdge = 0.dp
        if (hasButtons) lowerEdge += BUTTON_ROW
        if (hasStrip) lowerEdge += GROUP_ROW
        if (atBottom && !fullScreen) lowerEdge += ADDRESS_ROW
        Box(Modifier.fillMaxSize().padding(top = with(density) { bars.top.toDp() }, bottom = lowerEdge), content = content)
        if (fullScreen) return@BoxWithConstraints
        val home = tab?.home == true
        val line = if (home) Color.Transparent else MaterialTheme.colorScheme.outlineVariant
        Column(Modifier.align(Alignment.TopCenter).offset { IntOffset(0, -bars.hiddenTop) }) {
            if (!atBottom) {
                Bar(home) { address(wide) }
                Box {
                    HorizontalDivider(color = line)
                    LoadProgress(tab)
                }
            }
            Box(Modifier.onSizeChanged { noticeHeight = it.height }) { notice() }
        }
        Column(Modifier.align(Alignment.BottomCenter).offset { IntOffset(0, bars.hiddenBottom) }) {
            if (!atBottom && !hasButtons && !hasStrip) return@Column
            Box {
                HorizontalDivider(color = line)
                if (atBottom) LoadProgress(tab)
            }
            Bar(home) {
                Column {
                    if (hasStrip) strip?.invoke()
                    if (atBottom) address(wide)
                    if (hasButtons) buttons()
                }
            }
        }
    }
}

private data class BarPlan(val wide: Boolean, val hasButtons: Boolean, val hasStrip: Boolean)

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun isKeyboardComing() = WindowInsets.imeAnimationTarget.getBottom(LocalDensity.current) > 0

/** Takes the touches that would otherwise reach the page behind it. */
@Composable
private fun Bar(home: Boolean, content: @Composable () -> Unit) = Surface(
    Modifier.fillMaxWidth().pointerInput(Unit) {},
    // The landscape of the start page goes on behind it.
    color = if (home) Color.Transparent else MaterialTheme.colorScheme.surface,
    contentColor = MaterialTheme.colorScheme.onSurface,
    content = content,
)

/** Puts the page below the top bar, and tells it how much of it the bars cover. */
private fun Modifier.pageBetween(bars: Bars, canHide: Boolean) = layout { measurable, room ->
    val height = if (canHide) room.maxHeight else room.maxHeight - bars.top - bars.bottom
    val page = measurable.measure(Constraints.fixed(room.maxWidth, height.coerceAtLeast(0)))
    layout(room.maxWidth, room.maxHeight) { page.place(0, if (canHide) 0 else bars.top) }
}

/** Brings the bars back whenever there is something new to see, and says what gestures can do. */
@Composable
private fun BarsFollow(gestures: PageGestures, tab: TabInfo?, engine: BrowserEngine, canHide: Boolean) {
    val context = LocalContext.current
    // Whoever cannot see the page scroll would not find the bars again.
    val explores = remember { context.getSystemService(AccessibilityManager::class.java)?.isTouchExplorationEnabled == true }
    val hasPage = tab != null && !tab.home && tab.error == null
    SideEffect {
        gestures.canHide = canHide && hasPage && !explores
        gestures.canGoBack = hasPage && tab.canGoBack
        gestures.canGoForward = hasPage && tab.canGoForward
        gestures.onReload = { engine.send { reload() } }
        gestures.onGo = { back -> engine.send { if (back) goBack() else goForward() } }
    }
    LaunchedEffect(tab?.id, tab?.url, tab?.loading, hasPage, canHide) { gestures.bars.show() }
}

/** Where the engine draws the page of the active tab. */
@Composable
private fun EngineView(
    pages: Engine,
    engine: BrowserEngine,
    modifier: Modifier,
    gestures: PageGestures,
    /** Whether the bars lie over the page, and not next to it. */
    behind: Boolean,
    onView: (View?) -> Unit,
) {
    var shown by remember { mutableStateOf<PageView?>(null) }
    val slop = LocalViewConfiguration.current.touchSlop
    val edge = with(LocalDensity.current) { EDGE.toPx() }
    LaunchedEffect(shown, gestures) { shown?.touches = PageTouches(slop, edge, gestures) }
    AndroidView(
        factory = { context ->
            engine.createView(context, pages).also {
                onView(it)
                shown = it as? PageView
            }
        },
        modifier = modifier.fillMaxSize().layout { measurable, room ->
            val page = measurable.measure(room)
            layout(page.width, page.height) {
                page.place(0, 0)
                // In the same step as the bars, or a gap would open between them and the page.
                val bars = gestures.bars
                if (behind) shown?.placeBars(bars.top - bars.hiddenTop, bars.hiddenTop + bars.hiddenBottom, bars.top + bars.bottom)
                else shown?.placeBars(0, 0, 0)
            }
        },
        onRelease = {
            onView(null)
            shown = null
            pages.releaseView(it)
        },
    )
}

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
private fun FullScreen(engine: BrowserEngine, activity: Activity?, on: Boolean, small: Boolean) {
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
    LaunchedEffect(activity, wanted, video, small) {
        // The small window has no way up. Asking for one there would turn the phone behind it,
        // and a video that has not said its size yet would turn it twice.
        if (!small) activity.requestedOrientation = VideoWindow.orientation(wanted, video)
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

/** Where turning the page starts. */
private val EDGE = 28.dp

/**
 * The keyboard asks for the step back before the app, and closes. With a real keyboard connected,
 * only a small bar of it is there, which takes every step back and stays.
 */
@Composable
private fun BackBeforeKeyboard(activity: Activity?, enabled: Boolean, onBack: () -> Unit) {
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || activity == null || !enabled) return
    val action by rememberUpdatedState(onBack)
    DisposableEffect(activity) {
        val callback = OnBackInvokedCallback { action() }
        activity.onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_OVERLAY, callback)
        onDispose { activity.onBackInvokedDispatcher.unregisterOnBackInvokedCallback(callback) }
    }
}
