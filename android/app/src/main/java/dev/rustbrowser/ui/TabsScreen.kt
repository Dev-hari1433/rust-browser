package dev.rustbrowser.ui

import android.graphics.BitmapFactory
import androidx.annotation.StringRes
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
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
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.TabSummary
import kotlin.math.abs
import kotlinx.coroutines.launch

/** All tabs, with normal and private ones kept apart. */
@Composable
fun TabsScreen(
    engine: BrowserEngine,
    state: BrowserState,
    private: Boolean,
    onPrivate: (Boolean) -> Unit,
    onBack: () -> Unit,
) = PrivateColors(private) {
    var list by rememberSaveable { mutableStateOf(false) }
    val tabs = remember(state.tabs, private) { state.tabs.filter { it.private == private } }
    val snackbar = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val closed = stringResource(R.string.tab_closed)
    val undo = stringResource(R.string.undo_close)
    val close = { tab: TabSummary ->
        engine.send { closeTabById(tab.id) }
        scope.launch {
            // Only the last one can come back, so an older offer would be a lie.
            snackbar.currentSnackbarData?.dismiss()
            val answer = snackbar.showSnackbar(closed, undo, duration = SnackbarDuration.Long)
            if (answer == SnackbarResult.ActionPerformed) engine.send { undoCloseTab() }
        }
        Unit
    }
    Surface(Modifier.fillMaxSize()) {
        Box(Modifier.safeDrawingPadding()) {
            Column {
                Row(Modifier.fillMaxWidth().height(64.dp).padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    ActionButton(Icons.AutoMirrored.Filled.ArrowBack, R.string.back, onBack)
                    Box(Modifier.weight(1f), contentAlignment = Alignment.Center) {
                        KindSwitch(state.tabs.count { !it.private }, state.tabs.count { it.private }, private, onPrivate)
                    }
                    TabsMenu(engine, state, private, tabs.isNotEmpty(), list, { list = it }, onBack)
                }
                TabGrid(engine, state, tabs, list, private, close, onBack)
            }
            SnackbarHost(snackbar, Modifier.align(Alignment.BottomCenter).padding(bottom = 88.dp))
            ExtendedFloatingActionButton(
                text = { Text(stringResource(if (private) R.string.new_private_tab else R.string.new_tab)) },
                icon = { Icon(Icons.Default.Add, null) },
                onClick = {
                    engine.send { newTab(private) }
                    onBack()
                },
                modifier = Modifier.align(Alignment.BottomCenter).padding(16.dp),
                shape = CircleShape,
                containerColor = MaterialTheme.colorScheme.primary,
                contentColor = MaterialTheme.colorScheme.onPrimary,
            )
        }
    }
}

/** Normal or private, with how many there are of each. */
@Composable
private fun KindSwitch(normal: Int, hidden: Int, private: Boolean, onPrivate: (Boolean) -> Unit) = Surface(
    Modifier.height(44.dp).widthIn(max = 320.dp).fillMaxWidth(),
    shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainer,
) {
    Row(Modifier.padding(4.dp).selectableGroup()) {
        for (kind in listOf(false, true)) {
            val color by animateColorAsState(
                if (kind == private) MaterialTheme.colorScheme.secondaryContainer else Color.Transparent, label = "kind",
            )
            Row(
                Modifier.weight(1f).fillMaxHeight().clip(CircleShape).background(color)
                    .selectable(kind == private, role = Role.Tab) { onPrivate(kind) },
                Arrangement.Center, Alignment.CenterVertically,
            ) {
                if (kind) Icon(painterResource(R.drawable.ic_private), null, Modifier.padding(end = 6.dp).size(18.dp))
                Text(
                    stringResource(if (kind) R.string.private_tabs else R.string.normal_tabs, if (kind) hidden else normal),
                    style = MaterialTheme.typography.labelLarge, maxLines = 1,
                )
            }
        }
    }
}

@Composable
private fun TabsMenu(
    engine: BrowserEngine,
    state: BrowserState,
    private: Boolean,
    hasTabs: Boolean,
    list: Boolean,
    onList: (Boolean) -> Unit,
    onBurnt: () -> Unit,
) {
    var open by remember { mutableStateOf(false) }

    @Composable
    fun Item(@StringRes text: Int, action: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(text)) },
        onClick = {
            open = false
            action()
        },
    )
    ActionButton(Icons.AutoMirrored.Filled.List, if (list) R.string.show_as_grid else R.string.show_as_list, { onList(!list) })
    if (private && hasTabs) {
        ActionButton(painterResource(R.drawable.ic_burn), R.string.burn_private, {
            engine.send { burn(privateOnly = true) }
            onBurnt()
        })
    }
    if (!state.canUndoClose && !(private && hasTabs)) return
    Box {
        ActionButton(Icons.Default.MoreVert, R.string.tab_actions, { open = true })
        DropdownMenu(open, { open = false }) {
            if (state.canUndoClose) Item(R.string.reopen_tab) { engine.send { undoCloseTab() } }
            if (private && hasTabs) Item(R.string.close_all) { engine.send { closePrivateTabs() } }
        }
    }
}

