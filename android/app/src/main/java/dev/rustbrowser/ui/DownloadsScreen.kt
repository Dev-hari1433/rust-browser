package dev.rustbrowser.ui

import android.Manifest
import android.content.Context
import android.text.format.DateUtils
import android.text.format.Formatter
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import androidx.collection.LruCache
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.lifecycleScope
import dev.rustbrowser.BrowserApplication
import dev.rustbrowser.R
import dev.rustbrowser.device.Downloads
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.device.ForegroundWork
import dev.rustbrowser.device.MediaService
import dev.rustbrowser.device.NotificationChannels
import dev.rustbrowser.device.SavedFiles
import dev.rustbrowser.device.isActive
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Message
import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ffi.DownloadState
import kotlinx.coroutines.launch

@Composable
fun DownloadsScreen(engine: BrowserEngine, onBack: () -> Unit) {
    val downloads by engine.downloads.collectOnMainThread()
    val settings by engine.settings.collectOnMainThread()
    val context = LocalContext.current
    var kind by rememberSaveable { mutableStateOf<DownloadKind?>(null) }
    var search by rememberSaveable { mutableStateOf("") }
    val groups = remember(downloads, kind, search) { arranged(downloads, kind, search) }
    val meter = remember { SpeedMeter() }
    LaunchedEffect(downloads) { meter.update(downloads, System.nanoTime() / 1_000_000) }
    var renaming by remember { mutableStateOf<DownloadInfo?>(null) }
    var deleting by remember { mutableStateOf<DownloadInfo?>(null) }

    FullScreen(stringResource(R.string.downloads), onBack, actions = {
        ActionButton(painterResource(R.drawable.ic_folder), R.string.open_folder, {
            if (!SavedFiles.openFolder(context, settings?.downloadFolder)) engine.show(Message.Resource(R.string.no_file_manager))
        })
    }) {
        if (downloads.isEmpty()) {
            EmptyNotice(stringResource(R.string.no_downloads))
            return@FullScreen
        }
        CompositionLocalProvider(LocalFilePictures provides remember(context) { FilePictures(context) }) {
            Storage(downloads)
            SearchField(search, R.string.search_downloads, Modifier.testTag(DOWNLOADS_SEARCH)) { search = it }
            KindChips(kind) { kind = it }
            if (groups.isEmpty()) EmptyNotice(stringResource(R.string.no_such_downloads))
            LazyColumn(contentPadding = screenEnd()) {
                for ((day, files) in groups) {
                    item(day, contentType = "day") { Section(day.label) }
                    items(files, key = { it.id.toLong() }, contentType = { "file" }) { download ->
                        DownloadItem(engine, download, meter, Modifier.animateItem(), { renaming = download }, { deleting = download })
                    }
                }
            }
        }
    }
    renaming?.let { RenameDialog(engine, it) { renaming = null } }
    deleting?.let { DeleteDialog(engine, it) { deleting = null } }
}

