package dev.rustbrowser.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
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
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.Warning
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
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.FindState
import dev.rustbrowser.ffi.LoadState
import dev.rustbrowser.ffi.Security
import dev.rustbrowser.ffi.Suggestion
import dev.rustbrowser.ffi.SuggestionKind
import dev.rustbrowser.ffi.TabInfo
import kotlin.math.abs

val TabInfo?.isLoading: Boolean
    get() = this?.state == LoadState.LOADING || this?.state == LoadState.INTERACTIVE

/** The address, tabs and menu. Swiping across it switches to the next tab. */
@Composable
fun Toolbar(
    tab: TabInfo?,
    tabCount: Int,
    engine: BrowserEngine,
    onEdit: () -> Unit,
    onSiteInfo: () -> Unit,
    onTabs: () -> Unit,
    onMenu: () -> Unit,
) {
    Row(
        Modifier.height(TOOLBAR_HEIGHT).padding(start = 8.dp).pointerInput(engine) {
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
        verticalAlignment = Alignment.CenterVertically,
    ) {
        AddressPill(tab, onEdit, onSiteInfo, Modifier.weight(1f))
        if (tab.isLoading) {
            ActionButton(Icons.Default.Close, R.string.stop, { engine.send { stop() } })
        } else {
            ActionButton(Icons.Default.Refresh, R.string.reload, { engine.send { reload() } }, enabled = tab?.url != null)
        }
        TabsButton(tabCount, onTabs)
        ActionButton(Icons.Default.MoreVert, R.string.menu, onMenu)
    }
}

@Composable
private fun AddressPill(tab: TabInfo?, onEdit: () -> Unit, onSiteInfo: () -> Unit, modifier: Modifier) {
    val private = tab?.private == true
    Surface(
        modifier = modifier.height(44.dp),
        shape = CircleShape,
        color = if (private) MaterialTheme.colorScheme.inverseSurface else MaterialTheme.colorScheme.surfaceContainerHigh,
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (tab?.url != null) {
                val (icon, label) = securityIcon(tab.security)
                IconButton(onClick = onSiteInfo) {
                    Icon(
                        icon,
                        contentDescription = stringResource(R.string.site_info) + ": " + stringResource(label),
                        modifier = Modifier.size(18.dp),
                        tint = if (tab.security.isBroken) MaterialTheme.colorScheme.error else LocalContentColor.current,
                    )
                }
            }
            val hint = stringResource(if (private) R.string.address_hint_private else R.string.address_hint)
            Box(
                Modifier.weight(1f).fillMaxSize()
                    .clickable(onClickLabel = stringResource(R.string.edit_address), onClick = onEdit)
                    .testTag(ADDRESS_BAR)
                    .semantics { contentDescription = tab?.url ?: hint }
                    .padding(start = if (tab?.url == null) 16.dp else 0.dp, end = 12.dp),
                contentAlignment = Alignment.CenterStart,
            ) {
                Text(tab?.url?.let(::shortAddress) ?: hint, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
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

@Composable
fun AddressField(text: TextFieldValue, onChange: (TextFieldValue) -> Unit, onSubmit: (String) -> Unit, onCancel: () -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    TextField(
        value = text,
        onValueChange = onChange,
        modifier = Modifier.fillMaxWidth().height(TOOLBAR_HEIGHT).testTag(ADDRESS_BAR).focusRequester(focus),
        placeholder = { Text(stringResource(R.string.address_hint), maxLines = 1) },
        trailingIcon = {
            ActionButton(Icons.Default.Close, if (text.text.isEmpty()) R.string.cancel else R.string.clear, {
                if (text.text.isEmpty()) onCancel() else onChange(TextFieldValue())
            })
        },
        singleLine = true,
        colors = TextFieldDefaults.colors(
            focusedContainerColor = Color.Transparent,
            unfocusedContainerColor = Color.Transparent,
            focusedIndicatorColor = Color.Transparent,
            unfocusedIndicatorColor = Color.Transparent,
        ),
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            keyboardType = KeyboardType.Uri,
            imeAction = ImeAction.Go,
        ),
        keyboardActions = KeyboardActions(
            onGo = { if (text.text.isBlank()) onCancel() else onSubmit(text.text) },
        ),
    )
}

/** Bookmarks and visited pages that match what is being typed, over the page. */
@Composable
fun Suggestions(
    text: String,
    engine: BrowserEngine,
    nearBottom: Boolean,
    onPick: (Suggestion) -> Unit,
    onEdit: (Suggestion) -> Unit,
    onDismiss: () -> Unit,
) {
    var suggestions by remember { mutableStateOf(emptyList<Suggestion>()) }
    // A slow answer to an earlier text is cancelled, and cannot replace a newer one.
    LaunchedEffect(text) { suggestions = engine.query { this.suggestions(text, SUGGESTIONS) } }
    Surface(Modifier.fillMaxSize().clickable(onClickLabel = stringResource(R.string.cancel), onClick = onDismiss)) {
        LazyColumn(
            Modifier.fillMaxSize(),
            // The best ones go next to the thumb and the text.
            reverseLayout = nearBottom,
            verticalArrangement = if (nearBottom) Arrangement.Bottom else Arrangement.Top,
        ) {
            items(suggestions, key = { it.url }) { suggestion ->
                ListItem(
                    headlineContent = {
                        Text(suggestion.title ?: suggestion.url, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    },
                    supportingContent = { Text(suggestion.url, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    leadingContent = {
                        if (suggestion.kind == SuggestionKind.BOOKMARK) {
                            Icon(Icons.Default.Star, stringResource(R.string.bookmark))
                        } else {
                            Icon(Icons.AutoMirrored.Filled.List, stringResource(R.string.history))
                        }
                    },
                    trailingContent = {
                        ActionButton(
                            if (nearBottom) Icons.Default.KeyboardArrowDown else Icons.Default.KeyboardArrowUp,
                            R.string.edit_address,
                            { onEdit(suggestion) },
                        )
                    },
                    modifier = Modifier.clickable { onPick(suggestion) },
                )
            }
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

val TOOLBAR_HEIGHT = 56.dp
private val SWIPE_DISTANCE = 48.dp
private const val SUGGESTIONS = 8u
