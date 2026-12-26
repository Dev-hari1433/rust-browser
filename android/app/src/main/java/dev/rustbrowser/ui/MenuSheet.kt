package dev.rustbrowser.ui

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ExitToApp
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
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
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.device.HomeScreen
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.TabInfo

/** A sheet that opens completely, so that everything in it is in reach at once. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BottomSheet(onDismiss: () -> Unit, modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    ModalBottomSheet(
        onDismiss,
        Modifier.semantics { testTagsAsResourceId = true },
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        Column(modifier.verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) { content() }
    }
}

@Composable
fun SheetTitle(text: String) = Text(
    text, Modifier.padding(horizontal = 16.dp).padding(bottom = 8.dp), style = MaterialTheme.typography.titleLarge,
)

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
    icon: Painter? = null,
) {
    ListItem(
        leadingContent = icon?.let { { Icon(it, null) } },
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
@Immutable
class MenuActions(
    val onShow: (Screen) -> Unit,
    val onFind: () -> Unit,
    val onDetails: () -> Unit,
    val onEditBookmark: () -> Unit,
    val onClearData: () -> Unit,
)

@Composable
fun MenuSheet(engine: BrowserEngine, tab: TabInfo?, settings: Settings?, onDismiss: () -> Unit, actions: MenuActions) {
    fun then(action: () -> Unit): () -> Unit = {
        onDismiss()
        action()
    }

    @Composable
    fun Item(icon: Painter, @StringRes label: Int, action: () -> Unit) = IconItem(icon, stringResource(label), then(action))

    @Composable
    fun Item(@DrawableRes icon: Int, @StringRes label: Int, action: () -> Unit) = Item(painterResource(icon), label, action)

    BottomSheet(onDismiss, Modifier.testTag(MENU)) {
        val url = tab.shownUrl
        QuickStrip(engine, tab, url, ::then, actions)
        Spacer(Modifier.height(8.dp))
        Item(rememberVectorPainter(Icons.Default.Home), R.string.home) { engine.send { goHome() } }
        Item(R.drawable.ic_history, R.string.history) { actions.onShow(Screen.HISTORY) }
        Item(R.drawable.ic_star, R.string.bookmarks) { actions.onShow(Screen.BOOKMARKS) }
        Item(R.drawable.ic_save, R.string.saved_pages) { actions.onShow(Screen.SAVED_PAGES) }
        if (tab != null && url != null) PageItems(engine, tab, url, ::then, actions)
        MenuDivider()
        if (settings != null) {
            SwitchItem(
                stringResource(R.string.force_dark), settings.forceDark,
                { on -> then { engine.change { updateSettings(settings().copy(forceDark = on)) } }() },
                icon = painterResource(R.drawable.ic_dark),
            )
        }
        if (tab != null && url != null) {
            Item(R.drawable.ic_shred, R.string.shred_site) { engine.send { clearSiteData() } }
        }
        Item(R.drawable.ic_burn, R.string.burn) { engine.send { burn(privateOnly = false) } }
        Item(rememberVectorPainter(Icons.Default.Delete), R.string.clear_browsing_data, actions.onClearData)
        Item(rememberVectorPainter(Icons.Default.Settings), R.string.settings) { actions.onShow(Screen.SETTINGS) }
    }
}

@Composable
private fun MenuDivider() = HorizontalDivider(Modifier.padding(horizontal = 16.dp, vertical = 8.dp))

/** What is needed most, side by side and next to the thumb. */
@Composable
private fun QuickStrip(engine: BrowserEngine, tab: TabInfo?, url: String?, then: (() -> Unit) -> () -> Unit, actions: MenuActions) {
    val context = LocalContext.current
    Row(Modifier.fillMaxWidth().padding(horizontal = 8.dp).height(IntrinsicSize.Min)) {
        val space = Modifier.weight(1f).fillMaxHeight()
        QuickItem(space, painterResource(R.drawable.ic_add), R.string.new_tab, onClick = then { engine.send { newTab(false) } })
        QuickItem(space, painterResource(R.drawable.ic_private), R.string.new_private_tab, onClick = then { engine.send { newTab(true) } })
        if (tab?.bookmarked == true && url != null) {
            QuickItem(space, painterResource(R.drawable.ic_star), R.string.edit_bookmark, isOn = true, onClick = then(actions.onEditBookmark))
        } else {
            QuickItem(
                space, painterResource(R.drawable.ic_star_outline), R.string.add_bookmark, enabled = url != null,
                onClick = then {
                    if (tab != null && url != null) {
                        engine.change { addBookmark(url, tab.title?.ifBlank { null } ?: url, null, emptyList()) }
                    }
                },
            )
        }
        QuickItem(space, painterResource(R.drawable.ic_download), R.string.downloads, onClick = then { actions.onShow(Screen.DOWNLOADS) })
        QuickItem(
            space, rememberVectorPainter(Icons.Default.Share), R.string.share_page, enabled = url != null,
            onClick = then { if (url != null) ExternalApps.share(context, url) },
        )
        QuickItem(
            space, rememberVectorPainter(Icons.Default.Refresh), R.string.reload_page, enabled = url != null,
            onClick = then { engine.send { reload() } },
        )
    }
}

