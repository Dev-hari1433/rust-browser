package dev.rustbrowser.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AssistChip
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.rustbrowser.BrowserApplication
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.FindState
import dev.rustbrowser.ffi.LoadState
import dev.rustbrowser.ffi.Security
import dev.rustbrowser.ffi.Suggestion
import dev.rustbrowser.ffi.SuggestionKind
import dev.rustbrowser.ffi.TabHistoryEntry
import dev.rustbrowser.ffi.TabInfo
import kotlin.math.abs
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

val TabInfo?.isLoading: Boolean
    get() = this?.state == LoadState.LOADING || this?.state == LoadState.INTERACTIVE

/** The address of the page, unless the start page covers it. */
val TabInfo?.shownUrl: String?
    get() = this?.takeUnless { it.home }?.url

val TabInfo?.canLeavePage: Boolean
    get() = this != null && (canGoBack || closesOnBack)

/** What the toolbar cannot do by itself. */
class ToolbarActions(
    val onEdit: () -> Unit,
    val onSiteInfo: () -> Unit,
    val onTabs: () -> Unit,
    val onMenu: () -> Unit,
)

/**
 * The address and the buttons, in one row if there is space for that and else in two.
 * Swiping across it switches to the next tab.
 */
@Composable
fun Toolbar(tab: TabInfo?, tabCount: Int, engine: BrowserEngine, actions: ToolbarActions) {
    BoxWithConstraints(
        Modifier.fillMaxWidth().pointerInput(engine) {
            var distance = 0f
            detectHorizontalDragGestures(
                onDragStart = { distance = 0f },
                onDragEnd = {
                    // Like turning pages: the next tab comes in from the right.
                    if (abs(distance) > SWIPE_DISTANCE.toPx()) engine.send { switchTab(forward = distance < 0) }
                },
            ) { change, amount ->
                change.consume()
                distance += amount
            }
        },
    ) {
        val pill = @Composable { modifier: Modifier -> AddressPill(tab, engine, actions, modifier) }
        val alignment = Alignment.CenterVertically
        if (maxWidth >= WIDE) {
            Row(Modifier.height(TOOLBAR_HEIGHT).padding(horizontal = 8.dp), verticalAlignment = alignment) {
                NavigationButtons(tab, engine)
                pill(Modifier.weight(1f).padding(horizontal = 8.dp))
                TabButtons(tab, tabCount, engine, actions)
            }
        } else {
            Column {
                Row(Modifier.height(TOOLBAR_HEIGHT).padding(horizontal = 8.dp), verticalAlignment = alignment) {
                    pill(Modifier.weight(1f))
                }
                Row(Modifier.fillMaxWidth(), Arrangement.SpaceEvenly, alignment) {
                    NavigationButtons(tab, engine)
                    TabButtons(tab, tabCount, engine, actions)
                }
            }
        }
    }
}

@Composable
private fun NavigationButtons(tab: TabInfo?, engine: BrowserEngine) {
    HistoryButton(Icons.AutoMirrored.Filled.ArrowBack, R.string.back, engine, tab.canLeavePage) {
        engine.send { goBack() }
    }
    HistoryButton(Icons.AutoMirrored.Filled.ArrowForward, R.string.forward, engine, tab?.canGoForward == true) {
        engine.send { goForward() }
    }
    ActionButton(Icons.Default.Home, R.string.home, { engine.send { goHome() } })
}

@Composable
private fun TabButtons(tab: TabInfo?, tabCount: Int, engine: BrowserEngine, actions: ToolbarActions) {
    if (tab?.private == true) {
        IconButton({ engine.send { burn(privateOnly = true) } }) {
            Icon(painterResource(R.drawable.ic_burn), stringResource(R.string.burn_private))
        }
    }
    TabsButton(tabCount, actions.onTabs)
    ActionButton(Icons.Default.MoreVert, R.string.menu, actions.onMenu)
}

