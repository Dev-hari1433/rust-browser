package dev.rustbrowser.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.ExitToApp
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.testTagsAsResourceId
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.Clipboard
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.device.HomeScreen
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.TabInfo
import kotlinx.coroutines.launch

/** A sheet that opens completely, so that everything in it is in reach at once. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BottomSheet(onDismiss: () -> Unit, modifier: Modifier = Modifier, scrolls: Boolean = true, content: @Composable ColumnScope.() -> Unit) {
    ModalBottomSheet(
        onDismiss,
        Modifier.semantics { testTagsAsResourceId = true },
        sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
    ) {
        val scroll = if (scrolls) Modifier.verticalScroll(rememberScrollState()) else Modifier
        // Its window reaches behind the keyboard.
        Column(modifier.imePadding().then(scroll).padding(bottom = 16.dp), content = content)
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

/** What the menu opens besides whole screens. */
@Immutable
class MenuActions(
    val onShow: (Screen) -> Unit,
    val onFind: () -> Unit,
    val onSiteInfo: () -> Unit,
    val onDetails: () -> Unit,
    val onBookmark: () -> Unit,
    val onShred: () -> Unit,
    val onClearData: () -> Unit,
    val onExit: () -> Unit,
)

/** The entries that the user can reorder and hide. The settings know them by [id]. */
enum class MenuEntry(val id: String, @get:StringRes val label: Int, private val section: Int) {
    NEW_TAB("new-tab", R.string.new_tab, 0),
    NEW_PRIVATE_TAB("new-private-tab", R.string.new_private_tab, 0),
    SHRED_SITE("shred-site", R.string.shred_site, 1),
    HISTORY("history", R.string.history, 2),
    DOWNLOADS("downloads", R.string.downloads, 2),
    BOOKMARKS("bookmarks", R.string.bookmarks, 2),
    SAVED_PAGES("saved-pages", R.string.saved_pages, 2),
    RECENT_TABS("recent-tabs", R.string.recent_tabs, 2),
    SHARE("share", R.string.share_page, 3),
    FIND("find", R.string.find_in_page, 3),
    READER("reader", R.string.reader_mode, 3),
    HOME_SCREEN("home-screen", R.string.add_to_home_screen, 3),
    DESKTOP("desktop", R.string.desktop_site, 3),
    ZOOM("zoom", R.string.zoom, 3),
    DARK_SITES("dark-sites", R.string.force_dark, 3),
    OTHER_APP("other-app", R.string.open_in_other_app, 3),
    DETAILS("details", R.string.page_details, 3),
    BURN("burn", R.string.burn, 4),
    CLEAR_DATA("clear-data", R.string.clear_browsing_data, 4),
    ;

    /** What can only be done with a page. The start page has none of this. */
    val needsPage get() = this == SHRED_SITE || section == 3 && this != DARK_SITES

    companion object {
        /** In the order of the user. What came with a newer version goes to its usual place. */
        fun ordered(order: List<String>): List<MenuEntry> {
            val known = order.mapNotNull { id -> entries.firstOrNull { it.id == id } }.distinct().toMutableList()
            for (entry in entries - known.toSet()) {
                val before = entries.take(entry.ordinal).lastOrNull { it in known }
                known.add(if (before == null) 0 else known.indexOf(before) + 1, entry)
            }
            return known
        }

        /** Whether a line belongs between two neighbours: only while nobody mixed the groups. */
        fun isBreak(before: MenuEntry?, next: MenuEntry) = before != null && before.section < next.section
    }
}

