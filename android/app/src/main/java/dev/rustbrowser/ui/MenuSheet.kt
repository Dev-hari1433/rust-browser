package dev.rustbrowser.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ExitToApp
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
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
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.device.HomeScreen
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.TabInfo

/** A sheet that opens completely, so that everything in it is in reach at once. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BottomSheet(onDismiss: () -> Unit, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    ModalBottomSheet(onDismiss, Modifier.semantics { testTagsAsResourceId = true }, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) { content() }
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
        modifier = Modifier.toggleable(checked, enabled, Role.Switch, onValueChange = onChange),
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    )
}

@Composable
private fun IconItem(icon: Painter, text: String, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(text) },
        leadingContent = { Icon(icon, null) },
        modifier = Modifier.clickable(role = Role.Button, onClick = onClick),
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    )
}

/** What the menu opens besides whole screens. */
class MenuActions(
    val onShow: (Screen) -> Unit,
    val onFind: () -> Unit,
    val onDetails: () -> Unit,
    val onEditBookmark: () -> Unit,
    val onClearData: () -> Unit,
)

@Composable
fun MenuSheet(engine: BrowserEngine, tab: TabInfo?, onDismiss: () -> Unit, actions: MenuActions) {
    fun then(action: () -> Unit): () -> Unit = {
        onDismiss()
        action()
    }

    @Composable
    fun Item(icon: Painter, @StringRes label: Int, action: () -> Unit) = IconItem(icon, stringResource(label), then(action))

    @Composable
    fun Item(@DrawableRes icon: Int, @StringRes label: Int, action: () -> Unit) = Item(painterResource(icon), label, action)

    BottomSheet(onDismiss, Modifier.testTag(MENU)) {
        Item(R.drawable.ic_add, R.string.new_tab) { engine.send { newTab(false) } }
        Item(R.drawable.ic_private, R.string.new_private_tab) { engine.send { newTab(true) } }
        HorizontalDivider()
        Item(rememberVectorPainter(Icons.AutoMirrored.Filled.List), R.string.bookmarks) { actions.onShow(Screen.BOOKMARKS) }
        Item(R.drawable.ic_history, R.string.history) { actions.onShow(Screen.HISTORY) }
        Item(R.drawable.ic_download, R.string.downloads) { actions.onShow(Screen.DOWNLOADS) }
        Item(R.drawable.ic_save, R.string.saved_pages) { actions.onShow(Screen.SAVED_PAGES) }
        HorizontalDivider()
        val url = tab.shownUrl
        if (tab != null && url != null) PageItems(engine, tab, url, ::then, actions)
        Item(R.drawable.ic_burn, R.string.burn) { engine.send { burn(privateOnly = false) } }
        Item(rememberVectorPainter(Icons.Default.Delete), R.string.clear_browsing_data, actions.onClearData)
        Item(rememberVectorPainter(Icons.Default.Settings), R.string.settings) { actions.onShow(Screen.SETTINGS) }
    }
}

/** What can be done with the page. The start page has none of this. */
@Composable
private fun PageItems(engine: BrowserEngine, tab: TabInfo, url: String, then: (() -> Unit) -> () -> Unit, actions: MenuActions) {
    val context = LocalContext.current
    if (tab.bookmarked) {
        IconItem(painterResource(R.drawable.ic_star), stringResource(R.string.edit_bookmark), then(actions.onEditBookmark))
    } else {
        IconItem(
            painterResource(R.drawable.ic_star_outline), stringResource(R.string.add_bookmark),
            then { engine.change { addBookmark(url, tab.title?.ifBlank { null } ?: url, null, emptyList()) } },
        )
    }
    IconItem(rememberVectorPainter(Icons.Default.Search), stringResource(R.string.find_in_page), then(actions.onFind))
    SwitchItem(stringResource(R.string.reader_mode), tab.readerActive, { then { engine.send { toggleReader() } }() })
    SwitchItem(
        stringResource(R.string.desktop_site), tab.desktopMode,
        { enabled -> then { engine.send { setDesktopMode(enabled) } }() },
    )
    ZoomItem(engine, tab.zoomPercent.toInt())
    IconItem(
        rememberVectorPainter(Icons.Default.Share), stringResource(R.string.share_page),
        then { ExternalApps.share(context, url) },
    )
    // Both would remember a page that must leave no trace.
    if (!tab.private) {
        val noHomeScreen = stringResource(R.string.home_screen_refused)
        IconItem(
            rememberVectorPainter(Icons.Default.Home), stringResource(R.string.add_to_home_screen),
            then { if (!HomeScreen.pin(context, url, tab.title.orEmpty())) engine.showMessage(noHomeScreen) },
        )
        if (!tab.offline) {
            IconItem(
                painterResource(R.drawable.ic_save), stringResource(R.string.save_page),
                then { engine.send { savePage() } },
            )
        }
    }
    IconItem(
        rememberVectorPainter(Icons.AutoMirrored.Filled.ExitToApp), stringResource(R.string.open_in_other_app),
        then { ExternalApps.openPage(context, url) },
    )
    IconItem(rememberVectorPainter(Icons.Default.Info), stringResource(R.string.page_details), then(actions.onDetails))
    HorizontalDivider()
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
