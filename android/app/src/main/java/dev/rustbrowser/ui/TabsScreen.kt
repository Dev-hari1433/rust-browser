package dev.rustbrowser.ui

import androidx.annotation.StringRes
import androidx.compose.animation.animateColorAsState
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.scrollBy
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.grid.rememberLazyGridState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onPlaced
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.TabGroup
import dev.rustbrowser.ffi.TabSummary
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** The three parts of the tab switcher. */
enum class TabKind(@get:StringRes val label: Int) {
    NORMAL(R.string.normal_tabs), GROUPS(R.string.groups_count), PRIVATE(R.string.private_tabs),
}

/** What has a place of its own among the tabs. */
private sealed interface Tile {
    val key: Any

    data class Single(val tab: TabSummary) : Tile {
        override val key get() = tab.id.toLong()
    }

    data class Together(val group: TabGroup, val tabs: List<TabSummary>) : Tile {
        override val key get() = "group ${group.id}"
    }
}

/** Every group is where its first tab is. */
private fun tiles(state: BrowserState, kind: TabKind, grouped: Boolean): List<Tile> {
    val tabs = state.tabs.filter { it.private == (kind == TabKind.PRIVATE) }
    if (!grouped) return tabs.map(Tile::Single)
    val groups = state.groups.associateBy { it.id }
    val inGroups = tabs.filter { it.group in groups }.groupBy { it.group }
    return tabs.mapNotNull { tab ->
        val group = groups[tab.group]
        val together = inGroups[tab.group].orEmpty()
        when {
            group == null -> Tile.Single(tab).takeIf { kind != TabKind.GROUPS }
            together.first() == tab -> Tile.Together(group, together)
            else -> null
        }
    }
}

/** What covers the switcher. */
private sealed interface Sheet {
    data class Group(val id: ULong) : Sheet

    data class Choose(val tab: ULong) : Sheet
}

/** All tabs, with normal and private ones kept apart. */
@Composable
fun TabsScreen(
    engine: BrowserEngine,
    state: BrowserState,
    settings: Settings?,
    kind: TabKind,
    /** While private tabs are locked, nothing may tell of them. */
    locked: Boolean,
    onKind: (TabKind) -> Unit,
    onClearData: () -> Unit,
    onShow: (Screen) -> Unit,
    onBack: () -> Unit,
) = PrivateColors(kind == TabKind.PRIVATE) {
    val private = kind == TabKind.PRIVATE
    val grouped = settings?.tabGroups != false
    val list = settings?.tabsAsList == true
    val tiles = remember(state.tabs, state.groups, kind, grouped) { tiles(state, kind, grouped) }
    var sheet by remember { mutableStateOf<Sheet?>(null) }
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val undo = stringResource(R.string.undo_close)
    val tabClosed = stringResource(R.string.tab_closed)
    val groupClosed = stringResource(R.string.group_closed)
    val offersUndo by rememberUpdatedState(settings?.offerUndo != false)

    /** Private tabs do not come back, so nothing is offered for them. */
    fun offer(text: String, private: Boolean) {
        if (private || !offersUndo) return
        scope.launch {
            // Only the last one can come back, so an older offer would be a lie.
            snackbar.currentSnackbarData?.dismiss()
            val answer = snackbar.showSnackbar(text, undo, duration = SnackbarDuration.Long)
            if (answer == SnackbarResult.ActionPerformed) engine.send { undoCloseTab() }
        }
    }
    val actions = remember(engine) {
        TileActions(
            onOpen = {
                engine.send { activateTab(it.id) }
                onBack()
            },
            onClose = {
                engine.send { closeTabById(it.id) }
                offer(tabClosed, it.private)
            },
            onOpenGroup = { sheet = Sheet.Group(it.id) },
            onCloseGroup = {
                engine.send { closeGroup(it.id) }
                offer(groupClosed, it.private)
            },
            onChooseGroup = { sheet = Sheet.Choose(it.id) },
            onLeaveGroup = { engine.send { leaveGroup(it.id) } },
        )
    }
    Surface(Modifier.fillMaxSize()) {
        CompositionLocalProvider(LocalPictures provides remember { Pictures(engine) }) {
            Column(Modifier.safeDrawingPadding()) {
                Row(Modifier.fillMaxWidth().height(64.dp).padding(start = 4.dp, end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    ActionButton(Icons.AutoMirrored.Filled.ArrowBack, R.string.back, onBack)
                    Box(Modifier.weight(1f), contentAlignment = Alignment.Center) { KindSwitch(state, kind, grouped, onKind) }
                }
                Box(Modifier.weight(1f)) {
                    TileGrid(engine, state.activeTab?.id, tiles, kind, list, grouped, actions)
                    SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter))
                }
                LowerBar(engine, state, private, list, tiles.isNotEmpty(), onClearData, onShow, onBack)
            }
            if (!locked) when (val shown = sheet) {
                is Sheet.Group -> {
                    val group = state.groups.find { it.id == shown.id }
                    if (group == null) sheet = null
                    else GroupSheet(engine, state, group, actions, onNewTab = onBack) { sheet = null }
                }
                is Sheet.Choose -> {
                    val tab = state.tabs.find { it.id == shown.tab }
                    if (tab == null) sheet = null else ChooseGroupSheet(engine, state, tab) { sheet = null }
                }
                null -> Unit
            }
        }
    }
}