@Composable
private fun QuickItem(
    modifier: Modifier,
    icon: Painter,
    @StringRes label: Int,
    enabled: Boolean = true,
    isOn: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Column(
        modifier.clip(MaterialTheme.shapes.medium).clickable(enabled, role = Role.Button, onClick = onClick)
            .alpha(if (enabled) 1f else 0.38f).padding(vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Surface(
            Modifier.size(44.dp), shape = CircleShape,
            color = if (isOn) colors.primaryContainer else colors.surfaceContainerHighest,
            contentColor = if (isOn) colors.primary else colors.onSurface,
        ) {
            Box(contentAlignment = Alignment.Center) { Icon(icon, null, Modifier.size(22.dp)) }
        }
        Text(
            stringResource(label), Modifier.padding(top = 6.dp),
            style = MaterialTheme.typography.labelSmall, textAlign = TextAlign.Center, maxLines = 3,
        )
    }
}

/** What can be done with the page. The start page has none of this. */
@Composable
private fun PageItems(engine: BrowserEngine, tab: TabInfo, url: String, then: (() -> Unit) -> () -> Unit, actions: MenuActions) {
    val context = LocalContext.current
    MenuDivider()
    IconItem(rememberVectorPainter(Icons.Default.Search), stringResource(R.string.find_in_page), then(actions.onFind))
    SwitchItem(
        stringResource(R.string.reader_mode), tab.readerActive, { then { engine.send { toggleReader() } }() },
        icon = painterResource(R.drawable.ic_reader),
    )
    SwitchItem(
        stringResource(R.string.desktop_site), tab.desktopMode,
        { enabled -> then { engine.send { setDesktopMode(enabled) } }() },
        icon = painterResource(R.drawable.ic_desktop),
    )
    ZoomItem(engine, tab.zoomPercent.toInt())
    // Both would remember a page that must leave no trace.
    if (!tab.private) {
        val noHomeScreen = stringResource(R.string.home_screen_refused)
        IconItem(
            painterResource(R.drawable.ic_home_screen), stringResource(R.string.add_to_home_screen),
            then { if (!HomeScreen.pin(context, url, tab.title.orEmpty())) engine.showMessage(noHomeScreen) },
        )
        if (!tab.offline) {
            IconItem(
                painterResource(R.drawable.ic_download), stringResource(R.string.save_page),
                then { engine.send { savePage() } },
            )
        }
    }
    IconItem(
        rememberVectorPainter(Icons.AutoMirrored.Filled.ExitToApp), stringResource(R.string.open_in_other_app),
        then { ExternalApps.openPage(context, url) },
    )
    IconItem(rememberVectorPainter(Icons.Default.Info), stringResource(R.string.page_details), then(actions.onDetails))
}

@Composable
private fun ZoomItem(engine: BrowserEngine, percent: Int) {
    ListItem(
        headlineContent = { Text(stringResource(R.string.zoom)) },
        leadingContent = { Icon(painterResource(R.drawable.ic_zoom), null) },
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