/** How much the downloads take, next to what is left on the phone. */
@Composable
private fun Storage(downloads: List<DownloadInfo>) {
    val context = LocalContext.current
    val used = remember(downloads) { downloads.sumOf { it.received.toLong() } }
    val done = remember(downloads) { downloads.count { !it.isActive } }
    val space by produceState<SavedFiles.Space?>(null, done) { value = SavedFiles.space() }
    fun size(bytes: Long) = Formatter.formatShortFileSize(context, bytes)
    val phone = space
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp)) {
        Row {
            Text(stringResource(R.string.downloads_take, size(used)), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
            if (phone != null) {
                Text(
                    stringResource(R.string.space_free, size(phone.free)),
                    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        val colors = MaterialTheme.colorScheme
        Canvas(Modifier.padding(top = 6.dp, bottom = 4.dp).fillMaxWidth().height(6.dp).clip(CircleShape)) {
            drawRect(colors.surfaceContainerHighest)
            if (phone == null || phone.total <= 0) return@Canvas
            val full = size.width * (phone.total - phone.free) / phone.total
            // Even a small file is worth a dot.
            val own = (size.width * used / phone.total).coerceIn(if (used > 0) size.height else 0f, full.coerceAtLeast(size.height))
            drawRect(colors.outline, size = Size(full, size.height))
            drawRect(colors.primary, size = Size(own, size.height))
        }
    }
}

@Composable
private fun KindChips(chosen: DownloadKind?, onChoose: (DownloadKind?) -> Unit) = LazyRow(
    contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp),
) {
    items(listOf(null) + DownloadKind.entries) { kind ->
        FilterChip(chosen == kind, { onChoose(kind) }, { Text(stringResource(kind?.label ?: R.string.kind_all)) }, shape = CircleShape)
    }
}

@Composable
private fun DownloadItem(
    engine: BrowserEngine,
    download: DownloadInfo,
    meter: SpeedMeter,
    modifier: Modifier,
    onRename: () -> Unit,
    onDelete: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val uri = download.publicUri
    val cancel = { engine.send { removeDownload(download.id) } }
    ListItem(
        headlineContent = { Text(download.fileName, maxLines = 1, overflow = TextOverflow.MiddleEllipsis) },
        supportingContent = { Progress(download, meter) },
        leadingContent = { FilePicture(download) },
        trailingContent = {
            Row {
                when (download.state) {
                    DownloadState.QUEUED, DownloadState.RUNNING ->
                        ActionButton(painterResource(R.drawable.ic_pause), R.string.pause, { engine.send { pauseDownload(download.id) } })
                    DownloadState.PAUSED ->
                        ActionButton(painterResource(R.drawable.ic_play), R.string.resume, { engine.send { resumeDownload(download.id) } })
                    DownloadState.FAILED ->
                        ActionButton(Icons.Default.Refresh, R.string.try_again, { engine.send { resumeDownload(download.id) } })
                    DownloadState.FINISHED, DownloadState.SAVED -> Unit
                }
                if (download.state == DownloadState.SAVED) FileMenu(engine, download, onRename, onDelete)
                else ActionButton(Icons.Default.Close, if (download.isActive) R.string.cancel else R.string.remove_from_list, cancel)
            }
        },
        modifier = modifier.clickable(enabled = uri != null) {
            scope.launch {
                when {
                    uri == null -> Unit
                    !SavedFiles.exists(context, uri) -> engine.show(Message.Resource(R.string.file_gone))
                    !ExternalApps.openFile(context, uri, download.mime) -> engine.show(Message.Resource(R.string.no_app_for_file))
                }
            }
        },
    )
}

@Composable
private fun Progress(download: DownloadInfo, meter: SpeedMeter) = Column {
    val context = LocalContext.current
    fun size(bytes: Long) = Formatter.formatShortFileSize(context, bytes)
    val received = size(download.received.toLong())
    val size = download.total?.let { stringResource(R.string.received_of, received, size(it.toLong())) } ?: received
    val text = when (download.state) {
        DownloadState.QUEUED -> stringResource(R.string.with_state, size, stringResource(R.string.queued))
        DownloadState.RUNNING -> listOfNotNull(
            size,
            meter.speed(download.id)?.let { stringResource(R.string.speed, size(it)) },
            meter.remaining(download)?.let { stringResource(R.string.time_left, DateUtils.formatElapsedTime(it)) },
        ).joinToString(", ")
        DownloadState.PAUSED -> stringResource(R.string.with_state, size, stringResource(R.string.paused))
        DownloadState.FAILED -> download.error ?: stringResource(R.string.failed)
        DownloadState.FINISHED -> stringResource(R.string.saving)
        DownloadState.SAVED -> stringResource(R.string.with_state, received, download.host)
    }
    Text(
        text, maxLines = if (download.state == DownloadState.SAVED) 1 else 2, overflow = TextOverflow.Ellipsis,
        color = if (download.state == DownloadState.FAILED) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurfaceVariant,
    )
    if (download.isActive || download.state == DownloadState.PAUSED) {
        val total = download.total?.toLong() ?: 0
        val modifier = Modifier.fillMaxWidth().padding(top = 6.dp)
        when {
            total > 0 -> LinearProgressIndicator({ download.received.toFloat() / total }, modifier)
            download.isActive -> LinearProgressIndicator(modifier)
        }
    }
}

@Composable
private fun FileMenu(engine: BrowserEngine, download: DownloadInfo, onRename: () -> Unit, onDelete: () -> Unit) = Box {
    val context = LocalContext.current
    val uri = download.publicUri
    var open by remember { mutableStateOf(false) }

    @Composable
    fun Item(@StringRes text: Int, action: () -> Unit) = DropdownMenuItem(
        text = { Text(stringResource(text)) },
        onClick = {
            open = false
            action()
        },
    )
    ActionButton(Icons.Default.MoreVert, R.string.file_actions, { open = true })
    DropdownMenu(open, { open = false }) {
        if (uri != null) {
            Item(R.string.share) { ExternalApps.shareFile(context, uri, download.mime) }
            Item(R.string.rename) { onRename() }
        }
        Item(R.string.open_folder) {
            if (!SavedFiles.openFolder(context, download.folder)) engine.show(Message.Resource(R.string.no_file_manager))
        }
        Item(R.string.delete) { onDelete() }
    }
}

/** Small pictures of images and videos, kept while the list is open. */
@Stable
private class FilePictures(private val context: Context) {
    private val known = LruCache<String, ImageBitmap>(48)

    fun known(uri: String) = known[uri]

    suspend fun load(uri: String): ImageBitmap? =
        SavedFiles.picture(context, uri, SIZE)?.asImageBitmap()?.also { known.put(uri, it) }

    private companion object {
        const val SIZE = 128
    }
}

private val LocalFilePictures = staticCompositionLocalOf<FilePictures?> { null }

@Composable
private fun FilePicture(download: DownloadInfo) {
    val pictures = LocalFilePictures.current
    val kind = download.kind
    val uri = download.publicUri?.takeIf { kind == DownloadKind.IMAGES || kind == DownloadKind.VIDEO }
    val picture by produceState(uri?.let { pictures?.known(it) }, uri) {
        if (uri != null && value == null) value = pictures?.load(uri)
    }
    Box(
        Modifier.size(48.dp).clip(MaterialTheme.shapes.small).background(MaterialTheme.colorScheme.surfaceContainerHigh),
        contentAlignment = Alignment.Center,
    ) {
        val image = picture
        if (image != null) Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
        else Icon(painterResource(kind.icon), stringResource(kind.label), tint = MaterialTheme.colorScheme.primary)
    }
}

@Composable
private fun RenameDialog(engine: BrowserEngine, download: DownloadInfo, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = LocalActivity.current?.let { (it as? LifecycleOwner)?.lifecycleScope } ?: rememberCoroutineScope()
    val ending = download.fileName.substringAfterLast('.', "").let { if (it.isEmpty()) "" else ".$it" }
    var name by remember { mutableStateOf(download.fileName) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.rename)) },
        text = { NameField(name) { name = it } },
        confirmButton = {
            TextButton({
                onDismiss()
                val uri = download.publicUri ?: return@TextButton
                // Without its ending, no app would open it any more.
                val wanted = name.trim().replace('/', '_').let { if (it.contains('.') || ending.isEmpty()) it else it + ending }
                scope.launch {
                    val place = SavedFiles.rename(context, uri, wanted)
                    if (place == null) {
                        engine.show(Message.Resource(R.string.not_renamed))
                    } else {
                        engine.send {
                            renameDownload(download.id, wanted)
                            if (place != uri) downloadSaved(download.id, place)
                        }
                    }
                }
            }, enabled = name.isNotBlank() && name != download.fileName) { Text(stringResource(R.string.rename)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

/** The file itself stays, unless the user wants that as well. */
@Composable
private fun DeleteDialog(engine: BrowserEngine, download: DownloadInfo, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val scope = LocalActivity.current?.let { (it as? LifecycleOwner)?.lifecycleScope } ?: rememberCoroutineScope()
    var withFile by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.delete_download_question)) },
        text = {
            Column {
                Text(download.fileName)
                Row(
                    Modifier.fillMaxWidth().padding(top = 8.dp).toggleable(withFile, role = Role.Checkbox) { withFile = it }.height(48.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(withFile, null)
                    Text(stringResource(R.string.delete_file_too), Modifier.padding(start = 12.dp))
                }
            }
        },
        confirmButton = {
            TextButton({
                onDismiss()
                val uri = download.publicUri
                scope.launch {
                    // What is gone already needs no complaint.
                    val stays = withFile && uri != null && !SavedFiles.delete(context, uri) && SavedFiles.exists(context, uri)
                    if (stays) engine.show(Message.Resource(R.string.not_deleted))
                    else engine.send { removeDownload(download.id) }
                }
            }) { Text(stringResource(R.string.delete)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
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

/** Asks once, when something begins to play, so that its controls can be shown behind other apps. */
@Composable
fun MediaPermission(engine: BrowserEngine) {
    if (android.os.Build.VERSION.SDK_INT < 33) return
    val context = LocalContext.current
    val playback by engine.playback.collectOnMainThread()
    val settings by engine.settings.collectOnMainThread()
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        // Shows them now, not only with the next change.
        if (allowed && engine.playback.value?.playing == true) ForegroundWork.begin(context, MediaService::class.java)
    }
    val plays = playback?.playing == true && settings?.backgroundPlayback == true
    var asked by rememberSaveable { mutableStateOf(false) }
    LaunchedEffect(plays) {
        if (!plays || asked || NotificationChannels.areAllowed(context)) return@LaunchedEffect
        asked = true
        launcher.launch(Manifest.permission.POST_NOTIFICATIONS)
    }
}
