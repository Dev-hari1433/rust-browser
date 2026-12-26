package dev.rustbrowser.ui

import android.net.Uri
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ArrowForward
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AssistChip
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.disabled
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.rustbrowser.R
import dev.rustbrowser.device.Clipboard
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.FindState
import dev.rustbrowser.ffi.SearchEngine
import dev.rustbrowser.ffi.Security
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.Suggestion
import dev.rustbrowser.ffi.SuggestionKind
import dev.rustbrowser.ffi.TabHistoryEntry
import dev.rustbrowser.ffi.TabInfo
import dev.rustbrowser.ffi.TabSummary
import dev.rustbrowser.ffi.ToolbarShortcut
import kotlin.math.abs
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The address of the page, unless the start page covers it. */
val TabInfo?.shownUrl: String?
    get() = this?.takeUnless { it.home }?.url

val TabInfo?.canLeavePage: Boolean
    get() = this != null && (canGoBack || closesOnBack)

/** What the bars cannot do by themselves. */
@Immutable
class ToolbarActions(
    val onEdit: () -> Unit,
    /** Starts typing with an empty field. */
    val onSearch: () -> Unit,
    /** Behind the padlock. */
    val onSiteInfo: () -> Unit,
    val onShields: () -> Unit,
    val onTabs: () -> Unit,
    val onBookmarks: () -> Unit,
    /** Adds a bookmark for the page, or changes the one there is. */
    val onBookmark: () -> Unit,
    val onVoice: () -> Unit,
    val onCustomizeHome: () -> Unit,
    val onMenu: () -> Unit,
)

/** What the user chose for the bars. */
@Immutable
data class BarChoices(val shortcut: ToolbarShortcut, val bottomBar: Boolean, val homeButton: Boolean, val pinNavigation: Boolean) {
    constructor(settings: Settings?) : this(
        settings?.toolbarShortcut ?: ToolbarShortcut.OFF,
        bottomBar = settings?.bottomToolbar != false,
        homeButton = settings?.homeButton != false,
        pinNavigation = settings?.pinNavigation == true,
    )
}

val ADDRESS_ROW = 56.dp
val BUTTON_ROW = 52.dp

/** Whether there is space for everything in one row. */
fun isWide(width: Dp) = width >= 600.dp

/** The address with the shields, and in a [wide] window everything else next to it. */
@Composable
fun AddressBar(
    tab: TabInfo?,
    tabs: List<TabSummary>,
    engine: BrowserEngine,
    choices: BarChoices,
    wide: Boolean,
    actions: ToolbarActions,
) = Row(
    Modifier.fillMaxWidth().height(ADDRESS_ROW).padding(start = 8.dp, end = 4.dp),
    verticalAlignment = Alignment.CenterVertically,
) {
    if (wide) NavigationButtons(tab, engine)
    SwipedAddress(tab, tabs, engine, actions, Modifier.weight(1f))
    if (tab != null && tab.shownUrl != null) ShieldIndicator(tab, actions.onShields)
    ShortcutButton(choices.shortcut, tab, engine, actions)
    if (wide) {
        if (choices.homeButton) HomeButton(engine, actions)
        ActionButton(painterResource(R.drawable.ic_bookmarks), R.string.bookmarks, actions.onBookmarks)
    }
    if (wide || !choices.bottomBar) {
        TabsButton(tab, tabs.size, engine, actions.onTabs)
        ActionButton(Icons.Default.MoreVert, R.string.menu, actions.onMenu)
    }
    if (!wide && choices.bottomBar && choices.shortcut == ToolbarShortcut.OFF) Spacer(Modifier.width(4.dp))
}

/** Below the page, where a thumb reaches it. Searching is in the middle of it. */
@Composable
fun ButtonBar(tab: TabInfo?, tabCount: Int, engine: BrowserEngine, choices: BarChoices, actions: ToolbarActions) = Row(
    Modifier.fillMaxWidth().height(BUTTON_ROW).padding(horizontal = 4.dp).testTag(BUTTON_BAR),
    Arrangement.SpaceEvenly, Alignment.CenterVertically,
) {
    if (choices.pinNavigation) NavigationButtons(tab, engine)
    if (choices.homeButton) HomeButton(engine, actions)
    ActionButton(painterResource(R.drawable.ic_bookmarks), R.string.bookmarks, actions.onBookmarks)
    SearchButton(actions.onSearch)
    TabsButton(tab, tabCount, engine, actions.onTabs)
    ActionButton(Icons.Default.MoreVert, R.string.menu, actions.onMenu)
}

