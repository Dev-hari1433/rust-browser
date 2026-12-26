package dev.rustbrowser.ui

import android.content.res.Resources
import android.graphics.Bitmap
import android.text.format.Formatter
import androidx.annotation.StringRes
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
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
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.drawWithCache
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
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
import dev.rustbrowser.ffi.Suggestion
import dev.rustbrowser.ffi.TabInfo
import dev.rustbrowser.ffi.TopSites

/** What a new tab shows until it has an address, and the home button always. */
@Composable
fun StartPage(
    engine: BrowserEngine,
    state: BrowserState,
    settings: Settings?,
    onOpen: (String) -> Unit,
    onCustomize: () -> Unit,
) {
    val private = state.activeTab?.private == true
    Box(Modifier.fillMaxSize().testTag(if (private) PRIVATE_START_PAGE else START_PAGE)) {
        CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface) {
            Column(
                Modifier.align(Alignment.TopCenter).verticalScroll(rememberScrollState()).widthIn(max = 520.dp).fillMaxWidth()
                    .padding(horizontal = 16.dp).padding(top = 12.dp, bottom = 72.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                if (private) {
                    PrivateHeader()
                    Spacer(Modifier.height(28.dp))
                    PrivateFacts()
                    ShredButton { engine.send { burn(privateOnly = true) } }
                } else if (settings != null) {
                    if (settings.showStatistics) {
                        Statistics(state)
                        Spacer(Modifier.height(20.dp))
                    }
                    TopSiteGrid(engine, settings.topSites, onOpen)
                }
            }
        }
        if (!private) {
            IconButton(onCustomize, Modifier.align(Alignment.BottomEnd).padding(8.dp)) {
                Icon(painterResource(R.drawable.ic_tune), stringResource(R.string.customize_start_page), Modifier.size(22.dp))
            }
        }
    }
}

/**
 * Lies behind everything, the bars of the app and of Android included, and so stays where it is
 * whatever opens over it. [dimmed] while there is something to read over it.
 */
@Composable
fun StartBackground(tab: TabInfo, settings: Settings?, picture: Bitmap?, dimmed: Boolean) {
    val brand = MaterialTheme.brand
    val surface = MaterialTheme.colorScheme.surface
    val choice = Scenery.chosen(settings?.wallpaper ?: Scenery.NONE, black = surface == Color.Black)
    Box(Modifier.fillMaxSize().background(Brush.verticalGradient(brand.canvas))) {
        when {
            // Someone looking over the shoulder should see at once that this tab is private.
            tab.private -> PrivateGlow()
            choice == Scenery.OWN && picture != null -> Backdrop(picture)
            choice != Scenery.OWN -> Scenery.of(choice, seed = tab.id)?.let { Landscape(it, Modifier.fillMaxSize()) }
        }
        val dim by animateFloatAsState(if (dimmed) 0.88f else 0f, label = "dim")
        Spacer(Modifier.fillMaxSize().drawBehind { if (dim > 0f) drawRect(surface, alpha = dim) })
    }
}

@Composable
private fun PrivateGlow() {
    val glow = MaterialTheme.brand.ember.first()
    Spacer(
        Modifier.fillMaxSize().drawWithCache {
            val light = Brush.radialGradient(
                listOf(glow.copy(alpha = 0.26f), Color.Transparent), Offset(size.width / 2, size.height * 0.24f), size.maxDimension * 0.4f,
            )
            onDrawBehind { drawRect(light) }
        },
    )
}