val MenuEntry.icon: Painter
    @Composable get() = when (this) {
        MenuEntry.NEW_TAB -> painterResource(R.drawable.ic_add)
        MenuEntry.NEW_PRIVATE_TAB -> painterResource(R.drawable.ic_private)
        MenuEntry.SHRED_SITE -> painterResource(R.drawable.ic_shred)
        MenuEntry.HISTORY -> painterResource(R.drawable.ic_history)
        MenuEntry.DOWNLOADS -> painterResource(R.drawable.ic_download)
        MenuEntry.BOOKMARKS -> painterResource(R.drawable.ic_bookmarks)
        MenuEntry.SAVED_PAGES -> painterResource(R.drawable.ic_save)
        MenuEntry.RECENT_TABS -> painterResource(R.drawable.ic_tab)
        MenuEntry.SHARE -> painterResource(R.drawable.ic_share)
        MenuEntry.FIND -> rememberVectorPainter(Icons.Default.Search)
        MenuEntry.READER -> painterResource(R.drawable.ic_reader)
        MenuEntry.HOME_SCREEN -> painterResource(R.drawable.ic_home_screen)
        MenuEntry.DESKTOP -> painterResource(R.drawable.ic_desktop)
        MenuEntry.ZOOM -> painterResource(R.drawable.ic_zoom)
        MenuEntry.DARK_SITES -> painterResource(R.drawable.ic_dark)
        MenuEntry.OTHER_APP -> rememberVectorPainter(Icons.AutoMirrored.Filled.ExitToApp)
        MenuEntry.DETAILS -> rememberVectorPainter(Icons.Default.Info)
        MenuEntry.BURN -> painterResource(R.drawable.ic_burn)
        MenuEntry.CLEAR_DATA -> rememberVectorPainter(Icons.Default.Delete)
    }

@Composable
fun MenuSheet(engine: BrowserEngine, tab: TabInfo?, settings: Settings?, onDismiss: () -> Unit, actions: MenuActions) {
    fun then(action: () -> Unit): () -> Unit = {
        onDismiss()
        action()
    }
    val url = tab.shownUrl
    BottomSheet(onDismiss, Modifier.testTag(MENU)) {
        PageStrip(engine, tab, url, ::then, onDismiss, actions)
        // Only where the bars have no button for it.
        if (settings != null && !(settings.homeButton && settings.bottomToolbar)) {
            MenuItem(rememberVectorPainter(Icons.Default.Home), stringResource(R.string.home), onClick = then { engine.send { goHome() } })
        }
        val shown = remember(settings?.menuOrder, settings?.menuHidden, url == null) {
            MenuEntry.ordered(settings?.menuOrder.orEmpty())
                .filter { it.id !in settings?.menuHidden.orEmpty() && (url != null || !it.needsPage) }
        }
        shown.forEachIndexed { index, entry ->
            if (MenuEntry.isBreak(shown.getOrNull(index - 1), entry)) MenuDivider()
            Entry(entry, engine, tab, url, settings, ::then, actions)
        }
        MenuDivider()
        MenuItem(painterResource(R.drawable.ic_tune), stringResource(R.string.customize_menu), onClick = then { actions.onShow(Screen.MENU_ENTRIES) })
        MenuItem(rememberVectorPainter(Icons.Default.Settings), stringResource(R.string.settings), onClick = then { actions.onShow(Screen.SETTINGS) })
        MenuItem(painterResource(R.drawable.ic_exit), stringResource(R.string.exit), onClick = then(actions.onExit))
    }
}

@Composable
private fun MenuDivider() = HorizontalDivider(
    Modifier.padding(horizontal = 20.dp, vertical = 6.dp), color = MaterialTheme.colorScheme.outlineVariant,
)

