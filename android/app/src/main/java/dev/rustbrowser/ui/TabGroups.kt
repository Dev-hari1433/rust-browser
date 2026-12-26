package dev.rustbrowser.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.TabGroup
import dev.rustbrowser.ffi.TabSummary
import kotlinx.coroutines.delay

/** Easy to tell apart, on dark and on light. Rust knows how many there are. */
private val GROUP_COLORS = listOf(
    0xFF5B8DEF to R.string.color_blue, 0xFFF47A3D to R.string.color_orange, 0xFF3FA66B to R.string.color_green,
    0xFFD95C9E to R.string.color_pink, 0xFFD9A021 to R.string.color_yellow, 0xFF2FA7B5 to R.string.color_teal,
    0xFF9B6BE8 to R.string.color_violet, 0xFFDD5252 to R.string.color_red,
).map { (color, name) -> Color(color) to name }

fun colorOf(group: TabGroup): Color = GROUP_COLORS[group.color.toInt() % GROUP_COLORS.size].first

/** A group without a name is called after how many tabs it has. */
@Composable
fun nameOf(group: TabGroup, tabs: Int): String =
    group.name.ifBlank { pluralStringResource(R.plurals.tabs_in_group, tabs, tabs) }

@Composable
fun ColorDot(group: TabGroup, size: Dp) = Box(Modifier.size(size).background(colorOf(group), CircleShape))

/** The tabs of a group, its name and its color. */
@Composable
fun GroupSheet(
    engine: BrowserEngine,
    state: BrowserState,
    group: TabGroup,
    actions: TileActions,
    onNewTab: () -> Unit,
    onDismiss: () -> Unit,
) = BottomSheet(onDismiss, Modifier.testTag(GROUP_SHEET), scrolls = false) {
    val tabs = remember(state.tabs, group.id) { state.tabs.filter { it.group == group.id } }
    var name by remember(group.id) { mutableStateOf(group.name) }
    val latest by rememberUpdatedState(group)

    /** Not with every letter, but in any case before the sheet is gone. */
    fun rename() {
        val now = latest
        if (name.trim() == now.name || engine.state.value.groups.none { it.id == now.id }) return
        engine.send { changeGroup(now.id, name, now.color) }
    }
    LaunchedEffect(name) {
        delay(500)
        rename()
    }
    DisposableEffect(group.id) { onDispose(::rename) }
    Row(Modifier.padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        GroupName(name, { name = it }, Modifier.weight(1f)) { rename() }
        GroupMenu(engine, group, actions, onDismiss)
    }
    ColorChoice(group.color.toInt()) { engine.send { changeGroup(group.id, name, it.toUByte()) } }
    LazyVerticalGrid(
        columns = GridCells.Adaptive(140.dp),
        modifier = Modifier.weight(1f, fill = false),
        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        itemsIndexed(tabs, key = { _, tab -> tab.id.toLong() }) { index, tab ->
            var menu by remember { mutableStateOf(false) }
            Box(Modifier.animateItem()) {
                TabCard(tab, tab.id == state.activeTab?.id, withPicture = true, actions, Modifier.testTag(groupTabTag(index)), onHold = { menu = true })
                Box(Modifier.padding(top = 44.dp).align(Alignment.TopEnd)) {
                    IconButton({ menu = true }, Modifier.padding(10.dp).size(40.dp).background(MaterialTheme.colorScheme.surface.copy(alpha = 0.86f), CircleShape)) {
                        Icon(Icons.Default.MoreVert, stringResource(R.string.tab_actions), Modifier.size(20.dp))
                    }
                    DropdownMenu(menu, { menu = false }) {
                        DropdownMenuItem({ Text(stringResource(R.string.remove_from_group)) }, {
                            menu = false
                            actions.onLeaveGroup(tab)
                        })
                        DropdownMenuItem({ Text(stringResource(R.string.add_to_other_group)) }, {
                            menu = false
                            actions.onChooseGroup(tab)
                        })
                    }
                }
            }
        }
    }
    Button({
        engine.send { newTabInGroup(group.id) }
        onDismiss()
        onNewTab()
    }, Modifier.align(Alignment.CenterHorizontally).padding(top = 8.dp).height(48.dp)) {
        Icon(Icons.Default.Add, null, Modifier.padding(end = 8.dp).size(20.dp))
        Text(stringResource(R.string.new_tab_in_group))
    }
}

@Composable
private fun GroupMenu(engine: BrowserEngine, group: TabGroup, actions: TileActions, onDismiss: () -> Unit) = Box {
    var open by remember { mutableStateOf(false) }
    ActionButton(Icons.Default.MoreVert, R.string.group_actions, { open = true })
    DropdownMenu(open, { open = false }) {
        DropdownMenuItem({ Text(stringResource(R.string.dissolve_group)) }, {
            open = false
            engine.send { dissolveGroup(group.id) }
            onDismiss()
        })
        DropdownMenuItem({ Text(stringResource(R.string.close_group)) }, {
            open = false
            actions.onCloseGroup(group)
            onDismiss()
        })
    }
}

@Composable
private fun GroupName(name: String, onChange: (String) -> Unit, modifier: Modifier = Modifier, onDone: () -> Unit) {
    val keyboard = LocalSoftwareKeyboardController.current
    OutlinedTextField(
        name, { onChange(it.take(MAX_NAME)) }, modifier.fillMaxWidth().testTag(GROUP_NAME),
        placeholder = { Text(stringResource(R.string.group_name)) },
        shape = CircleShape, singleLine = true,
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
        keyboardActions = KeyboardActions {
            keyboard?.hide()
            onDone()
        },
    )
}