/** The user's picture, dimmed as far as text on it needs. */
@Composable
private fun Backdrop(picture: Bitmap) {
    val image = remember(picture) { picture.asImageBitmap() }
    Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    val shade = MaterialTheme.colorScheme.surface
    Box(
        Modifier.fillMaxSize().background(
            Brush.verticalGradient(0f to shade.copy(alpha = 0.6f), 0.5f to shade.copy(alpha = 0.35f), 1f to shade.copy(alpha = 0.8f)),
        ),
    )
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
        Row(Modifier.padding(horizontal = 16.dp, vertical = 14.dp), Arrangement.spacedBy(12.dp)) {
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
            style = MaterialTheme.typography.titleLarge.counting,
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

// --- Top sites ---

/** One place in the grid. */
private sealed interface Place {
    data class Pinned(val shortcut: Shortcut, val index: Int) : Place

    data class Frequent(val site: Suggestion) : Place

    data object Add : Place
}

/** The sites that the user pinned, or those visited most. */
@Composable
private fun TopSiteGrid(engine: BrowserEngine, kind: TopSites, onOpen: (String) -> Unit) {
    if (kind == TopSites.OFF) return
    val shortcuts = stored(engine, emptyList<Shortcut>()) { shortcuts() }
    val frequent = stored(engine, null as List<Suggestion>?) { frequentSites(FREQUENT_SITES) }
    var editing by remember { mutableStateOf<Shortcut?>(null) }
    val pinned = kind == TopSites.FAVORITES
    val places = if (pinned) {
        shortcuts.value.mapIndexed { index, shortcut -> Place.Pinned(shortcut, index) } + Place.Add
    } else {
        frequent.value.orEmpty().map(Place::Frequent)
    }
    fun show(kind: TopSites) = engine.change { updateSettings(settings().copy(topSites = kind)) }
    Column(Modifier.fillMaxWidth().testTag(TOP_SITES), horizontalAlignment = Alignment.CenterHorizontally) {
        if (!pinned && frequent.value?.isEmpty() == true) {
            Text(
                stringResource(R.string.no_frequent_sites), Modifier.padding(24.dp),
                style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center,
            )
            TextButton({ show(TopSites.FAVORITES) }) { Text(stringResource(R.string.show_favorites)) }
        }
        val pages = places.chunked(SITES_PER_PAGE)
        val pager = rememberPagerState { pages.size }
        HorizontalPager(pager, verticalAlignment = Alignment.Top) { number ->
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                pages.getOrNull(number).orEmpty().chunked(COLUMNS).forEach { row ->
                    Row(Modifier.fillMaxWidth()) {
                        row.forEach { place ->
                            when (place) {
                                Place.Add -> Tile(
                                    Modifier.weight(1f).testTag(ADD_SHORTCUT), stringResource(R.string.add_shortcut),
                                    { editing = Shortcut(id = 0, title = "", url = "") },
                                ) { Icon(Icons.Default.Add, null, tint = MaterialTheme.colorScheme.onSurfaceVariant) }
                                is Place.Pinned -> {
                                    val shortcut = place.shortcut
                                    val index = place.index
                                    fun move(to: Int) = shortcuts.change { moveShortcut(shortcut.id, to.toUInt()) }
                                    SiteTile(shortcut.url, shortcut.title, Modifier.weight(1f).testTag(SHORTCUT), engine, onOpen) {
                                        Item(R.string.edit_shortcut) { editing = shortcut }
                                        if (index > 0) {
                                            Item(R.string.pin_to_front) { move(0) }
                                            Item(R.string.move_forward) { move(index - 1) }
                                        }
                                        if (index < shortcuts.value.lastIndex) Item(R.string.move_back) { move(index + 1) }
                                        Item(R.string.remove) { shortcuts.change { removeShortcut(shortcut.id) } }
                                        HorizontalDivider()
                                        Item(R.string.show_frequent_sites) { show(TopSites.FREQUENT) }
                                    }
                                }
                                is Place.Frequent -> {
                                    val (url, title) = place.site.url to (place.site.title?.ifBlank { null } ?: shortAddress(place.site.url))
                                    SiteTile(url, title, Modifier.weight(1f), engine, onOpen) {
                                        Item(R.string.pin_to_favorites) { shortcuts.change { addShortcut(url, title) } }
                                        Item(R.string.remove) { frequent.change { hideFrequentSite(url) } }
                                        HorizontalDivider()
                                        Item(R.string.show_favorites) { show(TopSites.FAVORITES) }
                                    }
                                }
                            }
                        }
                        repeat(COLUMNS - row.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }
        if (pages.size > 1) PageDots(pages.size) { pager.currentPage }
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
private fun PageDots(count: Int, current: () -> Int) = Row(Modifier.padding(top = 10.dp).clearAndSetSemantics {}, Arrangement.spacedBy(6.dp)) {
    val color = MaterialTheme.colorScheme.onSurface
    repeat(count) { index ->
        Spacer(Modifier.size(6.dp).drawBehind { drawCircle(color, alpha = if (index == current()) 0.9f else 0.35f) })
    }
}

/** Closes the menu of a tile and then does something. */
private class TileMenu(val close: () -> Unit) {
    @Composable
    fun Item(@StringRes label: Int, action: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(label)) },
        onClick = {
            close()
            action()
        },
    )
}

@Composable
private fun SiteTile(
    url: String,
    title: String,
    modifier: Modifier,
    engine: BrowserEngine,
    onOpen: (String) -> Unit,
    more: @Composable TileMenu.() -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Tile(modifier, title, { onOpen(url) }, onHold = { open = true }) {
        SiteIcon(url, title, 32.dp)
        DropdownMenu(open, { open = false }) {
            val menu = remember { TileMenu { open = false } }
            menu.Item(R.string.open_in_new_tab) { engine.send { openLink(url, background = true) } }
            menu.Item(R.string.open_in_private_tab) { engine.send { openInTab(url, private = true, background = false) } }
            menu.more()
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
private fun PrivateHeader() = Column(Modifier.padding(top = 36.dp), horizontalAlignment = Alignment.CenterHorizontally) {
    val brand = MaterialTheme.brand
    Box(contentAlignment = Alignment.Center) {
        Icon(painterResource(R.drawable.ic_shield), null, Modifier.size(104.dp), tint = brand.glass)
        Icon(painterResource(R.drawable.ic_private), null, Modifier.size(46.dp), tint = MaterialTheme.colorScheme.primary)
    }
    Text(stringResource(R.string.private_tab), Modifier.padding(top = 16.dp), style = MaterialTheme.typography.headlineSmall)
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
private fun ShredButton(onClick: () -> Unit) = Button(onClick, Modifier.fillMaxWidth().padding(top = 28.dp).height(52.dp)) {
    Icon(painterResource(R.drawable.ic_burn), null, Modifier.size(20.dp))
    Text(stringResource(R.string.shred_private), Modifier.padding(start = 10.dp))
}

// --- Choosing what is on it ---

@Composable
fun CustomizeSheet(
    settings: Settings,
    picture: Bitmap?,
    onChange: (Settings.() -> Settings) -> Unit,
    onPick: () -> Unit,
    onRemove: () -> Unit,
    onDismiss: () -> Unit,
) = BottomSheet(onDismiss) {
    SheetTitle(stringResource(R.string.customize_start_page))
    BackgroundChoice(settings, picture, onChange, onPick, onRemove)
    SwitchItem(
        stringResource(R.string.show_statistics), settings.showStatistics,
        { on -> onChange { copy(showStatistics = on) } }, details = stringResource(R.string.show_statistics_details),
    )
    Text(
        stringResource(R.string.top_sites), Modifier.padding(start = 16.dp, top = 12.dp, bottom = 8.dp),
        style = MaterialTheme.typography.titleSmall,
    )
    Row(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
        TopSites.entries.forEach { kind ->
            FilterChip(settings.topSites == kind, { onChange { copy(topSites = kind) } }, { Text(stringResource(kind.label)) }, shape = CircleShape)
        }
    }
}

@get:StringRes
val TopSites.label: Int
    get() = when (this) {
        TopSites.OFF -> R.string.off
        TopSites.FAVORITES -> R.string.favorites
        TopSites.FREQUENT -> R.string.frequently_visited
    }

/** All backgrounds side by side, as they will look. */
@Composable
fun BackgroundChoice(
    settings: Settings,
    picture: Bitmap?,
    onChange: (Settings.() -> Settings) -> Unit,
    onPick: () -> Unit,
    onRemove: () -> Unit,
) {
    fun choose(name: String) = onChange { copy(wallpaper = name) }
    val current = Scenery.chosen(settings.wallpaper, black = MaterialTheme.colorScheme.surface == Color.Black)

    @Composable
    fun Choice(name: String, @StringRes label: Int, onClick: () -> Unit = { choose(name) }, content: @Composable () -> Unit) {
        val chosen = current == name
        val colors = MaterialTheme.colorScheme
        Column(
            Modifier.width(76.dp).selectable(chosen, role = Role.RadioButton, onClick = onClick),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Box(
                Modifier.fillMaxWidth().height(116.dp).clip(MaterialTheme.shapes.small)
                    .border(if (chosen) 2.5.dp else 1.dp, if (chosen) colors.primary else colors.outlineVariant, MaterialTheme.shapes.small),
                contentAlignment = Alignment.Center,
            ) { content() }
            Text(
                stringResource(label), Modifier.padding(top = 4.dp), style = MaterialTheme.typography.labelSmall,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
    }
    Column {
        LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            item(Scenery.RANDOM) {
                Choice(Scenery.RANDOM, R.string.wallpaper_random) {
                    Row { Scenery.entries.take(3).forEach { Landscape(it, Modifier.weight(1f).fillMaxHeight()) } }
                }
            }
            items(Scenery.entries, key = { it.id }) { Choice(it.id, it.label) { Landscape(it, Modifier.fillMaxSize()) } }
            item(Scenery.OWN) {
                Choice(Scenery.OWN, R.string.wallpaper_own, onClick = { if (picture == null) onPick() else choose(Scenery.OWN) }) {
                    if (picture != null) {
                        val image = remember(picture) { picture.asImageBitmap() }
                        Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                    } else {
                        Icon(painterResource(R.drawable.ic_add), null)
                    }
                }
            }
            item(Scenery.NONE) {
                Choice(Scenery.NONE, R.string.wallpaper_none) {
                    Spacer(Modifier.fillMaxSize().background(Brush.verticalGradient(MaterialTheme.brand.canvas)))
                }
            }
        }
        Row(Modifier.padding(horizontal = 4.dp)) {
            TextButton(onPick) { Text(stringResource(if (picture != null) R.string.change_wallpaper else R.string.choose_wallpaper)) }
            if (picture != null) TextButton(onRemove) { Text(stringResource(R.string.remove_wallpaper)) }
        }
    }
}

private const val COLUMNS = 4
private const val SITES_PER_PAGE = 8
private const val FREQUENT_SITES = 24u
