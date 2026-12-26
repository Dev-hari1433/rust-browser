package dev.rustbrowser.ui

import android.Manifest
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.rustbrowser.BrowserApplication
import dev.rustbrowser.R
import dev.rustbrowser.device.Downloads
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.device.isActive
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Message
import dev.rustbrowser.ffi.Bookmark
import dev.rustbrowser.ffi.BrowserInterface
import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ffi.DownloadState
import dev.rustbrowser.ffi.HistoryItem
import dev.rustbrowser.ffi.SavedPage
import kotlinx.coroutines.launch

// --- Bookmarks ---

@Composable
fun BookmarksScreen(engine: BrowserEngine, onBack: () -> Unit, onOpen: (String) -> Unit) {
    /** The folders that were opened, from the outside in. */
    var folders by remember { mutableStateOf(emptyList<Bookmark>()) }
    var search by remember { mutableStateOf("") }
    var items by remember { mutableStateOf(emptyList<Bookmark>()) }
    var editing by remember { mutableStateOf<Bookmark?>(null) }
    var deleting by remember { mutableStateOf<Bookmark?>(null) }
    var newFolder by remember { mutableStateOf(false) }
    var changes by remember { mutableIntStateOf(0) }
    val scope = rememberCoroutineScope()
    val folder = folders.lastOrNull()

    LaunchedEffect(folder, search, changes) {
        items = engine.ask(emptyList()) { if (search.isBlank()) this.bookmarks(folder?.id) else searchBookmarks(search) }
    }
    fun change(action: BrowserInterface.() -> Unit) {
        scope.launch {
            engine.attempt(action = action)
            changes++
        }
    }
    val leave = { if (folders.isEmpty()) onBack() else folders = folders.dropLast(1) }
    BackHandler(onBack = leave)

    FullScreen(folder?.title ?: stringResource(R.string.bookmarks), leave, actions = {
        IconButton({ newFolder = true }) { Icon(painterResource(R.drawable.ic_new_folder), stringResource(R.string.new_folder)) }
    }) {
        SearchField(search, R.string.search_bookmarks) { search = it }
        if (items.isEmpty()) EmptyNotice(stringResource(R.string.no_bookmarks))
        LazyColumn(contentPadding = screenEnd()) {
            items(items, key = { it.id }) { item ->
                val url = item.url
                ListItem(
                    headlineContent = { Text(item.title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    supportingContent = {
                        val details = listOfNotNull(url) + item.tags.map { "#$it" }
                        if (details.isNotEmpty()) {
                            Text(details.joinToString(" "), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    },
                    leadingContent = {
                        Icon(painterResource(if (url == null) R.drawable.ic_folder else R.drawable.ic_star), null)
                    },
                    trailingContent = {
                        Row {
                            ActionButton(Icons.Default.Edit, R.string.edit, { editing = item })
                            ActionButton(Icons.Default.Delete, R.string.delete, {
                                // Everything in a folder goes with it.
                                if (url == null) deleting = item else change { deleteBookmark(item.id) }
                            })
                        }
                    },
                    modifier = Modifier.clickable {
                        if (url != null) {
                            onOpen(url)
                        } else {
                            search = ""
                            folders = folders + item
                        }
                    },
                )
            }
        }
    }

    editing?.let { bookmark ->
        BookmarkDialog(bookmark, onDismiss = { editing = null }) { changed -> change { updateBookmark(changed) } }
    }
    deleting?.let { bookmark ->
        ConfirmDialog(stringResource(R.string.delete_folder, bookmark.title), R.string.delete, { deleting = null }) {
            change { deleteBookmark(bookmark.id) }
        }
    }
    if (newFolder) {
        val empty = Bookmark(id = 0, parent = folder?.id, title = "", url = null, tags = emptyList())
        BookmarkDialog(empty, onDismiss = { newFolder = false }) { change { addBookmarkFolder(it.title, it.parent) } }
    }
}

@Composable
fun BookmarkDialog(
    bookmark: Bookmark,
    onDismiss: () -> Unit,
    onDelete: (() -> Unit)? = null,
    onSave: (Bookmark) -> Unit,
) {
    var title by remember { mutableStateOf(bookmark.title) }
    var url by remember { mutableStateOf(bookmark.url) }
    var tags by remember { mutableStateOf(bookmark.tags.joinToString()) }
    AlertDialog(
        onDismissRequest = onDismiss,
        text = {
            Column {
                OutlinedTextField(
                    title, { title = it }, Modifier.testTag(NAME_FIELD),
                    label = { Text(stringResource(R.string.name)) }, singleLine = true,
                )
                url?.let { address ->
                    OutlinedTextField(
                        address, { url = it }, Modifier.testTag(URL_FIELD),
                        label = { Text(stringResource(R.string.address)) }, singleLine = true,
                    )
                    OutlinedTextField(tags, { tags = it }, label = { Text(stringResource(R.string.tags)) }, singleLine = true)
                }
            }
        },
        confirmButton = {
            TextButton(
                {
                    onDismiss()
                    val list = tags.split(',').map(String::trim).filter(String::isNotEmpty)
                    onSave(bookmark.copy(title = title.trim(), url = url?.trim(), tags = list))
                },
                enabled = title.isNotBlank() && url?.isBlank() != true,
            ) { Text(stringResource(R.string.save)) }
        },
        dismissButton = {
            if (onDelete != null) {
                TextButton({
                    onDismiss()
                    onDelete()
                }) { Text(stringResource(R.string.delete)) }
            }
            TextButton(onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}

// --- History ---

@Composable
fun HistoryScreen(engine: BrowserEngine, onBack: () -> Unit, onOpen: (String) -> Unit) {
    var search by remember { mutableStateOf("") }
    var items by remember { mutableStateOf(emptyList<HistoryItem>()) }
    var confirming by remember { mutableStateOf(false) }
    val list = rememberLazyListState()
    val atEnd by remember {
        derivedStateOf { (list.layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: 0) >= items.size - 10 }
    }

    LaunchedEffect(search) { items = engine.ask(emptyList()) { history(search, PAGE, 0u) } }
    LaunchedEffect(search, atEnd, items.size) {
        // A page that is not full was the last one.
        if (atEnd && items.isNotEmpty() && items.size % PAGE.toInt() == 0) {
            val more = engine.ask(emptyList()) { history(search, PAGE, items.size.toUInt()) }
            items = (items + more).distinctBy { it.id }
        }
    }

    FullScreen(stringResource(R.string.history), onBack, actions = {
        if (items.isNotEmpty()) ActionButton(Icons.Default.Delete, R.string.clear_history, { confirming = true })
    }) {
        SearchField(search, R.string.search_history) { search = it }
        if (items.isEmpty()) EmptyNotice(stringResource(R.string.no_history))
        LazyColumn(state = list, contentPadding = screenEnd()) {
            items(items, key = { it.id }) { item ->
                ListItem(
                    headlineContent = { Text(item.title ?: item.url, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    supportingContent = {
                        val time = DateUtils.getRelativeTimeSpanString(item.visitedAtMillis)
                        Text("$time · ${item.url}", maxLines = 1, overflow = TextOverflow.Ellipsis)
                    },
                    trailingContent = {
                        ActionButton(Icons.Default.Close, R.string.delete, {
                            items = items - item
                            engine.change { deleteHistoryItem(item.id) }
                        })
                    },
                    modifier = Modifier.clickable { onOpen(item.url) },
                )
            }
        }
    }
    if (confirming) {
        ConfirmDialog(stringResource(R.string.clear_history_question), R.string.clear_history, { confirming = false }) {
            items = emptyList()
            engine.change { clearHistory() }
        }
    }
}

private const val PAGE = 100u

// --- Pages saved for reading offline ---

@Composable
fun SavedPagesScreen(engine: BrowserEngine, onBack: () -> Unit, onOpened: () -> Unit) {
    val context = LocalContext.current
    val pages = stored(engine, emptyList<SavedPage>()) { savedPages() }
    var confirming by remember { mutableStateOf(false) }
    fun size(bytes: ULong) = Formatter.formatShortFileSize(context, bytes.toLong())
    FullScreen(stringResource(R.string.saved_pages), onBack, actions = {
        if (pages.value.isNotEmpty()) ActionButton(Icons.Default.Delete, R.string.delete_all, { confirming = true })
    }) {
        if (pages.value.isEmpty()) {
            EmptyNotice(stringResource(R.string.no_saved_pages))
        } else {
            val total = pages.value.sumOf { it.bytes }
            Text(
                pluralStringResource(R.plurals.saved_pages_size, pages.value.size, pages.value.size, size(total)),
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            )
        }
        LazyColumn(contentPadding = screenEnd()) {
            items(pages.value, key = { it.id }) { page ->
                ListItem(
                    headlineContent = { Text(page.title.ifBlank { page.url }, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    supportingContent = {
                        val time = DateUtils.getRelativeTimeSpanString(page.savedAtMillis)
                        Text("${size(page.bytes)} · $time · ${page.url}", maxLines = 1, overflow = TextOverflow.Ellipsis)
                    },
                    leadingContent = { Icon(painterResource(R.drawable.ic_save), null) },
                    trailingContent = {
                        ActionButton(Icons.Default.Delete, R.string.delete, { pages.change { deleteSavedPage(page.id) } })
                    },
                    modifier = Modifier.clickable {
                        engine.send { openSavedPage(page.id) }
                        onOpened()
                    },
                )
            }
        }
    }
    if (confirming) {
        ConfirmDialog(stringResource(R.string.delete_saved_pages_question), R.string.delete_all, { confirming = false }) {
            val all = pages.value
            pages.change { all.forEach { deleteSavedPage(it.id) } }
        }
    }
}

// --- Downloads ---

@Composable
fun DownloadsScreen(engine: BrowserEngine, onBack: () -> Unit) {
    val downloads by engine.downloads.collectOnMainThread()
    FullScreen(stringResource(R.string.downloads), onBack) {
        if (downloads.isEmpty()) EmptyNotice(stringResource(R.string.no_downloads))
        LazyColumn(contentPadding = screenEnd()) {
            items(downloads, key = { it.id.toLong() }) { DownloadItem(engine, it) }
        }
    }
}

@Composable
private fun DownloadItem(engine: BrowserEngine, download: DownloadInfo) {
    val context = LocalContext.current
    val uri = download.publicUri
    fun size(bytes: ULong) = Formatter.formatShortFileSize(context, bytes.toLong())
    ListItem(
        headlineContent = { Text(download.fileName, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        supportingContent = {
            Column {
                val received = size(download.received)
                val size = download.total?.let { stringResource(R.string.received_of, received, size(it)) } ?: received
                val state = when (download.state) {
                    DownloadState.QUEUED, DownloadState.RUNNING -> size
                    DownloadState.PAUSED -> "$size · " + stringResource(R.string.paused)
                    DownloadState.FAILED -> download.error ?: stringResource(R.string.failed)
                    DownloadState.FINISHED -> stringResource(R.string.saving)
                    DownloadState.SAVED -> "$received · ${download.host}"
                }
                Text(
                    state,
                    color = if (download.state == DownloadState.FAILED) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
                )
                if (download.isActive) {
                    val total = download.total?.toLong() ?: 0
                    val modifier = Modifier.fillMaxWidth().padding(top = 4.dp)
                    if (total > 0) {
                        LinearProgressIndicator({ download.received.toFloat() / total }, modifier)
                    } else {
                        LinearProgressIndicator(modifier)
                    }
                }
            }
        },
        trailingContent = {
            Row {
                when (download.state) {
                    DownloadState.QUEUED, DownloadState.RUNNING ->
                        IconButton({ engine.send { pauseDownload(download.id) } }) {
                            Icon(painterResource(R.drawable.ic_pause), stringResource(R.string.pause))
                        }
                    DownloadState.PAUSED, DownloadState.FAILED ->
                        ActionButton(Icons.Default.Refresh, R.string.resume, { engine.send { resumeDownload(download.id) } })
                    DownloadState.FINISHED -> Unit
                    DownloadState.SAVED -> ActionButton(Icons.Default.Share, R.string.share, {
                        if (uri != null) ExternalApps.shareFile(context, uri, download.mime)
                    })
                }
                ActionButton(
                    Icons.Default.Close,
                    if (download.isActive) R.string.cancel else R.string.remove_from_list,
                    { engine.send { removeDownload(download.id) } },
                )
            }
        },
        modifier = Modifier.clickable(enabled = uri != null) {
            if (uri != null && !ExternalApps.openFile(context, uri, download.mime)) {
                engine.show(Message.Resource(R.string.no_app_for_file))
            }
        },
    )
}

/** Asks for what Android wants before a download can be shown and saved. */
@Composable
fun DownloadPermissions(engine: BrowserEngine) {
    val context = LocalContext.current
    val app = context.applicationContext as BrowserApplication
    val downloads by engine.downloads.collectOnMainThread()
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        engine.downloads.value.filter { it.state == DownloadState.FINISHED }.forEach(app.downloads::save)
    }
    val waiting = downloads.any { it.isActive || it.state == DownloadState.FINISHED }
    var asked by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(waiting) {
        // Once is enough: many small files would otherwise ask again for each of them, even
        // while the first question is still open.
        if (!waiting || asked) return@LaunchedEffect
        asked = true
        if (!Downloads.canSave(context)) {
            launcher.launch(Manifest.permission.WRITE_EXTERNAL_STORAGE)
        } else if (android.os.Build.VERSION.SDK_INT >= 33) {
            launcher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}