@Composable
private fun NavigationButtons(tab: TabInfo?, engine: BrowserEngine) {
    HistoryButton(Icons.AutoMirrored.Filled.ArrowBack, R.string.back, engine, tab.canLeavePage) {
        engine.send { goBack() }
    }
    HistoryButton(Icons.AutoMirrored.Filled.ArrowForward, R.string.forward, engine, tab?.canGoForward == true) {
        engine.send { goForward() }
    }
}

/** Holding it leads to what the start page looks like. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun HomeButton(engine: BrowserEngine, actions: ToolbarActions) = Box(
    Modifier.size(48.dp).clip(CircleShape).combinedClickable(
        role = Role.Button, onClick = { engine.send { goHome() } },
        onLongClickLabel = stringResource(R.string.customize_start_page), onLongClick = actions.onCustomizeHome,
    ),
    contentAlignment = Alignment.Center,
) { Icon(Icons.Default.Home, stringResource(R.string.home)) }

/** The most used button, and the only one with a shape. */
@Composable
private fun SearchButton(onClick: () -> Unit) {
    val label = stringResource(R.string.quick_search)
    Box(
        Modifier.size(width = 60.dp, height = 48.dp).clickable(
            interactionSource = null, indication = null, role = Role.Button, onClick = onClick,
        ).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Surface(
            Modifier.size(width = 56.dp, height = 36.dp),
            shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHigh,
        ) {
            Box(contentAlignment = Alignment.Center) {
                Icon(Icons.Default.Search, null, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.primary)
            }
        }
    }
}

/** The one button next to the address that the user chooses. */
@Composable
private fun ShortcutButton(shortcut: ToolbarShortcut, tab: TabInfo?, engine: BrowserEngine, actions: ToolbarActions) {
    val context = LocalContext.current
    val url = tab.shownUrl
    when (shortcut) {
        ToolbarShortcut.OFF -> Unit
        ToolbarShortcut.NEW_TAB -> ActionButton(Icons.Default.Add, R.string.new_tab, { engine.send { newTab(tab?.private == true) } })
        ToolbarShortcut.SHARE ->
            ActionButton(Icons.Default.Share, R.string.share_page, { if (url != null) ExternalApps.share(context, url) }, enabled = url != null)
        ToolbarShortcut.BOOKMARK -> ActionButton(
            painterResource(if (tab?.bookmarked == true) R.drawable.ic_star else R.drawable.ic_star_outline),
            if (tab?.bookmarked == true) R.string.edit_bookmark else R.string.add_bookmark, actions.onBookmark, enabled = url != null,
        )
        ToolbarShortcut.VOICE -> ActionButton(painterResource(R.drawable.ic_mic), R.string.voice_search, actions.onVoice)
    }
}

@get:StringRes
val ToolbarShortcut.label: Int
    get() = when (this) {
        ToolbarShortcut.OFF -> R.string.off
        ToolbarShortcut.NEW_TAB -> R.string.new_tab
        ToolbarShortcut.SHARE -> R.string.share
        ToolbarShortcut.BOOKMARK -> R.string.bookmark
        ToolbarShortcut.VOICE -> R.string.voice_search
    }

