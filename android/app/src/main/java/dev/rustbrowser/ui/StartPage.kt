package dev.rustbrowser.ui

import android.content.res.Resources
import android.graphics.Bitmap
import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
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
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.SearchEngine
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.Shortcut

/** What a new tab shows until it has an address, and the home button always. */
@Composable
fun StartPage(
    engine: BrowserEngine,
    state: BrowserState,
    settings: Settings?,
    wallpaper: Bitmap?,
    onOpen: (String) -> Unit,
    /** Starts typing, for one of the search engines if there is a name. */
    onSearch: (String?) -> Unit,
    onSearchEngines: () -> Unit,
    onCustomize: () -> Unit,
) {
    val private = state.activeTab?.private == true
    val canvas = MaterialTheme.brand.canvas
    Box(Modifier.fillMaxSize().background(Brush.verticalGradient(canvas)).testTag(if (private) PRIVATE_START_PAGE else START_PAGE)) {
        // Someone looking over the shoulder should see at once that this tab is private.
        if (!private && wallpaper != null) Backdrop(wallpaper)
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface) {
            Column(
                Modifier.verticalScroll(rememberScrollState()).fillMaxWidth(),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Column(
                    Modifier.widthIn(max = 560.dp).fillMaxWidth().padding(horizontal = 20.dp).padding(top = 12.dp, bottom = 32.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    if (private) {
                        PrivateHeader()
                        Spacer(Modifier.height(24.dp))
                        SearchPill(true) { onSearch(null) }
                        SearchEngineChips(engine, selected = null, onPick = { onSearch(it) }, Modifier.padding(top = 12.dp))
                        Spacer(Modifier.height(24.dp))
                        PrivateFacts()
                        ShredButton { engine.send { burn(privateOnly = true) } }
                    } else {
                        Header(onCustomize)
                        if (settings?.showStatistics != false) {
                            Statistics(state)
                            Spacer(Modifier.height(28.dp))
                        } else {
                            Spacer(Modifier.height(48.dp))
                        }
                        SearchPill(false) { onSearch(null) }
                        SearchEngineChips(
                            engine, selected = settings?.searchName, onPick = { onSearch(it) },
                            Modifier.padding(top = 12.dp), onAdd = onSearchEngines,
                        )
                        Spacer(Modifier.height(24.dp))
                        SpeedDial(engine, onOpen)
                    }
                }
            }
        }
    }
}

/** The user's picture, dimmed as far as text on it needs. */
@Composable
private fun Backdrop(picture: Bitmap) {
    val image = remember(picture) { picture.asImageBitmap() }
    Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    val shade = MaterialTheme.colorScheme.surface
    Box(Modifier.fillMaxSize().background(Brush.verticalGradient(listOf(shade.copy(alpha = 0.55f), shade.copy(alpha = 0.78f)))))
}

@Composable
private fun Header(onCustomize: () -> Unit) = Row(
    Modifier.fillMaxWidth().height(56.dp), verticalAlignment = Alignment.CenterVertically,
) {
    Image(painterResource(R.drawable.ic_emblem), null, Modifier.size(28.dp))
    Text(
        stringResource(R.string.app_name), Modifier.padding(start = 10.dp).weight(1f),
        style = MaterialTheme.typography.titleMedium,
    )
    IconButton(onCustomize, Modifier.offset(x = 12.dp)) {
        Icon(painterResource(R.drawable.ic_tune), stringResource(R.string.customize_start_page), Modifier.size(22.dp))
    }
}

// --- What the shields did ---

@Composable
private fun Statistics(state: BrowserState) {
    val context = LocalContext.current
    val brand = MaterialTheme.brand
    Surface(
        Modifier.fillMaxWidth().testTag(SHIELD_CARD),
        shape = MaterialTheme.shapes.large, color = brand.glass, border = BorderStroke(1.dp, brand.glassEdge),
    ) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 18.dp), Arrangement.spacedBy(12.dp)) {
            Statistic(state.blockedTotal.toLong(), { "%,d".format(it) }, R.string.blocked_total)
            Statistic(state.savedBytes.toLong(), { Formatter.formatShortFileSize(context, it) }, R.string.saved_data)
            Statistic(state.savedMillis.toLong(), { durationText(context.resources, it) }, R.string.saved_time)
        }
    }
}