/** What can be done with a tab or a group. */
@Immutable
class TileActions(
    val onOpen: (TabSummary) -> Unit,
    val onClose: (TabSummary) -> Unit,
    val onOpenGroup: (TabGroup) -> Unit,
    val onCloseGroup: (TabGroup) -> Unit,
    val onChooseGroup: (TabSummary) -> Unit,
    val onLeaveGroup: (TabSummary) -> Unit,
)

/** Which tabs to see, with how many there are of each. */
@Composable
private fun KindSwitch(state: BrowserState, kind: TabKind, grouped: Boolean, onKind: (TabKind) -> Unit) = Surface(
    Modifier.height(44.dp).widthIn(max = 420.dp).fillMaxWidth(),
    shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainer,
) {
    Row(Modifier.padding(4.dp).selectableGroup()) {
        for (each in TabKind.entries) {
            if (each == TabKind.GROUPS && !grouped) continue
            val count = when (each) {
                TabKind.NORMAL -> state.tabs.count { !it.private }
                TabKind.GROUPS -> state.groups.count { !it.private }
                TabKind.PRIVATE -> state.tabs.count { it.private }
            }
            val color by animateColorAsState(
                if (each == kind) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent, label = "kind",
            )
            Box(
                Modifier.weight(1f).fillMaxHeight().clip(CircleShape).background(color)
                    .selectable(each == kind, role = Role.Tab) { onKind(each) },
                contentAlignment = Alignment.Center,
            ) {
                Text(stringResource(each.label, count), style = MaterialTheme.typography.labelLarge, maxLines = 1)
            }
        }
    }
}

/** Deleting on one side, everything else on the other, and what is used most in the middle. */
@Composable
private fun LowerBar(
    engine: BrowserEngine,
    state: BrowserState,
    private: Boolean,
    list: Boolean,
    hasTabs: Boolean,
    onClearData: () -> Unit,
    onShow: (Screen) -> Unit,
    onBack: () -> Unit,
) = Row(
    Modifier.fillMaxWidth().height(72.dp).padding(horizontal = 12.dp),
    Arrangement.SpaceBetween, Alignment.CenterVertically,
) {
    val burn = painterResource(R.drawable.ic_burn)
    if (private) {
        ActionButton(burn, R.string.burn_private, {
            engine.send { burn(privateOnly = true) }
            onBack()
        }, enabled = hasTabs)
    } else {
        ActionButton(burn, R.string.clear_browsing_data, onClearData)
    }
    Button({
        engine.send { newTab(private) }
        onBack()
    }, Modifier.height(48.dp)) {
        Icon(Icons.Default.Add, null, Modifier.padding(end = 8.dp).size(20.dp))
        Text(stringResource(if (private) R.string.new_private_tab else R.string.new_tab))
    }
    MoreMenu(engine, state, private, list, hasTabs, onShow)
}

@Composable
private fun MoreMenu(engine: BrowserEngine, state: BrowserState, private: Boolean, list: Boolean, hasTabs: Boolean, onShow: (Screen) -> Unit) = Box {
    var open by remember { mutableStateOf(false) }

    @Composable
    fun Item(@StringRes text: Int, action: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(text)) },
        onClick = {
            open = false
            action()
        },
    )
    ActionButton(Icons.Default.MoreVert, R.string.tab_actions, { open = true })
    DropdownMenu(open, { open = false }) {
        Item(if (list) R.string.show_as_grid else R.string.show_as_list) {
            engine.change { updateSettings(settings().copy(tabsAsList = !list)) }
        }
        if (state.canUndoClose) Item(R.string.reopen_tab) { engine.send { undoCloseTab() } }
        Item(R.string.recent_tabs) { onShow(Screen.RECENT_TABS) }
        if (hasTabs) Item(R.string.close_all) { engine.send { if (private) closePrivateTabs() else closeNormalTabs() } }
    }
}

