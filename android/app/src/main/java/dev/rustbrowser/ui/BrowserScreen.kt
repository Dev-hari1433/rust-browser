package dev.rustbrowser.ui

import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.BrowserSurfaceView
import dev.rustbrowser.ffi.LoadState
import dev.rustbrowser.ffi.ToolbarPosition
import kotlinx.coroutines.flow.collectLatest

/** What covers the page, if anything. */
enum class Screen { PAGE, TABS, BOOKMARKS, HISTORY, DOWNLOADS, SETTINGS, STATUS }

private enum class Sheet { MENU, SITE_INFO }

@Composable
fun BrowserScreen(engine: BrowserEngine) {
    val state by engine.state.collectAsStateWithLifecycle()
    val settings by engine.settings.collectAsStateWithLifecycle()
    val failure by engine.failure.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    var page by remember { mutableStateOf<BrowserSurfaceView?>(null) }
    var screen by rememberSaveable { mutableStateOf(Screen.PAGE) }
    var sheet by remember { mutableStateOf<Sheet?>(null) }
    /** What is being typed into the address bar, if anything. */
    var address by remember { mutableStateOf<TextFieldValue?>(null) }
    /** Which kind of tabs the tab switcher shows. */
    var privateTabs by rememberSaveable { mutableStateOf(false) }
    var finding by remember { mutableStateOf(false) }
    val tab = state.activeTab

    LaunchedEffect(engine) { 
        // A new message replaces an older one, instead of waiting behind it.
        engine.messages.collectLatest { snackbar.showSnackbar(it) }
     }
    HidePrivateTabs(tab?.private == true || (screen == Screen.TABS && privateTabs))

    fun stopEditing() {
        // Give the focus to the page. Merely clearing it would hand it straight back to
        // the first field before Android 9, and keep the keyboard open.
        page?.requestFocus()
        address = null
    }
    fun openAddress(input: String) {
        stopEditing()
        screen = Screen.PAGE
        engine.send { this.open(input) }
    }
    fun stopFinding() {
        page?.requestFocus()
        finding = false
        engine.send { find("") }
    }
    // The search belongs to one page.
    LaunchedEffect(tab?.id, tab?.url) { if (finding) stopFinding() }

    // With nothing to go back to, the system default applies and leaves the app.
    BackHandler(enabled = tab?.canGoBack == true || state.tabs.size > 1) {
        engine.send { if (tab?.canGoBack == true) goBack() else closeTab() }
    }
    BackHandler(enabled = finding, onBack = ::stopFinding)
    BackHandler(enabled = address != null, onBack = ::stopEditing)

    val atBottom = settings?.toolbarPosition == ToolbarPosition.BOTTOM
    val toolbar = @Composable {
        val typed = address
        when {
            typed != null -> AddressField(typed, { address = it }, ::openAddress, ::stopEditing)
            finding -> FindBar(engine, state.find, ::stopFinding)
            else -> Toolbar(
                tab,
                state.tabs.count { it.private == (tab?.private ?: false) },
                engine,
                onEdit = { address = editable(tab?.url.orEmpty(), selectAll = true) },
                onSiteInfo = { sheet = Sheet.SITE_INFO },
                onTabs = {
                    engine.send { updateThumbnail() }
                    privateTabs = tab?.private == true
                    screen = Screen.TABS
                },
                onMenu = { sheet = Sheet.MENU },
            )
        }
    }

    Box(Modifier.fillMaxSize()) {
        Surface(Modifier.fillMaxSize()) {
            Column(Modifier.safeDrawingPadding()) {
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
                        tab?.state == LoadState.CRASHED -> Notice(stringResource(R.string.page_crashed)) {
                            Button(onClick = { engine.send { reload() } }) { Text(stringResource(R.string.reload)) }
                        }
                        tab != null && tab.url == null -> StartPage(engine, state, onOpen = ::openAddress)
                    }
                    address?.let { typed ->
                        Suggestions(
                            // The address of this page is no search for others.
                            if (typed.text == tab?.url) "" else typed.text,
                            engine,
                            nearBottom = atBottom,
                            onPick = { openAddress(it.url) },
                            onEdit = { address = editable(it.url, selectAll = false) },
                            onDismiss = ::stopEditing,
                        )
                    }
                    // Inside the page, so that it never covers the toolbar.
                    if (screen == Screen.PAGE) SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
                }
                if (atBottom) {
                    LoadProgress(tab)
                    toolbar()
                }
            }
        }

        val back = { screen = Screen.PAGE }
        if (screen != Screen.PAGE) {
            BackHandler { screen = if (screen == Screen.STATUS) Screen.SETTINGS else Screen.PAGE }
        }
        when (screen) {
            Screen.PAGE -> Unit
            Screen.TABS -> TabsScreen(engine, state, privateTabs, { privateTabs = it }, back)
            Screen.BOOKMARKS -> BookmarksScreen(engine, back, ::openAddress)
            Screen.HISTORY -> HistoryScreen(engine, back, ::openAddress)
            Screen.DOWNLOADS -> DownloadsScreen(engine, back)
            Screen.SETTINGS -> SettingsScreen(engine, back, onStatus = { screen = Screen.STATUS })
            Screen.STATUS -> StatusScreen(engine, state, onBack = { screen = Screen.SETTINGS })
        }
        if (screen != Screen.PAGE) {
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).safeDrawingPadding())
        }
    }

    when (sheet) {
        Sheet.MENU -> MenuSheet(
            engine,
            tab,
            onDismiss = { sheet = null },
            onShow = { screen = it },
            onFind = { finding = true },
        )
        Sheet.SITE_INFO -> if (tab != null) SiteInfoSheet(engine, tab, onDismiss = { sheet = null })
        null -> Unit
    }
    Prompts(engine)
    DownloadPermissions(engine)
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
