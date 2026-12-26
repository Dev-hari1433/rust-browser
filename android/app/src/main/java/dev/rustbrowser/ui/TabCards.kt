package dev.rustbrowser.ui

import android.graphics.BitmapFactory
import androidx.collection.LruCache
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.draggable
import androidx.compose.foundation.gestures.rememberDraggableState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.Close
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.TabGroup
import dev.rustbrowser.ffi.TabSummary
import kotlin.math.abs
import kotlinx.coroutines.launch

/** The pictures of tabs, kept while the switcher is open, so that scrolling does not read them again. */
@Stable
class Pictures(private val engine: BrowserEngine) {
    private val known = LruCache<ULong, Pair<UInt, ImageBitmap>>(MOST)

    fun known(tab: TabSummary): ImageBitmap? = known[tab.id]?.second

    fun isCurrent(tab: TabSummary) = known[tab.id]?.first == tab.thumbnailVersion

    suspend fun load(tab: TabSummary): ImageBitmap? {
        val picture = engine.ask(null) {
            thumbnail(tab.id)?.let { BitmapFactory.decodeByteArray(it, 0, it.size) }?.asImageBitmap()
        } ?: return known(tab)
        known.put(tab.id, tab.thumbnailVersion to picture)
        return picture
    }

    private companion object {
        /** More than fit on two screens. */
        const val MOST = 32
    }
}

val LocalPictures = staticCompositionLocalOf<Pictures?> { null }

/** A tap opens it, and pushing it aside closes it. */
@Composable
fun TabCard(
    tab: TabSummary,
    isActive: Boolean,
    withPicture: Boolean,
    actions: TileActions,
    modifier: Modifier = Modifier,
    /** Another tab is about to be dropped here. */
    isTarget: Boolean = false,
    /** For screen readers, which cannot hold a finger on it. */
    onHold: (() -> Unit)? = null,
) {
    val hold = stringResource(R.string.tab_actions)
    val scope = rememberCoroutineScope()
    val offset = remember { Animatable(0f) }
    var width by remember { mutableIntStateOf(1) }
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = { actions.onOpen(tab) },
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
                        actions.onClose(tab)
                    } else {
                        offset.animateTo(0f)
                    }
                },
            )
            .semantics {
                selected = isActive
                if (onHold != null) {
                    customActions = listOf(
                        CustomAccessibilityAction(hold) {
                            onHold()
                            true
                        },
                    )
                }
            },
        shape = MaterialTheme.shapes.medium,
        color = if (isActive) colors.primaryContainer else colors.surfaceContainerHigh,
        contentColor = if (isActive) colors.onPrimaryContainer else colors.onSurface,
        border = if (isActive || isTarget) BorderStroke(if (isTarget) 3.dp else 2.dp, colors.primary) else null,
    ) {
        Column {
            Row(Modifier.height(44.dp).padding(start = 10.dp), verticalAlignment = Alignment.CenterVertically) {
                SiteIcon(tab.url.takeUnless { tab.home }, tab.title.orEmpty(), 18.dp)
                Text(
                    nameOf(tab), Modifier.weight(1f).padding(start = 8.dp),
                    style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                IconButton({ actions.onClose(tab) }, Modifier.size(44.dp)) {
                    Icon(Icons.Default.Close, stringResource(R.string.close_tab), Modifier.size(18.dp))
                }
            }
            if (withPicture) {
                TabPicture(tab, Modifier.padding(start = 6.dp, end = 6.dp, bottom = 6.dp).fillMaxWidth().aspectRatio(0.82f), 44.dp)
            }
        }
    }
}

@Composable
private fun TabPicture(tab: TabSummary, modifier: Modifier, iconSize: Dp) {
    val pictures = LocalPictures.current
    val picture by produceState(pictures?.known(tab), tab.id, tab.thumbnailVersion) {
        if (pictures != null && !pictures.isCurrent(tab)) value = pictures.load(tab)
    }
    Box(
        modifier.clip(MaterialTheme.shapes.small).background(Brush.verticalGradient(MaterialTheme.brand.canvas)),
        contentAlignment = Alignment.Center,
    ) {
        val image = picture
        if (image != null && !tab.home) {
            Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop, alignment = Alignment.TopCenter)
        } else if (tab.home) {
            Image(painterResource(R.drawable.ic_emblem), null, Modifier.size(iconSize))
        } else {
            SiteIcon(tab.url, tab.title.orEmpty(), iconSize)
        }
    }
}

/** Shows up to four of its tabs. The last place says how many more there are. */
@Composable
fun GroupCard(
    group: TabGroup,
    tabs: List<TabSummary>,
    isActive: Boolean,
    withPictures: Boolean,
    actions: TileActions,
    modifier: Modifier = Modifier,
    isTarget: Boolean = false,
) {
    val colors = MaterialTheme.colorScheme
    Surface(
        onClick = { actions.onOpenGroup(group) },
        modifier = modifier.semantics { selected = isActive },
        shape = MaterialTheme.shapes.medium,
        color = colors.surfaceContainerHigh,
        border = if (isActive || isTarget) BorderStroke(if (isTarget) 3.dp else 2.dp, colorOf(group)) else null,
    ) {
        Column {
            Row(Modifier.height(44.dp).padding(start = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                ColorDot(group, 12.dp)
                Text(
                    nameOf(group, tabs.size), Modifier.weight(1f).padding(start = 10.dp),
                    style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                IconButton({ actions.onCloseGroup(group) }, Modifier.size(44.dp)) {
                    Icon(Icons.Default.Close, stringResource(R.string.close_group), Modifier.size(18.dp))
                }
            }
            if (!withPictures) return@Column
            Column(
                Modifier.padding(start = 6.dp, end = 6.dp, bottom = 6.dp).fillMaxWidth().aspectRatio(0.82f),
                Arrangement.spacedBy(6.dp),
            ) {
                for (row in 0..1) Row(Modifier.weight(1f), Arrangement.spacedBy(6.dp)) {
                    for (column in 0..1) {
                        val index = row * 2 + column
                        val tab = tabs.getOrNull(index)
                        val place = Modifier.weight(1f).fillMaxHeight()
                        when {
                            index == 3 && tabs.size > 4 -> Box(
                                place.clip(MaterialTheme.shapes.small).background(colors.surfaceContainerHighest),
                                contentAlignment = Alignment.Center,
                            ) { Text(stringResource(R.string.more_tabs, tabs.size - 3), style = MaterialTheme.typography.titleMedium) }
                            tab != null -> TabPicture(tab, place, 28.dp)
                            else -> Box(place.clip(MaterialTheme.shapes.small).background(colors.surfaceContainer))
                        }
                    }
                }
            }
        }
    }
}
