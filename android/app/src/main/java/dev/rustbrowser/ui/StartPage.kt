package dev.rustbrowser.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.Bookmark
import dev.rustbrowser.ffi.BrowserState

/** What a new tab shows until it has an address. */
@Composable
fun StartPage(engine: BrowserEngine, state: BrowserState, onOpen: (String) -> Unit) {
    val private = state.activeTab?.private == true
    var bookmarks by remember { mutableStateOf(emptyList<Bookmark>()) }
    LaunchedEffect(engine) { bookmarks = engine.query { this.bookmarks(null) }.filter { it.url != null } }
    Surface(Modifier.fillMaxSize()) {
        LazyColumn {
            item {
                Column(Modifier.padding(24.dp)) {
                    Text(
                        stringResource(if (private) R.string.private_tab else R.string.app_name),
                        style = MaterialTheme.typography.headlineMedium,
                    )
                    val blocked = state.blockedRequests.toInt()
                    Text(
                        if (private) {
                            stringResource(R.string.private_explanation)
                        } else {
                            pluralStringResource(R.plurals.blocked_requests, blocked, blocked)
                        },
                        Modifier.padding(top = 8.dp),
                    )
                }
                if (bookmarks.isNotEmpty()) HorizontalDivider()
            }
            items(bookmarks, key = { it.id }) { bookmark ->
                ListItem(
                    headlineContent = { Text(bookmark.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    supportingContent = { Text(shortAddress(bookmark.url.orEmpty()), maxLines = 1) },
                    modifier = Modifier.clickable { bookmark.url?.let(onOpen) },
                )
            }
        }
    }
}
