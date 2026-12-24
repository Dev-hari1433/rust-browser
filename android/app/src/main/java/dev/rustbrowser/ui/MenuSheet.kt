package dev.rustbrowser.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.TabInfo

/** A sheet that opens completely, so that everything in it is in reach at once. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BottomSheet(onDismiss: () -> Unit, content: @Composable () -> Unit) {
    ModalBottomSheet(onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) { content() }
    }
}

@Composable
fun SheetItem(text: String, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(text) },
        modifier = Modifier.clickable(role = Role.Button, onClick = onClick),
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    )
}

@Composable
fun SwitchItem(
    text: String,
    checked: Boolean,
    onChange: (Boolean) -> Unit,
    enabled: Boolean = true,
    details: String? = null,
) {
    ListItem(
        headlineContent = { Text(text) },
        supportingContent = details?.let { { Text(it) } },
        trailingContent = { Switch(checked, onCheckedChange = null, enabled = enabled) },
        modifier = Modifier.toggleable(checked, enabled, Role.Switch, onChange),
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    )
}

@Composable
fun MenuSheet(
    engine: BrowserEngine,
    tab: TabInfo?,
    onDismiss: () -> Unit,
    onShow: (Screen) -> Unit,
    onFind: () -> Unit,
) {
    val context = LocalContext.current
    val url = tab?.url
    fun then(action: () -> Unit): () -> Unit = {
        onDismiss()
        action()
    }

    @Composable
    fun Item(@StringRes label: Int, action: () -> Unit) = SheetItem(stringResource(label), then(action))

    BottomSheet(onDismiss) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceEvenly) {
            ActionButton(
                Icons.AutoMirrored.Filled.ArrowBack, R.string.back,
                then { engine.send { goBack() } }, tab?.canGoBack == true,
            )
            ActionButton(
                Icons.AutoMirrored.Filled.ArrowForward, R.string.forward,
                then { engine.send { goForward() } }, tab?.canGoForward == true,
            )
            ActionButton(Icons.Default.Home, R.string.home, then { engine.send { goHome() } })
            val bookmarked = tab?.bookmarked == true
            IconButton(
                onClick = then {
                    if (url != null) engine.change {
                        val known = bookmarkOf(url)
                        if (known != null) deleteBookmark(known.id) else addBookmark(url, tab.title ?: url, null, emptyList())
                    }
                },
                enabled = url != null,
            ) {
                Icon(
                    painterResource(if (bookmarked) R.drawable.ic_star else R.drawable.ic_star_outline),
                    stringResource(if (bookmarked) R.string.remove_bookmark else R.string.add_bookmark),
                )
            }
            ActionButton(
                Icons.Default.Share, R.string.share,
                then { if (url != null) ExternalApps.share(context, url) }, url != null,
            )
        }
        HorizontalDivider()
        Item(R.string.new_tab) { engine.send { newTab(false) } }
        Item(R.string.new_private_tab) { engine.send { newTab(true) } }
        HorizontalDivider()
        Item(R.string.bookmarks) { onShow(Screen.BOOKMARKS) }
        Item(R.string.history) { onShow(Screen.HISTORY) }
        Item(R.string.downloads) { onShow(Screen.DOWNLOADS) }
        HorizontalDivider()
        if (url != null) {
            Item(R.string.find_in_page, onFind)
            SwitchItem(
                stringResource(R.string.reader_mode), tab.readerActive,
                { then { engine.send { toggleReader() } }() },
            )
            SwitchItem(
                stringResource(R.string.desktop_site), tab.desktopMode,
                { enabled -> then { engine.send { setDesktopMode(enabled) } }() },
            )
            ZoomItem(engine, tab.zoomPercent.toInt())
            HorizontalDivider()
        }
        Item(R.string.settings) { onShow(Screen.SETTINGS) }
    }
}

@Composable
private fun ZoomItem(engine: BrowserEngine, percent: Int) {
    ListItem(
        headlineContent = { Text(stringResource(R.string.zoom)) },
        trailingContent = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                val smaller = ZOOM_LEVELS.lastOrNull { it < percent }
                val larger = ZOOM_LEVELS.firstOrNull { it > percent }
                IconButton({ engine.send { setZoom(checkNotNull(smaller).toUInt()) } }, enabled = smaller != null) {
                    Icon(painterResource(R.drawable.ic_remove), stringResource(R.string.zoom_out))
                }
                TextButton({ engine.send { setZoom(100u) } }) { Text(stringResource(R.string.percent, percent)) }
                IconButton({ engine.send { setZoom(checkNotNull(larger).toUInt()) } }, enabled = larger != null) {
                    Icon(painterResource(R.drawable.ic_add), stringResource(R.string.zoom_in))
                }
            }
        },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    )
}

private val ZOOM_LEVELS = listOf(50, 67, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300)
