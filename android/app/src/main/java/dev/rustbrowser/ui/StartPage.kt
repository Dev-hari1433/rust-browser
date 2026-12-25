package dev.rustbrowser.ui

import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.SearchEngine
import dev.rustbrowser.ffi.Shortcut

/** What a new tab shows until it has an address, and the home button always. */
@Composable
fun StartPage(
    engine: BrowserEngine,
    state: BrowserState,
    onOpen: (String) -> Unit,
    /** Starts typing, for one of the search engines if there is a name. */
    onSearch: (String?) -> Unit,
    onShow: (Screen) -> Unit,
) {
    val private = state.activeTab?.private == true
    Surface(Modifier.fillMaxSize().testTag(if (private) PRIVATE_START_PAGE else START_PAGE)) {
        Column(
            Modifier.verticalScroll(rememberScrollState()).fillMaxWidth(),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Column(
                Modifier.widthIn(max = 640.dp).fillMaxWidth().padding(horizontal = 16.dp, vertical = 24.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                if (private) PrivateHeader() else Header()
                SearchBar(private) { onSearch(null) }
                SearchEngineChips(engine, selected = null, onPick = { onSearch(it) })
                if (!private) {
                    SpeedDial(engine, onOpen)
                    QuickActions(engine, onShow)
                    ShieldCard(state)
                }
            }
        }
    }
}

@Composable
private fun Header() {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Surface(Modifier.size(44.dp), shape = CircleShape, color = BRAND) {
            Icon(painterResource(R.drawable.ic_launcher_foreground), null, tint = Color.White)
        }
        Text(
            stringResource(R.string.app_name),
            Modifier.padding(start = 12.dp),
            style = MaterialTheme.typography.headlineMedium,
            fontWeight = FontWeight.SemiBold,
        )
    }
}

@Composable
private fun PrivateHeader() {
    Icon(
        painterResource(R.drawable.ic_private), null,
        Modifier.size(56.dp), tint = MaterialTheme.colorScheme.primary,
    )
    Text(stringResource(R.string.private_tab), style = MaterialTheme.typography.headlineMedium)
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        PrivateFact(R.string.private_not_saved, R.string.private_not_saved_details)
        PrivateFact(R.string.private_saved, R.string.private_saved_details)
        PrivateFact(R.string.private_visible, R.string.private_visible_details)
    }
}

@Composable
private fun PrivateFact(@StringRes title: Int, @StringRes details: Int) {
    Column {
        Text(stringResource(title), style = MaterialTheme.typography.titleSmall, color = MaterialTheme.colorScheme.primary)
        Text(stringResource(details), style = MaterialTheme.typography.bodyMedium)
    }
}

