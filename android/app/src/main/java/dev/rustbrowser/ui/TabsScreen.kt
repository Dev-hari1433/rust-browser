package dev.rustbrowser.ui

import android.graphics.BitmapFactory
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedCard
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.TabSummary

/** All tabs, with normal and private ones kept apart. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TabsScreen(
    engine: BrowserEngine,
    state: BrowserState,
    private: Boolean,
    onPrivate: (Boolean) -> Unit,
    onBack: () -> Unit,
) {
    var list by rememberSaveable { mutableStateOf(false) }
    val tabs = state.tabs.filter { it.private == private }
    FullScreen(stringResource(R.string.tabs), onBack, actions = {
        if (state.canUndoClose) {
            TextButton({ engine.send { undoCloseTab() } }) { Text(stringResource(R.string.undo_close)) }
        }
        if (private && tabs.isNotEmpty()) {
            TextButton({ engine.send { closePrivateTabs() } }) { Text(stringResource(R.string.close_all)) }
        }
        ActionButton(Icons.AutoMirrored.Filled.List, if (list) R.string.show_as_grid else R.string.show_as_list, { list = !list })
    }) {
        PrimaryTabRow(selectedTabIndex = if (private) 1 else 0) {
            for (kind in listOf(false, true)) {
                Tab(
                    selected = private == kind,
                    onClick = { onPrivate(kind) },
                    text = {
                        val count = state.tabs.count { it.private == kind }
                        Text(stringResource(if (kind) R.string.private_tabs else R.string.normal_tabs, count))
                    },
                )
            }
        }
        Box(Modifier.fillMaxSize()) {
            if (tabs.isEmpty()) {
                EmptyNotice(stringResource(if (private) R.string.private_explanation else R.string.no_tabs))
            }
            LazyVerticalGrid(
                columns = if (list) GridCells.Fixed(1) else GridCells.Adaptive(150.dp),
                contentPadding = PaddingValues(start = 12.dp, top = 12.dp, end = 12.dp, bottom = 88.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                itemsIndexed(tabs, key = { _, tab -> tab.id.toLong() }) { index, tab ->
                    TabCard(
                        engine, tab,
                        isActive = tab.id == state.activeTab?.id,
                        withPicture = !list,
                        modifier = Modifier.animateItem().testTag(tabTag(index)),
                    ) {
                        engine.send { activateTab(tab.id) }
                        onBack()
                    }
                }
            }
            ExtendedFloatingActionButton(
                text = { Text(stringResource(if (private) R.string.new_private_tab else R.string.new_tab)) },
                icon = { Icon(Icons.Default.Add, null) },
                onClick = {
                    engine.send { newTab(private) }
                    onBack()
                },
                modifier = Modifier.align(Alignment.BottomEnd).padding(16.dp),
            )
        }
    }
}

@Composable
private fun TabCard(
    engine: BrowserEngine,
    tab: TabSummary,
    isActive: Boolean,
    withPicture: Boolean,
    modifier: Modifier,
    onOpen: () -> Unit,
) {
    OutlinedCard(
        onClick = onOpen,
        modifier = modifier.semantics { selected = isActive },
        border = BorderStroke(
            if (isActive) 3.dp else 1.dp,
            if (isActive) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outlineVariant,
        ),
    ) {
        Row(Modifier.padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            val name = tab.title?.takeIf(String::isNotBlank) ?: tab.url?.let(::shortAddress) ?: stringResource(R.string.new_tab)
            Text(name, Modifier.weight(1f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            ActionButton(Icons.Default.Close, R.string.close_tab, { engine.send { closeTabById(tab.id) } })
        }
        if (withPicture) {
            val picture by thumbnail(engine, tab)
            Box(Modifier.fillMaxWidth().aspectRatio(0.8f), contentAlignment = Alignment.Center) {
                val image = picture
                if (image != null) {
                    Image(
                        image, null, Modifier.fillMaxSize(),
                        contentScale = ContentScale.Crop, alignment = Alignment.TopCenter,
                    )
                } else {
                    Text(tab.url?.let(::shortAddress).orEmpty(), Modifier.padding(12.dp), maxLines = 2)
                }
            }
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
