package dev.rustbrowser.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.ListItem
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.ClosedTab

/** Tabs that were closed, or put away because nobody looked at them for long. Never private ones. */
@Composable
fun RecentTabsScreen(engine: BrowserEngine, onBack: () -> Unit, onOpened: () -> Unit) {
    val closed = stored(engine, null as List<ClosedTab>?) { closedTabs() }
    val tabs = closed.value
    FullScreen(stringResource(R.string.recent_tabs), onBack, actions = {
        if (!tabs.isNullOrEmpty()) ActionButton(Icons.Default.Delete, R.string.forget_closed_tabs, { closed.change { forgetClosedTabs() } })
    }) {
        if (tabs == null) return@FullScreen
        if (tabs.isEmpty()) EmptyNotice(stringResource(R.string.no_recent_tabs))
        fun LazyListScope.group(tabs: List<ClosedTab>, title: Int) {
            if (tabs.isEmpty()) return
            item(title) { Section(title) }
            items(tabs, key = { it.id.toLong() }) { tab ->
                ListItem(
                    headlineContent = {
                        Text(tab.title?.ifBlank { null } ?: shortAddress(tab.url), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    },
                    supportingContent = { Text(shortAddress(tab.url), maxLines = 1) },
                    leadingContent = { SiteIcon(tab.url, tab.title.orEmpty(), 28.dp) },
                    modifier = Modifier.clickable(role = Role.Button) {
                        engine.send { reopenTab(tab.id) }
                        onOpened()
                    },
                )
            }
        }
        LazyColumn(contentPadding = screenEnd()) {
            group(tabs.filter { !it.archived }, R.string.recently_closed)
            group(tabs.filter { it.archived }, R.string.archived_tabs)
        }
    }
}