/** Lower than the rows of a settings screen, so that more of the menu is in sight at once. */
@Composable
private fun MenuItem(
    icon: Painter,
    text: String,
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
    end: @Composable () -> Unit = {},
) = Row(
    Modifier.fillMaxWidth().then(if (onClick != null) Modifier.clickable(role = Role.Button, onClick = onClick) else modifier)
        .heightIn(min = 48.dp).padding(start = 20.dp, end = 12.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    Icon(icon, null, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
    Text(text, Modifier.weight(1f).padding(horizontal = 20.dp), style = MaterialTheme.typography.bodyLarge)
    end()
}

@Composable
private fun MenuSwitch(icon: Painter, text: String, checked: Boolean, onChange: (Boolean) -> Unit) =
    MenuItem(icon, text, Modifier.toggleable(checked, role = Role.Switch, onValueChange = onChange)) {
        Switch(checked, onCheckedChange = null, Modifier.padding(end = 8.dp))
    }

@Composable
private fun Entry(
    entry: MenuEntry,
    engine: BrowserEngine,
    tab: TabInfo?,
    url: String?,
    settings: Settings?,
    then: (() -> Unit) -> () -> Unit,
    actions: MenuActions,
) {
    val context = LocalContext.current
    val text = stringResource(entry.label)
    val icon = entry.icon

    @Composable
    fun Item(action: () -> Unit) = MenuItem(icon, text, onClick = then(action))
    when (entry) {
        MenuEntry.NEW_TAB -> Item { engine.send { newTab(false) } }
        MenuEntry.NEW_PRIVATE_TAB -> Item { engine.send { newTab(true) } }
        MenuEntry.HISTORY -> Item { actions.onShow(Screen.HISTORY) }
        MenuEntry.DOWNLOADS -> Item { actions.onShow(Screen.DOWNLOADS) }
        MenuEntry.BOOKMARKS -> Item { actions.onShow(Screen.BOOKMARKS) }
        MenuEntry.SAVED_PAGES -> Item { actions.onShow(Screen.SAVED_PAGES) }
        MenuEntry.RECENT_TABS -> Item { actions.onShow(Screen.RECENT_TABS) }
        MenuEntry.BURN -> Item { engine.send { burn(privateOnly = false) } }
        MenuEntry.CLEAR_DATA -> Item(actions.onClearData)
        MenuEntry.DARK_SITES -> if (settings != null) {
            MenuSwitch(icon, text, settings.forceDark) { on -> then { engine.change { updateSettings(settings().copy(forceDark = on)) } }() }
        }
        else -> if (tab != null && url != null) when (entry) {
            MenuEntry.SHRED_SITE -> Item(actions.onShred)
            MenuEntry.SHARE -> {
                val scope = rememberCoroutineScope()
                val copied = stringResource(R.string.clean_link_copied)
                MenuItem(icon, text, onClick = then { ExternalApps.share(context, url) }) {
                    ActionButton(painterResource(R.drawable.ic_link), R.string.copy_clean_link, {
                        scope.launch {
                            Clipboard.copy(context, engine.ask(url) { cleanLink(url) })
                            engine.showMessage(copied)
                            then {}()
                        }
                    })
                }
            }
            MenuEntry.FIND -> Item(actions.onFind)
            MenuEntry.READER -> MenuSwitch(icon, text, tab.readerActive) { then { engine.send { toggleReader() } }() }
            MenuEntry.DESKTOP -> MenuSwitch(icon, text, tab.desktopMode) { on -> then { engine.send { setDesktopMode(on) } }() }
            MenuEntry.ZOOM -> ZoomItem(engine, tab.zoomPercent.toInt(), settings?.defaultZoom ?: 100u)
            MenuEntry.OTHER_APP -> Item { ExternalApps.openPage(context, url) }
            MenuEntry.DETAILS -> Item(actions.onDetails)
            // It would remember a page that must leave no trace.
            MenuEntry.HOME_SCREEN -> if (!tab.private) {
                val refused = stringResource(R.string.home_screen_refused)
                Item { if (!HomeScreen.pin(context, url, tab.title.orEmpty())) engine.showMessage(refused) }
            }
        }
    }
}

/** What concerns this page, side by side and always at the same place. */
@Composable
private fun PageStrip(
    engine: BrowserEngine,
    tab: TabInfo?,
    url: String?,
    then: (() -> Unit) -> () -> Unit,
    onDismiss: () -> Unit,
    actions: MenuActions,
) = Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp).padding(bottom = 4.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
    HistoryButton(
        Icons.AutoMirrored.Filled.ArrowForward, R.string.forward, engine, tab?.canGoForward == true, onPicked = onDismiss,
        onClick = then { engine.send { goForward() } },
    )
    val isMarked = tab?.bookmarked == true && url != null
    IconButton(then(actions.onBookmark), enabled = url != null) {
        Icon(
            painterResource(if (isMarked) R.drawable.ic_star else R.drawable.ic_star_outline),
            stringResource(if (isMarked) R.string.edit_bookmark else R.string.add_bookmark),
            tint = if (isMarked) MaterialTheme.colorScheme.primary else LocalContentColor.current,
        )
    }
    // Private pages are not kept, and a kept one is there already.
    ActionButton(
        painterResource(R.drawable.ic_download), R.string.save_page, then { engine.send { savePage() } },
        enabled = url != null && tab?.private == false && !tab.offline,
    )
    ActionButton(rememberVectorPainter(Icons.Default.Info), R.string.site_info, then(actions.onSiteInfo), enabled = url != null)
    if (tab?.loading == true && url != null) {
        ActionButton(Icons.Default.Close, R.string.stop, then { engine.send { stop() } })
    } else {
        ActionButton(Icons.Default.Refresh, R.string.reload, then { engine.send { reload() } }, enabled = url != null)
    }
}

// --- What is in it ---

/** Puts the entries of the menu into another order, and hides some. */
@Composable
fun MenuEntriesScreen(engine: BrowserEngine, onBack: () -> Unit) {
    val settings by engine.settings.collectOnMainThread()
    val current = settings ?: return
    val order = remember(current.menuOrder) { MenuEntry.ordered(current.menuOrder) }
    fun change(edit: Settings.() -> Settings) = engine.change { updateSettings(settings().edit()) }
    fun move(entry: MenuEntry, by: Int) = change {
        val ids = MenuEntry.ordered(menuOrder).map { it.id }.toMutableList()
        val from = ids.indexOf(entry.id)
        val to = (from + by).coerceIn(ids.indices)
        copy(menuOrder = ids.apply { add(to, removeAt(from)) })
    }
    FullScreen(stringResource(R.string.customize_menu), onBack, actions = {
        TextButton(
            { change { copy(menuOrder = emptyList(), menuHidden = emptyList()) } },
            enabled = current.menuOrder.isNotEmpty() || current.menuHidden.isNotEmpty(),
        ) { Text(stringResource(R.string.reset)) }
    }) {
        LazyColumn(contentPadding = screenEnd()) {
            itemsIndexed(order, key = { _, entry -> entry.id }) { index, entry ->
                val shown = entry.id !in current.menuHidden
                val name = stringResource(entry.label)
                fun show(on: Boolean) = change { copy(menuHidden = if (on) menuHidden - entry.id else menuHidden + entry.id) }
                Row(
                    // Screen readers use the switch, which says the same.
                    Modifier.animateItem().clickable { show(!shown) }.fillMaxWidth().heightIn(min = 56.dp).padding(start = 20.dp, end = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(entry.icon, null, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(name, Modifier.weight(1f).padding(start = 20.dp), style = MaterialTheme.typography.bodyLarge)
                    IconButton({ move(entry, -1) }, enabled = index > 0) {
                        Icon(Icons.Default.KeyboardArrowUp, stringResource(R.string.move_up, name))
                    }
                    IconButton({ move(entry, 1) }, enabled = index < order.lastIndex) {
                        Icon(Icons.Default.KeyboardArrowDown, stringResource(R.string.move_down, name))
                    }
                    Switch(
                        shown, ::show, Modifier.semantics { contentDescription = name },
                    )
                }
            }
        }
    }
}

@Composable
private fun ZoomItem(engine: BrowserEngine, percent: Int, usual: UInt) =
    MenuItem(painterResource(R.drawable.ic_zoom), stringResource(R.string.zoom)) {
        val smaller = ZOOM_LEVELS.lastOrNull { it < percent }
        val larger = ZOOM_LEVELS.firstOrNull { it > percent }
        IconButton({ engine.send { setZoom(checkNotNull(smaller).toUInt()) } }, enabled = smaller != null) {
            Icon(painterResource(R.drawable.ic_remove), stringResource(R.string.zoom_out))
        }
        TextButton({ engine.send { setZoom(usual) } }) { Text(stringResource(R.string.percent, percent)) }
        IconButton({ engine.send { setZoom(checkNotNull(larger).toUInt()) } }, enabled = larger != null) {
            Icon(painterResource(R.drawable.ic_add), stringResource(R.string.zoom_in))
        }
    }

private val ZOOM_LEVELS = listOf(50, 67, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300)