/** A tab that follows the finger, until it is dropped onto another one. */
@Stable
private class Dragging {
    var tab by mutableStateOf<TabSummary?>(null)
    var target by mutableStateOf<Any?>(null)
    var finger by mutableStateOf(Offset.Zero)

    /** Where the tiles are. Not state: they are only asked while something moves. */
    val places = HashMap<Any, LayoutCoordinates>()
    var area: LayoutCoordinates? = null

    /** Which tile is there, in the coordinates of the whole grid. */
    fun at(point: Offset): Any? = places.keys.find { boundsOf(it)?.contains(point) == true }

    fun boundsOf(key: Any): Rect? {
        val area = area?.takeIf { it.isAttached } ?: return null
        val place = places[key]?.takeIf { it.isAttached } ?: return null
        return area.localBoundingBoxOf(place)
    }
}

@Composable
private fun TileGrid(
    engine: BrowserEngine,
    active: ULong?,
    tiles: List<Tile>,
    kind: TabKind,
    list: Boolean,
    grouped: Boolean,
    actions: TileActions,
) {
    if (tiles.isEmpty()) {
        EmptyNotice(
            stringResource(
                when (kind) {
                    TabKind.NORMAL -> R.string.no_tabs
                    TabKind.GROUPS -> R.string.no_groups
                    TabKind.PRIVATE -> R.string.private_explanation
                },
            ),
        )
    }
    fun isActive(tile: Tile) = when (tile) {
        is Tile.Single -> tile.tab.id == active
        is Tile.Together -> tile.tabs.any { it.id == active }
    }
    // Starts where the current tab is, even if there are fifty before it.
    val grid = key(kind) { rememberLazyGridState(tiles.indexOfFirst(::isActive).coerceAtLeast(0)) }
    val dragging = remember { Dragging() }
    /** The tab whose menu is open. */
    var menu by remember { mutableStateOf<ULong?>(null) }
    val haptics = LocalHapticFeedback.current
    val known by rememberUpdatedState(tiles)
    val edge = with(LocalDensity.current) { 64.dp.toPx() }

    fun drop() {
        val tab = dragging.tab ?: return
        when (val target = known.find { it.key == dragging.target }) {
            is Tile.Single -> engine.send { createGroup(listOf(target.tab.id, tab.id), "", null) }
            is Tile.Together -> engine.send { addToGroup(tab.id, target.group.id) }
            null -> Unit
        }
    }
    Box(
        Modifier.fillMaxSize().onPlaced { dragging.area = it }.holdAndDrag(
            onHold = { point ->
                val tile = known.find { it.key == dragging.at(point) }
                if (tile != null) haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                when (tile) {
                    is Tile.Single -> menu = tile.tab.id
                    is Tile.Together -> actions.onOpenGroup(tile.group)
                    null -> Unit
                }
                tile is Tile.Single && grouped
            },
            onMove = { point ->
                val held = menu
                if (held != null) dragging.tab = known.firstNotNullOfOrNull { (it as? Tile.Single)?.tab?.takeIf { tab -> tab.id == held } }
                menu = null
                dragging.finger = point
                dragging.target = dragging.at(point).takeIf { it != dragging.tab?.id?.toLong() }
            },
            onEnd = { isDropped ->
                if (isDropped) drop()
                dragging.tab = null
                dragging.target = null
            },
        ),
    ) {
        LazyVerticalGrid(
            columns = if (list) GridCells.Fixed(1) else GridCells.Adaptive(150.dp),
            modifier = Modifier.fillMaxSize(),
            state = grid,
            contentPadding = PaddingValues(start = 14.dp, top = 6.dp, end = 14.dp, bottom = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalArrangement = Arrangement.spacedBy(if (list) 8.dp else 12.dp),
        ) {
            itemsIndexed(tiles, key = { _, tile -> tile.key }, contentType = { _, tile -> tile is Tile.Single }) { index, tile ->
                DisposableEffect(tile.key) { onDispose { dragging.places.remove(tile.key) } }
                val isTarget by remember(tile.key) { derivedStateOf { dragging.target == tile.key } }
                val isHeld by remember(tile.key) { derivedStateOf { dragging.tab?.id?.toLong() == tile.key } }
                val modifier = Modifier.animateItem().onPlaced { dragging.places[tile.key] = it }.graphicsLayer {
                    if (isHeld) alpha = 0.3f
                    if (isTarget) {
                        scaleX = 0.94f
                        scaleY = 0.94f
                    }
                }
                when (tile) {
                    is Tile.Single -> Box(modifier) {
                        TabCard(
                            tile.tab, isActive(tile), withPicture = !list, actions,
                            Modifier.testTag(tabTag(index)), isTarget,
                            onHold = { menu = tile.tab.id }.takeIf { grouped },
                        )
                        TabMenu(tile.tab, menu == tile.tab.id, grouped, actions) { if (menu == tile.tab.id) menu = null }
                    }
                    is Tile.Together ->
                        GroupCard(tile.group, tile.tabs, isActive(tile), withPictures = !list, actions, modifier.testTag(groupTag(index)), isTarget)
                }
            }
        }
        DraggedTab(dragging)
    }
    // Near the upper or lower end, more tabs come into reach.
    LaunchedEffect(dragging.tab != null) {
        while (dragging.tab != null) {
            withFrameNanos {}
            val height = dragging.area?.size?.height ?: return@LaunchedEffect
            val y = dragging.finger.y
            val step = when {
                y < edge -> y - edge
                y > height - edge -> y - (height - edge)
                else -> 0f
            }
            if (step != 0f) {
                grid.scrollBy(step.coerceIn(-edge, edge) / 6)
                dragging.target = dragging.at(dragging.finger).takeIf { it != dragging.tab?.id?.toLong() }
            }
        }
    }
}

@Composable
private fun DraggedTab(dragging: Dragging) {
    val tab = dragging.tab ?: return
    Surface(
        Modifier.offset { IntOffset((dragging.finger.x - 72.dp.toPx()).roundToInt(), (dragging.finger.y - 64.dp.toPx()).roundToInt()) }
            .widthIn(max = 180.dp),
        shape = CircleShape, color = MaterialTheme.colorScheme.primary, shadowElevation = 8.dp,
    ) {
        Row(Modifier.height(48.dp).padding(horizontal = 14.dp), verticalAlignment = Alignment.CenterVertically) {
            SiteIcon(tab.url.takeUnless { tab.home }, tab.title.orEmpty(), 20.dp)
            Text(
                nameOf(tab), Modifier.padding(start = 8.dp),
                style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/**
 * Holding something, and then moving it. It sees the touches before what is inside, which keeps
 * a held tab from being opened, too, when the finger goes up. [onHold] says whether it can move.
 */
private fun Modifier.holdAndDrag(onHold: (Offset) -> Boolean, onMove: (Offset) -> Unit, onEnd: (Boolean) -> Unit) = composed {
    val hold by rememberUpdatedState(onHold)
    val move by rememberUpdatedState(onMove)
    val end by rememberUpdatedState(onEnd)
    pointerInput(Unit) {
        awaitEachGesture {
            val down = awaitFirstDown(requireUnconsumed = false, pass = PointerEventPass.Initial)
            val isOver = withTimeoutOrNull(viewConfiguration.longPressTimeoutMillis) {
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    val finger = event.changes.find { it.id == down.id }
                    if (finger == null || event.changes.size > 1 || !finger.pressed) break
                    if ((finger.position - down.position).getDistance() > viewConfiguration.touchSlop) break
                }
                true
            }
            if (isOver != null) return@awaitEachGesture
            val canMove = hold(down.position)
            var isMoving = false
            var isDropped = false
            try {
                while (true) {
                    val event = awaitPointerEvent(PointerEventPass.Initial)
                    event.changes.forEach { it.consume() }
                    val finger = event.changes.find { it.id == down.id } ?: break
                    if (!finger.pressed) {
                        isDropped = true
                        break
                    }
                    isMoving = isMoving || canMove && (finger.position - down.position).getDistance() > viewConfiguration.touchSlop
                    if (isMoving) move(finger.position)
                }
            } finally {
                if (isMoving) end(isDropped)
            }
        }
    }
}

/** What holding a tab offers. */
@Composable
private fun TabMenu(tab: TabSummary, open: Boolean, grouped: Boolean, actions: TileActions, onDismiss: () -> Unit) {
    val context = LocalContext.current

    @Composable
    fun Item(@StringRes text: Int, action: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(text)) },
        onClick = {
            onDismiss()
            action()
        },
    )
    DropdownMenu(open, onDismiss) {
        if (grouped) Item(R.string.add_to_group) { actions.onChooseGroup(tab) }
        val url = tab.url
        if (url != null && !tab.home) Item(R.string.share) { ExternalApps.share(context, url) }
        Item(R.string.close_tab) { actions.onClose(tab) }
    }
}