/** Holding it shows where the tab has been, even if this button itself leads nowhere. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun HistoryButton(icon: ImageVector, @StringRes label: Int, engine: BrowserEngine, enabled: Boolean, onClick: () -> Unit) {
    var entries by remember { mutableStateOf(emptyList<TabHistoryEntry>()) }
    val scope = rememberCoroutineScope()
    Box(
        Modifier.size(48.dp).clip(CircleShape)
            .combinedClickable(
                role = Role.Button,
                onClick = { if (enabled) onClick() },
                onLongClickLabel = stringResource(R.string.tab_history),
                onLongClick = { scope.launch { entries = engine.query { tabHistory() } } },
            )
            .semantics { if (!enabled) disabled() },
        contentAlignment = Alignment.Center,
    ) {
        val color = LocalContentColor.current
        Icon(icon, stringResource(label), tint = if (enabled) color else color.copy(alpha = 0.38f))
        DropdownMenu(entries.isNotEmpty(), { entries = emptyList() }) {
            entries.forEach { entry ->
                DropdownMenuItem(
                    text = {
                        Text(entry.title?.ifBlank { null } ?: shortAddress(entry.url), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    },
                    leadingIcon = { if (entry.steps == 0) Icon(Icons.Default.Check, stringResource(R.string.current_page)) },
                    enabled = entry.steps != 0,
                    onClick = {
                        entries = emptyList()
                        engine.send { goBy(entry.steps) }
                    },
                )
            }
        }
    }
}

@Composable
private fun AddressPill(tab: TabInfo?, engine: BrowserEngine, actions: ToolbarActions, modifier: Modifier) {
    val url = tab.shownUrl
    Surface(modifier.height(44.dp), shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHigh) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (tab != null && url != null) {
                val (icon, label) = if (tab.offline) {
                    painterResource(R.drawable.ic_save) to R.string.saved_copy
                } else {
                    val (vector, label) = securityIcon(tab.security)
                    rememberVectorPainter(vector) to label
                }
                IconButton(onClick = actions.onSiteInfo) {
                    Icon(
                        icon,
                        contentDescription = stringResource(R.string.site_info) + ": " + stringResource(label),
                        modifier = Modifier.size(18.dp),
                        tint = if (tab.security.isBroken) MaterialTheme.colorScheme.error else LocalContentColor.current,
                    )
                }
            }
            val hint = stringResource(if (tab?.private == true) R.string.address_hint_private else R.string.address_hint)
            Box(
                Modifier.weight(1f).fillMaxSize()
                    .clickable(onClickLabel = stringResource(R.string.edit_address), onClick = actions.onEdit)
                    .testTag(ADDRESS_BAR)
                    .semantics { contentDescription = url ?: hint }
                    .padding(start = if (url == null) 16.dp else 0.dp, end = 8.dp),
                contentAlignment = Alignment.CenterStart,
            ) {
                Text(url?.let(::shortAddress) ?: hint, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            if (tab != null && url != null) {
                ShieldIndicator(tab, actions.onSiteInfo)
                if (tab.isLoading) {
                    ActionButton(Icons.Default.Close, R.string.stop, { engine.send { stop() } })
                } else {
                    ActionButton(Icons.Default.Refresh, R.string.reload, { engine.send { reload() } })
                }
            }
        }
    }
}

/** How many ads and trackers the page wanted, or that the shield is down for it. */
@Composable
private fun ShieldIndicator(tab: TabInfo, onClick: () -> Unit) {
    val blocked = tab.blockedOnPage.toInt()
    val label = if (tab.shieldEnabled) {
        pluralStringResource(R.plurals.blocked_on_page, blocked, blocked)
    } else {
        stringResource(R.string.shield_down)
    }
    Row(
        Modifier.height(44.dp).clickable(role = Role.Button, onClick = onClick)
            .clearAndSetSemantics { contentDescription = label }.testTag(SHIELD_INDICATOR).padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        val color = if (tab.shieldEnabled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline
        Icon(painterResource(R.drawable.ic_shield), null, Modifier.size(18.dp), tint = color)
        if (tab.shieldEnabled && blocked > 0) {
            Text(if (blocked > 99) "99+" else "$blocked", Modifier.padding(start = 2.dp), fontSize = 12.sp)
        }
    }
}

private val Security.isBroken
    get() = this == Security.CERTIFICATE_ERROR || this == Security.CERTIFICATE_BYPASSED

private fun securityIcon(security: Security) = when (security) {
    Security.SECURE -> Icons.Default.Lock to R.string.secure
    Security.INSECURE -> Icons.Default.Warning to R.string.not_secure
    Security.CERTIFICATE_ERROR, Security.CERTIFICATE_BYPASSED -> Icons.Default.Warning to R.string.certificate_invalid
    Security.NONE -> Icons.AutoMirrored.Filled.List to R.string.security_unknown
}

/** The site's name says where you are; the rest of the address mostly does not. */
internal fun shortAddress(url: String): String {
    val afterScheme = url.substringAfter("://", missingDelimiterValue = "")
    val host = afterScheme.takeWhile { it != '/' && it != '?' && it != '#' }.substringAfterLast('@')
    return host.removePrefix("www.").ifEmpty { url }
}

@Composable
private fun TabsButton(count: Int, onClick: () -> Unit) {
    val label = stringResource(R.string.show_tabs, count)
    IconButton(onClick = onClick, modifier = Modifier.testTag(TABS_BUTTON).semantics { contentDescription = label }) {
        Surface(
            Modifier.size(22.dp),
            shape = RoundedCornerShape(6.dp),
            color = Color.Transparent,
            border = BorderStroke(2.dp, LocalContentColor.current),
        ) {
            Box(contentAlignment = Alignment.Center) {
                Text(if (count > 99) ":D" else "$count", fontSize = 11.sp, lineHeight = 11.sp)
            }
        }
    }
}

@Composable
fun LoadProgress(tab: TabInfo?) {
    // The space stays reserved, so that the page does not jump.
    Box(Modifier.fillMaxWidth().height(3.dp)) {
        if (tab != null && tab.isLoading) {
            LinearProgressIndicator(
                progress = { tab.progress.toInt() / 100f },
                modifier = Modifier.fillMaxWidth().testTag(PROGRESS),
            )
        }
    }
}

// --- Typing an address ---

/** What is being typed, and the search engine that was chosen for it, if any. */
data class Draft(val text: TextFieldValue, val searchEngine: String? = null)

@Composable
fun AddressField(draft: Draft, onChange: (Draft) -> Unit, onSubmit: (Draft) -> Unit, onCancel: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val text = draft.text.text
    val hint = draft.searchEngine?.let { stringResource(R.string.search_with, it) } ?: stringResource(R.string.address_hint)
    TextField(
        value = draft.text,
        onValueChange = { onChange(draft.copy(text = it)) },
        modifier = Modifier.fillMaxWidth().height(TOOLBAR_HEIGHT).testTag(ADDRESS_BAR).focusRequester(focus),
        placeholder = { Text(hint, maxLines = 1) },
        trailingIcon = {
            ActionButton(Icons.Default.Close, if (text.isEmpty()) R.string.cancel else R.string.clear, {
                if (text.isEmpty()) onCancel() else onChange(draft.copy(text = TextFieldValue()))
            })
        },
        singleLine = true,
        colors = TextFieldDefaults.colors(
            focusedContainerColor = Color.Transparent,
            unfocusedContainerColor = Color.Transparent,
            focusedIndicatorColor = Color.Transparent,
            unfocusedIndicatorColor = Color.Transparent,
        ),
        keyboardOptions = ADDRESS_KEYBOARD.copy(imeAction = ImeAction.Go),
        keyboardActions = KeyboardActions(onGo = { if (text.isBlank()) onCancel() else onSubmit(draft) }),
    )
}

/**
 * Covers the page while an address is typed: search engines, what to do with the address
 * of the page, and bookmarks, visited pages and searches that match.
 */
@Composable
fun Suggestions(
    draft: Draft,
    tab: TabInfo?,
    engine: BrowserEngine,
    nearBottom: Boolean,
    onChange: (Draft) -> Unit,
    onSubmit: (Draft) -> Unit,
    onDismiss: () -> Unit,
) {
    val typed = draft.text.text
    val url = tab.shownUrl
    val private = tab?.private == true
    // The address of this page is no search for others.
    val text = if (typed == url) "" else typed.trim()
    var suggestions by remember { mutableStateOf(emptyList<Suggestion>()) }
    var searches by remember { mutableStateOf(emptyList<String>()) }
    // A slow answer to an earlier text is cancelled, and cannot replace a newer one.
    LaunchedEffect(text) { suggestions = engine.query { this.suggestions(text, SUGGESTIONS) } }
    LaunchedEffect(text, private) {
        searches = emptyList()
        // Not for every letter: this asks the search engine, if the user allowed it.
        delay(SEARCH_DELAY_MS)
        searches = engine.query { searchSuggestions(text, private) }
    }
    val tools = @Composable {
        SearchEngineChips(
            engine, draft.searchEngine,
            onPick = { name ->
                if (text.isEmpty()) {
                    // For what comes next. A second tap takes it back.
                    onChange(Draft(TextFieldValue(), name.takeIf { it != draft.searchEngine }))
                } else {
                    onSubmit(draft.copy(searchEngine = name))
                }
            },
            Modifier.padding(horizontal = 8.dp),
        )
        AddressTools(
            url.takeIf { typed == url || typed.isEmpty() }, engine,
            onCopied = onDismiss,
            onPaste = { onSubmit(Draft(TextFieldValue(it))) },
        )
    }
    // Not `clickable`, which would turn everything in here into one button for screen readers.
    // They can cancel with the button in the text field.
    Surface(Modifier.fillMaxSize().pointerInput(onDismiss) { detectTapGestures { onDismiss() } }) {
        Column {
            if (!nearBottom) tools()
            LazyColumn(
                Modifier.weight(1f).fillMaxWidth(),
                // The best ones go next to the thumb and the text.
                reverseLayout = nearBottom,
                verticalArrangement = if (nearBottom) Arrangement.Bottom else Arrangement.Top,
            ) {
                items(suggestions, key = { it.url }) { suggestion ->
                    SuggestionItem(
                        suggestion.title ?: suggestion.url, suggestion.url,
                        icon = {
                            if (suggestion.kind == SuggestionKind.BOOKMARK) {
                                Icon(Icons.Default.Star, stringResource(R.string.bookmark))
                            } else {
                                Icon(painterResource(R.drawable.ic_history), stringResource(R.string.history))
                            }
                        },
                        nearBottom,
                        onPick = { onSubmit(Draft(TextFieldValue(suggestion.url))) },
                        onEdit = { onChange(Draft(editable(suggestion.url, selectAll = false))) },
                    )
                }
                items(searches, key = { "search:$it" }) { search ->
                    SuggestionItem(
                        search, null,
                        icon = { Icon(Icons.Default.Search, stringResource(R.string.search)) },
                        nearBottom,
                        onPick = { onSubmit(draft.copy(text = TextFieldValue(search))) },
                        onEdit = { onChange(draft.copy(text = editable(search, selectAll = false))) },
                    )
                }
            }
            if (nearBottom) tools()
        }
    }
}

@Composable
private fun SuggestionItem(
    title: String,
    details: String?,
    icon: @Composable () -> Unit,
    nearBottom: Boolean,
    onPick: () -> Unit,
    onEdit: () -> Unit,
) = ListItem(
    headlineContent = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
    supportingContent = details?.let { { Text(it, maxLines = 1, overflow = TextOverflow.Ellipsis) } },
    leadingContent = icon,
    trailingContent = {
        val arrow = if (nearBottom) Icons.Default.KeyboardArrowDown else Icons.Default.KeyboardArrowUp
        ActionButton(arrow, R.string.edit_address, onEdit)
    },
    modifier = Modifier.clickable(onClick = onPick),
)

/** Copies or shares the address of the page, or opens the one that was copied. */
@Composable
private fun AddressTools(url: String?, engine: BrowserEngine, onCopied: () -> Unit, onPaste: (String) -> Unit) {
    val context = LocalContext.current
    val device = (context.applicationContext as BrowserApplication).device
    val copied = stringResource(R.string.address_copied)
    Row(Modifier.padding(horizontal = 8.dp), Arrangement.spacedBy(8.dp)) {
        if (url != null) {
            AssistChip(
                onClick = {
                    device.copy(url)
                    // The message would cover what else is here.
                    onCopied()
                    engine.showMessage(copied)
                },
                label = { Text(stringResource(R.string.copy)) },
                leadingIcon = { Icon(painterResource(R.drawable.ic_copy), null, Modifier.size(18.dp)) },
            )
            AssistChip(
                onClick = { ExternalApps.share(context, url) },
                label = { Text(stringResource(R.string.share)) },
                leadingIcon = { Icon(Icons.Default.Share, null, Modifier.size(18.dp)) },
            )
        }
        val canPaste = remember { device.hasClipboardText() }
        if (canPaste) {
            AssistChip(
                onClick = { device.clipboardText()?.trim()?.takeIf(String::isNotEmpty)?.let(onPaste) },
                label = { Text(stringResource(R.string.paste_and_go)) },
            )
        }
    }
}

fun editable(text: String, selectAll: Boolean) =
    TextFieldValue(text, selection = if (selectAll) TextRange(0, text.length) else TextRange(text.length))

// --- Find in page ---

@Composable
fun FindBar(engine: BrowserEngine, result: FindState?, onClose: () -> Unit) {
    var text by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    Row(Modifier.height(TOOLBAR_HEIGHT), verticalAlignment = Alignment.CenterVertically) {
        TextField(
            value = text,
            onValueChange = {
                text = it
                engine.send { find(it) }
            },
            modifier = Modifier.weight(1f).testTag(FIND_FIELD).focusRequester(focus),
            placeholder = { Text(stringResource(R.string.find_in_page), maxLines = 1) },
            singleLine = true,
            colors = TextFieldDefaults.colors(
                focusedContainerColor = Color.Transparent,
                unfocusedContainerColor = Color.Transparent,
                focusedIndicatorColor = Color.Transparent,
                unfocusedIndicatorColor = Color.Transparent,
            ),
            keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Search),
            keyboardActions = KeyboardActions(onSearch = { engine.send { findNext(true) } }),
        )
        if (result != null && text.isNotEmpty()) {
            Text(stringResource(R.string.find_count, result.current.toInt(), result.total.toInt()))
        }
        val found = result != null && result.total > 0u
        ActionButton(Icons.Default.KeyboardArrowUp, R.string.find_previous, { engine.send { findNext(false) } }, found)
        ActionButton(Icons.Default.KeyboardArrowDown, R.string.find_next, { engine.send { findNext(true) } }, found)
        ActionButton(Icons.Default.Close, R.string.close, onClose)
    }
}

val ADDRESS_KEYBOARD = KeyboardOptions(
    capitalization = KeyboardCapitalization.None,
    autoCorrectEnabled = false,
    keyboardType = KeyboardType.Uri,
)
private val TOOLBAR_HEIGHT = 56.dp
/** From here on, everything fits into one row. */
private val WIDE = 600.dp
private const val SEARCH_DELAY_MS = 200L
private val SWIPE_DISTANCE = 48.dp
private const val SUGGESTIONS = 8u