@Composable
private fun SearchBar(private: Boolean, onClick: () -> Unit) {
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().height(56.dp).testTag(START_SEARCH),
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surfaceContainerHighest,
    ) {
        Row(Modifier.padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Default.Search, null)
            Text(
                stringResource(if (private) R.string.address_hint_private else R.string.address_hint),
                Modifier.padding(start = 12.dp), maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/** Search engines for a single search, whichever is the usual one. */
@Composable
fun SearchEngineChips(
    engine: BrowserEngine,
    selected: String?,
    onPick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val engines = stored(engine, emptyList<SearchEngine>()) { searchEngines() }
    LazyRow(modifier.testTag(SEARCH_CHIPS), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(engines.value, key = { it.name }) { known ->
            FilterChip(
                selected = known.name == selected,
                onClick = { onPick(known.name) },
                label = { Text(known.name) },
                leadingIcon = { LetterIcon(known.name, 20.dp) },
            )
        }
    }
}

/** Stands for a site or search engine, without asking it for a picture. */
@Composable
fun LetterIcon(name: String, size: Dp, modifier: Modifier = Modifier) {
    val color = LETTER_COLORS[Math.floorMod(name.hashCode(), LETTER_COLORS.size)]
    Surface(modifier.size(size), shape = CircleShape, color = color, contentColor = Color.White) {
        Box(contentAlignment = Alignment.Center) {
            val style = if (size > 30.dp) MaterialTheme.typography.titleLarge else MaterialTheme.typography.labelMedium
            Text(name.trim().take(1).uppercase(), style = style)
        }
    }
}

// --- Speed dial ---

@Composable
private fun SpeedDial(engine: BrowserEngine, onOpen: (String) -> Unit) {
    val shortcuts = stored(engine, emptyList<Shortcut>()) { shortcuts() }
    var editing by remember { mutableStateOf<Shortcut?>(null) }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val columns = (maxWidth / TILE_WIDTH).toInt().coerceAtLeast(1)
        Column {
            // The last tile adds a site.
            (shortcuts.value + null).withIndex().chunked(columns).forEach { row ->
                Row(Modifier.fillMaxWidth()) {
                    row.forEach { (index, shortcut) ->
                        Box(Modifier.weight(1f), contentAlignment = Alignment.TopCenter) {
                            if (shortcut == null) {
                                AddTile { editing = Shortcut(id = 0, title = "", url = "") }
                            } else {
                                ShortcutTile(
                                    shortcut,
                                    isFirst = index == 0,
                                    isLast = index == shortcuts.value.lastIndex,
                                    onOpen = { onOpen(shortcut.url) },
                                    onOpenInTab = { engine.send { openLink(shortcut.url, background = true) } },
                                    onEdit = { editing = shortcut },
                                    onRemove = { shortcuts.change { removeShortcut(shortcut.id) } },
                                    onMove = { shortcuts.change { moveShortcut(shortcut.id, (index + it).toUInt()) } },
                                )
                            }
                        }
                    }
                    repeat(columns - row.size) { Box(Modifier.weight(1f)) }
                }
            }
        }
    }
    editing?.let { shortcut ->
        ShortcutDialog(shortcut, onDismiss = { editing = null }) { changed, onFailure ->
            shortcuts.change(onFailure, onDone = { editing = null }) {
                if (changed.id == 0L) addShortcut(changed.url, changed.title) else updateShortcut(changed)
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ShortcutTile(
    shortcut: Shortcut,
    isFirst: Boolean,
    isLast: Boolean,
    onOpen: () -> Unit,
    onOpenInTab: () -> Unit,
    onEdit: () -> Unit,
    onRemove: () -> Unit,
    onMove: (Int) -> Unit,
) {
    var menu by remember { mutableStateOf(false) }

    @Composable
    fun Item(@StringRes label: Int, action: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(label)) },
        onClick = {
            menu = false
            action()
        },
    )
    Column(
        Modifier.widthIn(max = TILE_WIDTH).testTag(SHORTCUT)
            .combinedClickable(
                role = Role.Button, onClick = onOpen,
                onLongClickLabel = stringResource(R.string.edit), onLongClick = { menu = true },
            )
            .padding(8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        LetterIcon(shortcut.title, 48.dp)
        TileLabel(shortcut.title)
        DropdownMenu(menu, { menu = false }) {
            Item(R.string.open_in_new_tab, onOpenInTab)
            Item(R.string.edit, onEdit)
            if (!isFirst) Item(R.string.move_forward) { onMove(-1) }
            if (!isLast) Item(R.string.move_back) { onMove(1) }
            Item(R.string.remove, onRemove)
        }
    }
}

@Composable
private fun AddTile(onClick: () -> Unit) {
    Column(
        Modifier.widthIn(max = TILE_WIDTH).testTag(ADD_SHORTCUT).clickable(role = Role.Button, onClick = onClick).padding(8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Surface(Modifier.size(48.dp), shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHighest) {
            Box(contentAlignment = Alignment.Center) { Icon(Icons.Default.Add, null) }
        }
        TileLabel(stringResource(R.string.add_shortcut))
    }
}

@Composable
private fun TileLabel(text: String) = Text(
    text, Modifier.padding(top = 6.dp),
    style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center,
    maxLines = 1, overflow = TextOverflow.Ellipsis,
)

@Composable
private fun ShortcutDialog(
    shortcut: Shortcut,
    onDismiss: () -> Unit,
    onSave: (Shortcut, onFailure: (String) -> Unit) -> Unit,
) {
    var title by remember { mutableStateOf(shortcut.title) }
    var url by remember { mutableStateOf(shortcut.url) }
    var problem by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(if (shortcut.id == 0L) R.string.add_shortcut else R.string.edit_shortcut)) },
        text = {
            Column {
                NameField(title) { title = it }
                AddressTextField(url, problem) { url = it }
            }
        },
        confirmButton = {
            TextButton(
                { onSave(shortcut.copy(title = title.trim(), url = url.trim())) { problem = it } },
                enabled = url.isNotBlank(),
            ) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
fun NameField(text: String, onChange: (String) -> Unit) = OutlinedTextField(
    text, onChange, Modifier.fillMaxWidth().testTag(NAME_FIELD),
    label = { Text(stringResource(R.string.name)) }, singleLine = true,
)

@Composable
fun AddressTextField(text: String, problem: String?, @StringRes label: Int = R.string.address, onChange: (String) -> Unit) =
    OutlinedTextField(
        text, onChange, Modifier.fillMaxWidth().testTag(URL_FIELD),
        label = { Text(stringResource(label)) }, singleLine = true,
        isError = problem != null, supportingText = problem?.let { { Text(it) } },
        keyboardOptions = ADDRESS_KEYBOARD,
    )

// --- Below it ---

@Composable
private fun QuickActions(engine: BrowserEngine, onShow: (Screen) -> Unit) {
    val actions = listOf<Triple<Painter, Int, () -> Unit>>(
        Triple(rememberVectorPainter(Icons.Default.Star), R.string.bookmarks) { onShow(Screen.BOOKMARKS) },
        Triple(painterResource(R.drawable.ic_history), R.string.history) { onShow(Screen.HISTORY) },
        Triple(painterResource(R.drawable.ic_download), R.string.downloads) { onShow(Screen.DOWNLOADS) },
        Triple(painterResource(R.drawable.ic_save), R.string.saved_pages) { onShow(Screen.SAVED_PAGES) },
        Triple(painterResource(R.drawable.ic_private), R.string.private_tab) { engine.send { newTab(true) } },
        Triple(rememberVectorPainter(Icons.Default.Settings), R.string.settings) { onShow(Screen.SETTINGS) },
    )
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        actions.chunked(3).forEach { row ->
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                row.forEach { (icon, label, action) ->
                    Surface(
                        onClick = action,
                        modifier = Modifier.weight(1f).testTag(QUICK_ACTION),
                        shape = RoundedCornerShape(16.dp),
                        color = MaterialTheme.colorScheme.surfaceContainerHigh,
                    ) {
                        Column(
                            Modifier.padding(vertical = 12.dp, horizontal = 4.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Icon(icon, null, Modifier.size(24.dp))
                            TileLabel(stringResource(label))
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun ShieldCard(state: BrowserState) {
    val context = LocalContext.current
    Card(Modifier.fillMaxWidth().testTag(SHIELD_CARD)) {
        Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Icon(painterResource(R.drawable.ic_shield), null, Modifier.size(32.dp), tint = MaterialTheme.colorScheme.primary)
            Row(Modifier.padding(start = 8.dp).fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Statistic("%,d".format(state.blockedTotal.toLong()), R.string.blocked_total)
                Statistic(Formatter.formatShortFileSize(context, state.savedBytes.toLong()), R.string.saved_data)
            }
        }
    }
}

@Composable
private fun RowScope.Statistic(value: String, @StringRes label: Int) {
    Column(Modifier.weight(1f), horizontalAlignment = Alignment.CenterHorizontally) {
        Text(value, style = MaterialTheme.typography.titleLarge)
        Text(stringResource(label), style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center)
    }
}

private val TILE_WIDTH = 84.dp
private val BRAND = Color(0xFFB7410E)

/** Dark enough for white letters. */
private val LETTER_COLORS = listOf(
    0xFFB7410E, 0xFF1565C0, 0xFF2E7D32, 0xFF6A1B9A, 0xFF00695C, 0xFFAD1457, 0xFF4E342E, 0xFF37474F,
).map(::Color)
