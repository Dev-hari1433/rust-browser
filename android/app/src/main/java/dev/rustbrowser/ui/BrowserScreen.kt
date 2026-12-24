package dev.rustbrowser.ui

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.BrowserSurfaceView
import dev.rustbrowser.ffi.LoadState
import dev.rustbrowser.ffi.TabInfo

const val ADDRESS_BAR = "address-bar"
const val PROGRESS = "progress"

@Composable
fun BrowserScreen(engine: BrowserEngine) {
    val state by engine.state.collectAsStateWithLifecycle()
    val failure by engine.failure.collectAsStateWithLifecycle()
    val snackbar = remember { SnackbarHostState() }
    var page by remember { mutableStateOf<BrowserSurfaceView?>(null) }
    val tab = state.activeTab

    LaunchedEffect(engine) {
        engine.messages.collect { snackbar.showSnackbar(it) }
    }
    // With nothing to go back to, the system default applies and leaves the app.
    BackHandler(enabled = tab?.canGoBack == true || state.tabCount > 1u) {
        if (tab?.canGoBack == true) engine.goBack() else engine.closeTab()
    }

    Surface(Modifier.fillMaxSize()) {
        Column(Modifier.safeDrawingPadding()) {
            Toolbar(tab, engine) { input ->
                // Give the focus to the page. Merely clearing it would hand it straight
                // back to the address bar before Android 9, and keep the keyboard open.
                page?.requestFocus()
                engine.open(input)
            }
            LoadProgress(tab)
            Box(Modifier.weight(1f).fillMaxWidth()) {
                AndroidView(
                    factory = { BrowserSurfaceView(it, engine).also { view -> page = view } },
                    // Before Android 10, a SurfaceView makes everything transparent that
                    // it is not kept from, including the toolbar.
                    modifier = Modifier.fillMaxSize().clipToBounds(),
                )
                if (failure != null) {
                    Notice(stringResource(R.string.engine_failed))
                } else if (tab?.state == LoadState.CRASHED) {
                    Notice(stringResource(R.string.page_crashed)) {
                        Button(onClick = engine::reload) { Text(stringResource(R.string.reload)) }
                    }
                }
                SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
            }
        }
    }
}

@Composable
private fun Toolbar(tab: TabInfo?, engine: BrowserEngine, onOpen: (String) -> Unit) {
    val loading = tab.isLoading
    Row(verticalAlignment = Alignment.CenterVertically) {
        ToolbarButton(R.drawable.ic_arrow_back, R.string.back, tab?.canGoBack == true, engine::goBack)
        ToolbarButton(R.drawable.ic_arrow_forward, R.string.forward, tab?.canGoForward == true, engine::goForward)
        AddressBar(tab?.url.orEmpty(), onOpen, Modifier.weight(1f))
        if (loading) {
            ToolbarButton(R.drawable.ic_stop, R.string.stop, true, engine::stop)
        } else {
            ToolbarButton(R.drawable.ic_reload, R.string.reload, tab?.url != null, engine::reload)
        }
    }
}

@Composable
private fun ToolbarButton(
    @DrawableRes icon: Int,
    @StringRes label: Int,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    IconButton(onClick = onClick, enabled = enabled) {
        Icon(painterResource(icon), contentDescription = stringResource(label))
    }
}

/** Shows [url], except while the user is typing something else. */
@Composable
private fun AddressBar(url: String, onSubmit: (String) -> Unit, modifier: Modifier = Modifier) {
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    var focused by remember { mutableStateOf(false) }
    var draft by remember { mutableStateOf(TextFieldValue()) }

    TextField(
        value = if (focused) draft else TextFieldValue(url),
        // Losing focus also reports a change, which must not start a new draft.
        onValueChange = { if (focused) draft = it },
        modifier = modifier
            .padding(vertical = 4.dp)
            .testTag(ADDRESS_BAR)
            .onFocusChanged {
                if (it.isFocused && !focused) {
                    draft = TextFieldValue(url, selection = TextRange(0, url.length))
                }
                focused = it.isFocused
            },
        placeholder = { Text(stringResource(R.string.address_hint), maxLines = 1) },
        singleLine = true,
        shape = CircleShape,
        colors = TextFieldDefaults.colors(
            focusedIndicatorColor = Color.Transparent,
            unfocusedIndicatorColor = Color.Transparent,
        ),
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            keyboardType = KeyboardType.Uri,
            imeAction = ImeAction.Go,
        ),
        keyboardActions = KeyboardActions(
            onGo = {
                val input = draft.text
                keyboard?.hide()
                if (input.isNotBlank()) onSubmit(input) else focus.clearFocus()
            },
        ),
    )
}

@Composable
private fun LoadProgress(tab: TabInfo?) {
    // The space stays reserved, so that the page does not jump.
    Box(Modifier.fillMaxWidth().height(3.dp)) {
        if (tab != null && tab.isLoading) {
            LinearProgressIndicator(
                progress = { tab.progress.toInt() / 100f },
                modifier = Modifier.fillMaxWidth().testTag(PROGRESS),
            )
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

private val TabInfo?.isLoading: Boolean
    get() = this?.state == LoadState.LOADING || this?.state == LoadState.INTERACTIVE