@Composable
private fun TabGrid(
    engine: BrowserEngine,
    state: BrowserState,
    tabs: List<TabSummary>,
    list: Boolean,
    private: Boolean,
    onClose: (TabSummary) -> Unit,
    onBack: () -> Unit,
) = Box(Modifier.fillMaxSize()) {
    if (tabs.isEmpty()) EmptyNotice(stringResource(if (private) R.string.private_explanation else R.string.no_tabs))
    val active = state.activeTab?.id
    // Starts where the current tab is, even if there are fifty before it.
    val grid = rememberLazyGridState(tabs.indexOfFirst { it.id == active }.coerceAtLeast(0))
    LazyVerticalGrid(
        columns = if (list) GridCells.Fixed(1) else GridCells.Adaptive(150.dp),
        state = grid,
        contentPadding = PaddingValues(start = 14.dp, top = 6.dp, end = 14.dp, bottom = 96.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(if (list) 8.dp else 12.dp),
    ) {
        itemsIndexed(tabs, key = { _, tab -> tab.id.toLong() }) { index, tab ->
            TabCard(
                engine, tab,
                isActive = tab.id == active,
                withPicture = !list,
                modifier = Modifier.animateItem().testTag(tabTag(index)),
                onClose = { onClose(tab) },
            ) {
                engine.send { activateTab(tab.id) }
                onBack()
            }
        }
    }
}

/** A tap opens it, and pushing it aside closes it. */
@Composable
private fun TabCard(
    engine: BrowserEngine,
    tab: TabSummary,
    isActive: Boolean,
    withPicture: Boolean,
    modifier: Modifier,
    onClose: () -> Unit,
    onOpen: () -> Unit,
) {
    val scope = rememberCoroutineScope()
    val offset = remember { Animatable(0f) }
    var width by remember { mutableIntStateOf(1) }
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = onOpen,
        modifier = modifier.onSizeChanged { width = it.width.coerceAtLeast(1) }
            .graphicsLayer {
                translationX = offset.value
                alpha = 1f - (abs(offset.value) / width).coerceIn(0f, 1f) * 0.8f
            }
            .draggable(
                rememberDraggableState { amount -> scope.launch { offset.snapTo(offset.value + amount) } },
                Orientation.Horizontal,
                onDragStopped = { speed ->
                    if (abs(offset.value) > width * 0.4f || abs(speed) > 2_500f && offset.value * speed > 0) {
                        offset.animateTo(if (offset.value > 0) width * 1.2f else width * -1.2f, tween(120))
                        onClose()
                    } else {
                        offset.animateTo(0f)
                    }
                },
            )
            .semantics { selected = isActive },
        shape = MaterialTheme.shapes.medium,
        color = if (isActive) colors.primaryContainer else colors.surfaceContainerHigh,
        contentColor = if (isActive) colors.onPrimaryContainer else colors.onSurface,
        border = if (isActive) BorderStroke(2.dp, colors.primary) else null,
    ) {
        Column {
            Row(Modifier.height(44.dp).padding(start = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                SiteIcon(tab.url.takeUnless { tab.home }, tab.title.orEmpty(), 18.dp)
                Text(
                    nameOf(tab), Modifier.weight(1f).padding(start = 8.dp),
                    style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                IconButton(onClose, Modifier.size(44.dp)) {
                    Icon(Icons.Default.Close, stringResource(R.string.close_tab), Modifier.size(18.dp))
                }
            }
            if (withPicture) TabPicture(engine, tab)
        }
    }
}

@Composable
private fun TabPicture(engine: BrowserEngine, tab: TabSummary) {
    val picture by thumbnail(engine, tab)
    Box(
        Modifier.padding(start = 6.dp, end = 6.dp, bottom = 6.dp).fillMaxWidth().aspectRatio(0.82f)
            .clip(MaterialTheme.shapes.small).background(Brush.verticalGradient(MaterialTheme.brand.canvas)),
        contentAlignment = Alignment.Center,
    ) {
        val image = picture
        if (image != null && !tab.home) {
            Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop, alignment = Alignment.TopCenter)
        } else if (tab.home) {
            Image(painterResource(R.drawable.ic_emblem), null, Modifier.size(44.dp))
        } else {
            SiteIcon(tab.url, tab.title.orEmpty(), 44.dp)
        }
    }
}

@Composable
private fun thumbnail(engine: BrowserEngine, tab: TabSummary) =
    produceState<ImageBitmap?>(null, tab.id, tab.thumbnailVersion) {
        value = engine.ask(null) {
            thumbnail(tab.id)?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }?.asImageBitmap()
        }
    }