@Composable
private fun ColorChoice(chosen: Int, onChoose: (Int) -> Unit) = Row(
    Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 4.dp).selectableGroup(),
    Arrangement.SpaceBetween,
) {
    GROUP_COLORS.forEachIndexed { index, (color, name) ->
        val label = stringResource(name)
        Box(
            Modifier.weight(1f).height(48.dp).selectable(index == chosen, role = Role.RadioButton) { onChoose(index) }
                .semantics { contentDescription = label },
            contentAlignment = Alignment.Center,
        ) {
            Box(Modifier.size(30.dp).background(color, CircleShape), contentAlignment = Alignment.Center) {
                if (index == chosen) Icon(Icons.Default.Check, null, Modifier.size(20.dp), tint = Color.White)
            }
        }
    }
}

/** Where to put a tab: into a group that is there, or into a new one. */
@Composable
fun ChooseGroupSheet(engine: BrowserEngine, state: BrowserState, tab: TabSummary, onDismiss: () -> Unit) = BottomSheet(onDismiss) {
    val groups = state.groups.filter { it.private == tab.private && it.id != tab.group }
    var isNew by remember { mutableStateOf(groups.isEmpty()) }
    if (isNew) {
        var name by remember { mutableStateOf("") }
        var color by remember { mutableIntStateOf((GROUP_COLORS.indices.firstOrNull { index -> state.groups.none { it.color.toInt() == index } } ?: 0)) }
        val create = {
            engine.send { createGroup(listOf(tab.id), name, color.toUByte()) }
            onDismiss()
        }
        SheetTitle(stringResource(R.string.new_group))
        GroupName(name, { name = it }, Modifier.padding(horizontal = 16.dp), create)
        ColorChoice(color) { color = it }
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), Arrangement.End) {
            TextButton(onDismiss) { Text(stringResource(R.string.cancel)) }
            Button(create, Modifier.padding(start = 8.dp)) { Text(stringResource(R.string.create_group)) }
        }
    } else {
        SheetTitle(stringResource(R.string.add_to_group))
        val colors = ListItemDefaults.colors(containerColor = Color.Transparent)
        groups.forEach { group ->
            val count = state.tabs.count { it.group == group.id }
            ListItem(
                headlineContent = { Text(nameOf(group, count), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                supportingContent = if (group.name.isBlank()) null else ({ Text(pluralStringResource(R.plurals.tabs_in_group, count, count)) }),
                leadingContent = { Box(Modifier.size(24.dp), contentAlignment = Alignment.Center) { ColorDot(group, 16.dp) } },
                modifier = Modifier.clickable(role = Role.Button) {
                    engine.send { addToGroup(tab.id, group.id) }
                    onDismiss()
                },
                colors = colors,
            )
        }
        ListItem(
            headlineContent = { Text(stringResource(R.string.new_group)) },
            leadingContent = { Icon(Icons.Default.Add, null) },
            modifier = Modifier.clickable(role = Role.Button) { isNew = true },
            colors = colors,
        )
    }
}

val GROUP_ROW = 46.dp

/** Below a page of a group: the other pages of it, a tap away. */
@Composable
fun GroupStrip(engine: BrowserEngine, tab: ULong, group: TabGroup, tabs: List<TabSummary>, onOpenGroup: () -> Unit) = Row(
    Modifier.fillMaxWidth().height(GROUP_ROW).padding(horizontal = 4.dp).testTag(GROUP_STRIP),
    verticalAlignment = Alignment.CenterVertically,
) {
    val label = stringResource(R.string.open_group, nameOf(group, tabs.size))
    Box(
        Modifier.size(48.dp, GROUP_ROW).clickable(role = Role.Button, onClick = onOpenGroup).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { ColorDot(group, 16.dp) }
    val row = rememberLazyListState(tabs.indexOfFirst { it.id == tab }.coerceAtLeast(0))
    LaunchedEffect(tab, tabs.size) {
        val index = tabs.indexOfFirst { it.id == tab }
        val isSeen = row.layoutInfo.visibleItemsInfo.any { it.index == index && it.offset + it.size <= row.layoutInfo.viewportEndOffset }
        if (index >= 0 && !isSeen) row.animateScrollToItem(index)
    }
    LazyRow(Modifier.weight(1f), row, horizontalArrangement = Arrangement.spacedBy(2.dp)) {
        items(tabs, key = { it.id.toLong() }) { each ->
            val name = nameOf(each)
            Box(
                Modifier.size(44.dp, GROUP_ROW).selectable(each.id == tab, role = Role.Tab) { engine.send { activateTab(each.id) } }
                    .semantics { contentDescription = name },
                contentAlignment = Alignment.Center,
            ) {
                val ring = if (each.id == tab) Modifier.border(2.dp, colorOf(group), MaterialTheme.shapes.small) else Modifier
                Box(ring.padding(6.dp)) { SiteIcon(each.url.takeUnless { each.home }, each.title.orEmpty(), 22.dp) }
            }
        }
    }
    ActionButton(Icons.Default.Add, R.string.new_tab_in_group, { engine.send { newTabInGroup(group.id) } })
}

private const val MAX_NAME = 60