/** Holding it shows where the tab has been, even if this button itself leads nowhere. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun HistoryButton(
    icon: ImageVector,
    @StringRes label: Int,
    engine: BrowserEngine,
    enabled: Boolean,
    onPicked: () -> Unit = {},
    onClick: () -> Unit,
) {
    var entries by remember { mutableStateOf(emptyList<TabHistoryEntry>()) }
    val scope = rememberCoroutineScope()
    Box(
        Modifier.size(48.dp).clip(CircleShape)
            .combinedClickable(
                role = Role.Button,
                onClick = { if (enabled) onClick() },
                onLongClickLabel = stringResource(R.string.tab_history),
                onLongClick = { scope.launch { entries = engine.ask(emptyList()) { tabHistory() } } },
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
                        onPicked()
                    },
                )
            }
        }
    }
}

// --- The address ---

/** Swiping across it turns to the next tab, whose address comes along with the finger. */
@Composable
private fun SwipedAddress(
    tab: TabInfo?,
    tabs: List<TabSummary>,
    engine: BrowserEngine,
    actions: ToolbarActions,
    modifier: Modifier,
) {
    val index = tabs.indexOfFirst { it.id == tab?.id }
    val previous = tabs.getOrNull(index - 1).takeIf { index > 0 }
    val next = tabs.getOrNull(index + 1).takeIf { index >= 0 }
    val scope = rememberCoroutineScope()
    // A new one for every tab, so that its address is in place at once.
    val offset = remember(tab?.id) { Animatable(0f) }
    var width by remember { mutableIntStateOf(0) }
    val haptic = LocalHapticFeedback.current
    Box(
        modifier.clip(CircleShape).onSizeChanged { width = it.width }
            .pointerInput(offset, previous?.id, next?.id) {
                fun neighbour(at: Float) = if (at > 0) previous else next
                detectHorizontalDragGestures(
                    onDragCancel = { scope.launch { offset.animateTo(0f) } },
                    onDragEnd = {
                        scope.launch {
                            val at = offset.value
                            if (abs(at) > SWIPE_DISTANCE.toPx() && neighbour(at) != null) {
                                haptic.performHapticFeedback(HapticFeedbackType.TextHandleMove)
                                offset.animateTo(if (at > 0) width.toFloat() else -width.toFloat(), tween(SWIPE_MS))
                                // Like turning pages: the next tab comes in from the right.
                                engine.send { switchTab(forward = at < 0) }
                            } else {
                                offset.animateTo(0f)
                            }
                        }
                    },
                ) { change, amount ->
                    change.consume()
                    scope.launch {
                        val free = offset.value + amount
                        // There is nothing on that side, and that can be felt.
                        offset.snapTo(if (neighbour(free) != null) free.coerceIn(-width.toFloat(), width.toFloat()) else offset.value + amount / 6)
                    }
                }
            },
    ) {
        AddressPill(tab, engine, actions, Modifier.fillMaxWidth().graphicsLayer { translationX = offset.value })
        val isMoving by remember(offset) { derivedStateOf { offset.value != 0f } }
        if (isMoving) {
            if (previous != null) NeighbourPill(previous, Modifier.graphicsLayer { translationX = offset.value - width })
            if (next != null) NeighbourPill(next, Modifier.graphicsLayer { translationX = offset.value + width })
        }
    }
}