/** Counts up to what it is by now, so that it can be seen to grow. */
@Composable
private fun RowScope.Statistic(value: Long, format: (Long) -> String, @StringRes label: Int) {
    val shown = remember { Animatable(0f) }
    // From where it stood, as a fraction, because a Float cannot hold every byte.
    var from by remember { mutableLongStateOf(value - value / 5) }
    var to by remember { mutableLongStateOf(value) }
    LaunchedEffect(value) {
        if (value != to) {
            from = to
            to = value
            shown.snapTo(0f)
        }
        shown.animateTo(1f, tween(600))
    }
    val now = from + ((to - from) * shown.value.toDouble()).toLong()
    Column(Modifier.weight(1f).semantics(mergeDescendants = true) {}) {
        Text(
            format(if (shown.value == 1f) to else now),
            style = MaterialTheme.typography.headlineSmall.counting.copy(brush = Brush.horizontalGradient(MaterialTheme.brand.ember)),
            maxLines = 1, softWrap = false,
        )
        Text(
            stringResource(label), Modifier.padding(top = 2.dp),
            style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

internal fun durationText(resources: Resources, millis: Long): String {
    val seconds = millis / 1000
    return when {
        seconds < 60 -> resources.getString(R.string.seconds_short, seconds.toInt())
        seconds < 3600 -> resources.getString(R.string.minutes_short, (seconds / 60).toInt())
        else -> resources.getString(R.string.hours_short, seconds / 3600f)
    }
}

// --- Searching ---

@Composable
private fun SearchPill(private: Boolean, onClick: () -> Unit) {
    val brand = MaterialTheme.brand
    Surface(
        onClick = onClick,
        modifier = Modifier.fillMaxWidth().height(58.dp).testTag(START_SEARCH),
        shape = CircleShape,
        color = MaterialTheme.colorScheme.surfaceContainerHigh,
        border = BorderStroke(1.dp, brand.glassEdge),
    ) {
        Row(Modifier.padding(start = 20.dp, end = 7.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(if (private) R.string.address_hint_private else R.string.address_hint),
                Modifier.weight(1f), color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            Box(
                Modifier.size(44.dp).background(Brush.linearGradient(brand.ember), CircleShape),
                contentAlignment = Alignment.Center,
            ) { Icon(Icons.Default.Search, null, tint = brand.onEmber) }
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
    onAdd: (() -> Unit)? = null,
) {
    val engines = stored(engine, emptyList<SearchEngine>()) { searchEngines() }
    LazyRow(modifier.testTag(SEARCH_CHIPS), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        items(engines.value, key = { it.name }) { known ->
            FilterChip(
                selected = known.name == selected,
                onClick = { onPick(known.name) },
                label = { Text(known.name) },
                leadingIcon = { SiteIcon(known.template, known.name, 18.dp) },
                shape = CircleShape,
            )
        }
        if (onAdd != null) {
            item {
                AssistChip(
                    onClick = onAdd,
                    label = { Text(stringResource(R.string.custom_search_engine)) },
                    leadingIcon = { Icon(Icons.Default.Add, null, Modifier.size(18.dp)) },
                    shape = CircleShape,
                )
            }
        }
    }
}

// --- Speed dial ---

@Composable
private fun SpeedDial(engine: BrowserEngine, onOpen: (String) -> Unit) {
    val shortcuts = stored(engine, emptyList<Shortcut>()) { shortcuts() }
    var editing by remember { mutableStateOf<Shortcut?>(null) }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val columns = (maxWidth / TILE_WIDTH).toInt().coerceIn(3, 6)
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            // The last tile adds a site.
            (shortcuts.value + null).withIndex().chunked(columns).forEach { row ->
                Row(Modifier.fillMaxWidth()) {
                    row.forEach { (index, shortcut) ->
                        if (shortcut == null) {
                            Tile(Modifier.weight(1f).testTag(ADD_SHORTCUT), stringResource(R.string.add_shortcut), { editing = Shortcut(id = 0, title = "", url = "") }) {
                                Icon(Icons.Default.Add, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                            }
                        } else {
                            ShortcutTile(
                                shortcut,
                                Modifier.weight(1f),
                                isFirst = index == 0,
                                isLast = index == shortcuts.value.lastIndex,
                                onOpen = { onOpen(shortcut.url) },
                                onOpenInTab = { engine.send { openLink(shortcut.url, background = true) } },
                                onEdit = { editing = shortcut },
                                onRemove = { shortcuts.change { removeShortcut(shortcut.id) } },
                                onMove = { to -> shortcuts.change { moveShortcut(shortcut.id, to.toUInt()) } },
                                index = index,
                            )
                        }
                    }
                    repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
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

@Composable
private fun ShortcutTile(
    shortcut: Shortcut,
    modifier: Modifier,
    isFirst: Boolean,
    isLast: Boolean,
    index: Int,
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
    Tile(modifier.testTag(SHORTCUT), shortcut.title, onOpen, onHold = { menu = true }) {
        SiteIcon(shortcut.url, shortcut.title, 30.dp)
        DropdownMenu(menu, { menu = false }) {
            Item(R.string.open_in_new_tab, onOpenInTab)
            Item(R.string.edit, onEdit)
            if (!isFirst) {
                Item(R.string.pin_to_front) { onMove(0) }
                Item(R.string.move_forward) { onMove(index - 1) }
            }
            if (!isLast) Item(R.string.move_back) { onMove(index + 1) }
            Item(R.string.remove, onRemove)
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Tile(modifier: Modifier, label: String, onClick: () -> Unit, onHold: (() -> Unit)? = null, content: @Composable () -> Unit) {
    val brand = MaterialTheme.brand
    Column(
        modifier.clip(MaterialTheme.shapes.medium)
            .combinedClickable(
                role = Role.Button, onClick = onClick,
                onLongClickLabel = onHold?.let { stringResource(R.string.edit) }, onLongClick = onHold,
            )
            .padding(vertical = 8.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Surface(
            Modifier.size(56.dp), shape = RoundedCornerShape(18.dp), color = brand.glass, border = BorderStroke(1.dp, brand.glassEdge),
        ) { Box(contentAlignment = Alignment.Center) { content() } }
        Text(
            label, Modifier.padding(top = 6.dp, start = 4.dp, end = 4.dp),
            style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center,
            maxLines = 1, overflow = TextOverflow.Ellipsis,
        )
    }
}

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

// --- Private tabs ---

@Composable
private fun PrivateHeader() = Column(Modifier.padding(top = 28.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    val brand = MaterialTheme.brand
    Box(contentAlignment = Alignment.BottomEnd) {
        Box(
            Modifier.size(76.dp).background(brand.glass, RoundedCornerShape(26.dp)),
            contentAlignment = Alignment.Center,
        ) { Icon(painterResource(R.drawable.ic_private), null, Modifier.size(40.dp), tint = MaterialTheme.colorScheme.primary) }
        Box(
            Modifier.offset(6.dp, 6.dp).size(30.dp).background(Brush.linearGradient(brand.ember), CircleShape),
            contentAlignment = Alignment.Center,
        ) { Icon(painterResource(R.drawable.ic_shield), null, Modifier.size(17.dp), tint = brand.onEmber) }
    }
    Text(stringResource(R.string.private_tab), Modifier.padding(top = 18.dp), style = MaterialTheme.typography.headlineSmall)
}

@Composable
private fun PrivateFacts() = Column(Modifier.fillMaxWidth(), Arrangement.spacedBy(16.dp)) {
    PrivateFact(R.string.private_not_saved, R.string.private_not_saved_details)
    PrivateFact(R.string.private_saved, R.string.private_saved_details)
    PrivateFact(R.string.private_visible, R.string.private_visible_details)
}

@Composable
private fun PrivateFact(@StringRes title: Int, @StringRes details: Int) = Column {
    Text(stringResource(title), style = MaterialTheme.typography.titleSmall)
    Text(
        stringResource(details), Modifier.padding(top = 2.dp),
        style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

@Composable
private fun ShredButton(onClick: () -> Unit) = FilledTonalButton(onClick, Modifier.fillMaxWidth().padding(top = 28.dp).height(52.dp)) {
    Icon(painterResource(R.drawable.ic_burn), null, Modifier.size(20.dp))
    Text(stringResource(R.string.shred_private), Modifier.padding(start = 10.dp))
}

// --- Choosing what is on it ---

@Composable
fun CustomizeSheet(
    settings: Settings,
    hasWallpaper: Boolean,
    onChange: (Settings.() -> Settings) -> Unit,
    onPick: () -> Unit,
    onRemove: () -> Unit,
    onDismiss: () -> Unit,
) = BottomSheet(onDismiss) {
    SheetTitle(stringResource(R.string.customize_start_page))
    SwitchItem(
        stringResource(R.string.show_statistics), settings.showStatistics,
        { on -> onChange { copy(showStatistics = on) } }, details = stringResource(R.string.show_statistics_details),
    )
    SheetItem(stringResource(if (hasWallpaper) R.string.change_wallpaper else R.string.choose_wallpaper), onPick)
    if (hasWallpaper) SheetItem(stringResource(R.string.remove_wallpaper), onRemove)
}

private val TILE_WIDTH = 76.dp