@Composable
private fun NeighbourPill(tab: TabSummary, modifier: Modifier) = Surface(
    modifier.fillMaxWidth().height(PILL_HEIGHT).clearAndSetSemantics {},
    shape = CircleShape, color = MaterialTheme.colorScheme.surfaceContainerHighest,
) {
    Row(Modifier.padding(horizontal = 12.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
        SiteIcon(tab.url.takeUnless { tab.home }, tab.title.orEmpty(), 22.dp)
        Text(nameOf(tab), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** What to call a tab. */
@Composable
fun nameOf(tab: TabSummary): String =
    if (tab.home) stringResource(R.string.new_tab)
    else tab.title?.takeIf(String::isNotBlank) ?: tab.url?.let(::shortAddress) ?: stringResource(R.string.new_tab)

@Composable
private fun AddressPill(tab: TabInfo?, engine: BrowserEngine, actions: ToolbarActions, modifier: Modifier) {
    val url = tab.shownUrl
    Surface(modifier.height(PILL_HEIGHT), shape = CircleShape, color = pillColor(tab)) {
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
                        modifier = Modifier.size(16.dp),
                        tint = if (tab.security.isBroken) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            val hint = stringResource(if (tab?.private == true) R.string.address_hint_private else R.string.address_hint)
            Box(
                Modifier.weight(1f).fillMaxSize()
                    .clickable(onClickLabel = stringResource(R.string.edit_address), onClick = actions.onEdit)
                    .testTag(ADDRESS_BAR)
                    .semantics { contentDescription = url ?: hint }
                    .padding(start = if (url == null) 16.dp else 0.dp, end = 4.dp),
                contentAlignment = Alignment.CenterStart,
            ) {
                val quiet = MaterialTheme.colorScheme.onSurfaceVariant
                if (url == null) {
                    Text(hint, color = quiet, maxLines = 1, overflow = TextOverflow.Ellipsis)
                } else {
                    Address(url, tab?.domain.orEmpty(), quiet)
                }
            }
        }
    }
}

/** On the start page, the landscape shows through. */
@Composable
private fun pillColor(tab: TabInfo?) = if (tab?.home == true) MaterialTheme.brand.glass else MaterialTheme.colorScheme.surfaceContainerHigh

/** Whatever has to be left out, it is never the end of the name, which says whose site it is. */
@Composable
private fun Address(url: String, domain: String, quiet: Color) {
    val (site, path) = remember(url, domain, quiet) { siteAndPath(highlighted(url, domain, quiet)) }
    Row {
        Text(site, maxLines = 1, softWrap = false, overflow = if (path == null) TextOverflow.Ellipsis else TextOverflow.StartEllipsis)
        if (!path.isNullOrEmpty()) Text(path, Modifier.weight(1f, fill = false), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

/** What stands up to the end of the bold part, and the rest. Null for an address without a name. */
internal fun siteAndPath(text: AnnotatedString): Pair<AnnotatedString, AnnotatedString?> {
    val end = text.spanStyles.firstOrNull { it.item.fontWeight != null }?.end ?: return text to null
    return text.subSequence(0, end) to text.subSequence(end, text.length)
}

/**
 * The address without what says nothing, and with the part in bold that says whose site it is:
 * everything around that can be made to look like another site.
 */
internal fun highlighted(url: String, domain: String, quiet: Color): AnnotatedString {
    val text = url.substringAfter("://").removePrefix("www.").removeSuffix("/")
    val host = text.takeWhile { it != '/' && it != '?' && it != '#' }
    // With its port, but without what looks like a name in front of an @.
    val end = host.lastIndexOf(domain).takeIf { it >= 0 && domain.isNotEmpty() }?.plus(domain.length)
        ?: return AnnotatedString(text)
    return buildAnnotatedString {
        withStyle(SpanStyle(color = quiet)) { append(text.substring(0, end - domain.length)) }
        withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) { append(domain) }
        withStyle(SpanStyle(color = quiet)) { append(text.substring(end)) }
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
    val colors = MaterialTheme.colorScheme
    Box(
        Modifier.size(48.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onClick)
            .testTag(SHIELD_INDICATOR).clearAndSetSemantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        if (tab.shieldEnabled) {
            Icon(painterResource(R.drawable.ic_shield), null, Modifier.size(26.dp), tint = colors.primary)
        } else {
            Icon(painterResource(R.drawable.ic_shield_off), null, Modifier.size(24.dp), tint = colors.outline)
        }
        if (tab.shieldEnabled && blocked > 0) {
            // With a rim, so that it stands apart from the shield behind it.
            Surface(
                Modifier.align(Alignment.TopEnd).padding(top = 5.dp, end = 2.dp).heightIn(min = 17.dp).widthIn(min = 17.dp),
                shape = CircleShape, color = colors.onSurface, contentColor = colors.surface, border = BorderStroke(1.5.dp, colors.surface),
            ) {
                Box(Modifier.padding(horizontal = 4.5.dp), contentAlignment = Alignment.Center) {
                    Text(
                        if (blocked > 99) "99+" else "$blocked", fontSize = 10.sp, lineHeight = 12.sp,
                        fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.labelSmall.counting,
                    )
                }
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
    Security.NONE -> Icons.Default.Info to R.string.security_unknown
}

/** The site's name says where you are; the rest of the address mostly does not. */
internal fun shortAddress(url: String): String {
    val afterScheme = url.substringAfter("://", missingDelimiterValue = "")
    val host = afterScheme.takeWhile { it != '/' && it != '?' && it != '#' }.substringAfterLast('@')
    return host.removePrefix("www.").ifEmpty { url }
}

/** Holding it saves the way through the tab switcher. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun TabsButton(tab: TabInfo?, count: Int, engine: BrowserEngine, onClick: () -> Unit) {
    val label = stringResource(R.string.show_tabs, count)
    var menu by remember { mutableStateOf(false) }

    @Composable
    fun Item(@StringRes text: Int, action: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(text)) },
        onClick = {
            menu = false
            action()
        },
    )
    Box(
        Modifier.size(48.dp).clip(CircleShape)
            .combinedClickable(
                role = Role.Button, onClick = onClick,
                onLongClickLabel = stringResource(R.string.tab_actions), onLongClick = { menu = true },
            )
            .testTag(TABS_BUTTON).semantics { contentDescription = label },
        contentAlignment = Alignment.Center,
    ) {
        Surface(
            Modifier.size(22.dp),
            shape = RoundedCornerShape(7.dp),
            color = Color.Transparent,
            border = BorderStroke(1.8.dp, LocalContentColor.current),
        ) {
            Box(contentAlignment = Alignment.Center) {
                Text(
                    if (count > 99) ":D" else "$count", fontSize = if (count > 9) 10.sp else 12.sp,
                    lineHeight = 12.sp, fontWeight = FontWeight.SemiBold,
                )
            }
        }
        DropdownMenu(menu, { menu = false }) {
            Item(R.string.new_tab) { engine.send { newTab(false) } }
            Item(R.string.new_private_tab) { engine.send { newTab(true) } }
            if (tab != null) Item(R.string.close_tab) { engine.send { closeTabById(tab.id) } }
        }
    }
}

/** A line along the edge of the bar. It lies over the page, which so never moves. */
@Composable
fun LoadProgress(tab: TabInfo?, modifier: Modifier = Modifier) {
    if (tab?.loading != true) return
    val progress by animateFloatAsState(tab.progress.toInt().coerceAtLeast(4) / 100f, label = "progress")
    val colors = MaterialTheme.brand.ember
    val value = tab.progress.toInt() / 100f
    Canvas(
        modifier.fillMaxWidth().height(2.5.dp).testTag(PROGRESS)
            .semantics { progressBarRangeInfo = ProgressBarRangeInfo(value, 0f..1f) },
    ) {
        val end = size.width * progress
        drawRoundRect(
            Brush.horizontalGradient(colors, endX = end.coerceAtLeast(1f)),
            size = size.copy(width = end), cornerRadius = CornerRadius(size.height / 2),
        )
    }
}

// --- Typing an address ---

/** What is being typed, and the search engine that was chosen for it, if any. */
data class Draft(val text: TextFieldValue, val searchEngine: String? = null)

@Composable
fun AddressField(
    draft: Draft,
    engine: BrowserEngine,
    settings: Settings?,
    private: Boolean,
    onChange: (Draft) -> Unit,
    onGo: () -> Unit,
    onCancel: () -> Unit,
    onVoice: () -> Unit,
    onScan: () -> Unit,
) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    val text = draft.text.text
    val hint = draft.searchEngine?.let { stringResource(R.string.search_with, it) }
        ?: stringResource(if (private) R.string.address_hint_private else R.string.address_hint)
    val engines = stored(engine, emptyList<SearchEngine>()) { searchEngines() }
    val usual = settings?.let { it.privateSearchName.takeIf { private } ?: it.searchName }
    TextField(
        value = draft.text,
        onValueChange = { onChange(draft.copy(text = it)) },
        modifier = Modifier.fillMaxWidth().height(ADDRESS_ROW).testTag(ADDRESS_BAR).focusRequester(focus),
        placeholder = { Text(hint, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        leadingIcon = {
            val used = engines.value.firstOrNull { it.name == (draft.searchEngine ?: usual) }
            if (used != null) SiteIcon(used.template, used.name, 24.dp)
        },
        trailingIcon = {
            Row {
                if (text.isEmpty()) {
                    ActionButton(painterResource(R.drawable.ic_mic), R.string.voice_search, onVoice)
                    ActionButton(painterResource(R.drawable.ic_qr), R.string.scan_code, onScan)
                }
                ActionButton(Icons.Default.Close, if (text.isEmpty()) R.string.cancel else R.string.clear, {
                    if (text.isEmpty()) onCancel() else onChange(draft.copy(text = TextFieldValue()))
                })
            }
        },
        singleLine = true,
        colors = TextFieldDefaults.colors(
            focusedContainerColor = Color.Transparent,
            unfocusedContainerColor = Color.Transparent,
            focusedIndicatorColor = Color.Transparent,
            unfocusedIndicatorColor = Color.Transparent,
        ),
        keyboardOptions = ADDRESS_KEYBOARD.copy(imeAction = ImeAction.Go),
        keyboardActions = KeyboardActions(onGo = { onGo() }),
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
    // Most of what is typed here goes to the search engine, whose connection takes the longest part.
    LaunchedEffect(engine, private) {
        if (private) return@LaunchedEffect
        val host = engine.ask(null) { settings().searchTemplate }?.let { Uri.parse(it).host }
        if (host != null) engine.preconnect("https://$host/")
    }
    // A slow answer to an earlier text is cancelled, and cannot replace a newer one.
    LaunchedEffect(text) { suggestions = engine.ask(emptyList()) { this.suggestions(text, SUGGESTIONS) } }
    // The connection is there by the time that Go is pressed. A private tab tells nobody.
    val likely = suggestions.firstOrNull()?.url?.takeIf { text.isNotEmpty() && shortAddress(it).startsWith(text, ignoreCase = true) }
    LaunchedEffect(likely, private) { if (likely != null && !private) engine.preconnect(likely) }
    LaunchedEffect(text, private) {
        searches = emptyList()
        // Not for every letter: this asks the search engine, if the user allowed it.
        delay(SEARCH_DELAY_MS)
        searches = engine.ask(emptyList()) { searchSuggestions(text, private) }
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
    Surface(
        Modifier.fillMaxSize().pointerInput(onDismiss) { detectTapGestures { onDismiss() } },
        // The start page has dimmed its landscape, which stays where it is.
        color = if (tab?.home == true) Color.Transparent else MaterialTheme.colorScheme.surface,
        contentColor = MaterialTheme.colorScheme.onSurface,
    ) {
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
    colors = ListItemDefaults.colors(containerColor = Color.Transparent),
)

/** Copies or shares the address of the page, or opens the one that was copied. */
@Composable
private fun AddressTools(url: String?, engine: BrowserEngine, onCopied: () -> Unit, onPaste: (String) -> Unit) {
    val context = LocalContext.current
    val copied = stringResource(R.string.address_copied)
    val cleanCopied = stringResource(R.string.clean_link_copied)
    val scope = rememberCoroutineScope()
    fun copy(text: String, message: String) {
        Clipboard.copy(context, text)
        // The message would cover what else is here.
        onCopied()
        engine.showMessage(message)
    }

    @Composable
    fun Tool(@DrawableRes icon: Int, @StringRes label: Int, onClick: () -> Unit) = AssistChip(
        onClick, label = { Text(stringResource(label)) },
        leadingIcon = { Icon(painterResource(icon), null, Modifier.size(18.dp)) },
    )
    Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = 8.dp), Arrangement.spacedBy(8.dp)) {
        if (url != null) {
            Tool(R.drawable.ic_copy, R.string.copy) { copy(url, copied) }
            Tool(R.drawable.ic_link, R.string.copy_clean_link) { scope.launch { copy(engine.ask(url) { cleanLink(url) }, cleanCopied) } }
        }
        val canPaste = remember { Clipboard.hasText(context) }
        if (canPaste) {
            Tool(R.drawable.ic_paste, R.string.paste_and_go) {
                Clipboard.text(context)?.trim()?.takeIf(String::isNotEmpty)?.let(onPaste)
            }
        }
        if (url != null) Tool(R.drawable.ic_share, R.string.share) { ExternalApps.share(context, url) }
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
    Row(Modifier.height(ADDRESS_ROW), verticalAlignment = Alignment.CenterVertically) {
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
private val PILL_HEIGHT = 44.dp
private const val SWIPE_MS = 160
private const val SEARCH_DELAY_MS = 200L
private val SWIPE_DISTANCE = 48.dp
private const val SUGGESTIONS = 8u
