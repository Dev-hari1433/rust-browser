package dev.rustbrowser.device

import android.Manifest.permission.WRITE_EXTERNAL_STORAGE
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.util.Log
import androidx.annotation.RequiresApi
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Message
import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ffi.DownloadState
import java.io.File
import java.io.IOException
import kotlin.coroutines.resume
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

val DownloadInfo.isActive: Boolean
    get() = state == DownloadState.QUEUED || state == DownloadState.RUNNING

/** Keeps the app alive while Rust downloads, and moves finished files to Downloads. */
class Downloads(
    private val context: Context,
    private val engine: BrowserEngine,
    private val scope: CoroutineScope,
) {
    private val saving = mutableSetOf<ULong>()

    private val notices = DownloadNotices(context)

    fun start() {
        scope.launch {
            var active = false
            engine.knownDownloads.filterNotNull().collect { downloads ->
                val nowActive = downloads.any { it.isActive }
                if (nowActive && !active) ForegroundWork.begin(context, DownloadService::class.java)
                active = nowActive
                notices.update(downloads)
                downloads.filter { it.state == DownloadState.FINISHED }.forEach(::save)
            }
        }
    }

    /** Also to try again, once the user has allowed it. */
    fun save(download: DownloadInfo) {
        if (!canSave(context) || !saving.add(download.id)) return
        scope.launch {
            val uri = try {
                withContext(Dispatchers.IO) { copyToDownloads(download) }
            } catch (error: IOException) {
                Log.w(TAG, "Could not save a download", error)
                null
            } catch (error: RuntimeException) {
                // MediaStore throws many kinds: without a free name, access or a card.
                Log.w(TAG, "Could not save a download", error)
                null
            }
            if (uri != null) {
                engine.send { downloadSaved(download.id, uri.toString()) }
                engine.showMessage(context.getString(R.string.download_saved, download.fileName))
            } else {
                saving.remove(download.id)
                engine.showMessage(context.getString(R.string.download_not_saved, download.fileName))
            }
        }
    }

    private suspend fun copyToDownloads(download: DownloadInfo): Uri? {
        val file = File(download.path)
        val folder = download.folder
        if (folder != null) {
            try {
                return Folders.save(context, folder, file, download.fileName, download.mime)
            } catch (error: Exception) {
                // The card is out, or the folder gone. The usual place is better than none.
                Log.w(TAG, "Could not save to the chosen folder", error)
                engine.show(Message.Resource(R.string.folder_missing))
            }
        }
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            insertIntoMediaStore(file, download)
        } else {
            copyToSharedStorage(file, download)
        }
    }

    @RequiresApi(Build.VERSION_CODES.Q)
    private fun insertIntoMediaStore(file: File, download: DownloadInfo): Uri? {
        val resolver = context.contentResolver
        val values = ContentValues().apply {
            put(MediaStore.Downloads.DISPLAY_NAME, download.fileName)
            download.mime?.let { put(MediaStore.Downloads.MIME_TYPE, it) }
            put(MediaStore.Downloads.IS_PENDING, 1)
        }
        val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return null
        try {
            val output = resolver.openOutputStream(uri) ?: throw IOException("No access to $uri")
            output.use { file.inputStream().use { input -> input.copyTo(it) } }
            resolver.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
        } catch (error: Exception) {
            // Otherwise half a file stays behind, which nobody sees or deletes.
            runCatching { resolver.delete(uri, null, null) }
            throw error
        }
        return uri
    }

    @Suppress("DEPRECATION") // Its replacement starts with Android 10.
    private suspend fun copyToSharedStorage(file: File, download: DownloadInfo): Uri? {
        val directory = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
        if (!directory.isDirectory && !directory.mkdirs()) throw IOException("There is no $directory")
        val target = freeName(directory, download.fileName)
        try {
            file.copyTo(target)
        } catch (error: IOException) {
            target.delete()
            throw error
        }
        return suspendCancellableCoroutine { waiting ->
            MediaScannerConnection.scanFile(context, arrayOf(target.path), arrayOf(download.mime)) { _, uri ->
                waiting.resume(uri)
            }
        }
    }

    companion object {
        private const val TAG = "RustBrowser"

        /** Before Android 10, the shared folder needs a permission. */
        fun canSave(context: Context) = Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q ||
            context.checkSelfPermission(WRITE_EXTERNAL_STORAGE) == PackageManager.PERMISSION_GRANTED

        /** `name.pdf`, or `name (1).pdf` if that exists, and so on. */
        internal fun freeName(directory: File, name: String): File {
            val base = name.substringBeforeLast('.')
            val extension = name.substringAfterLast('.', "").let { if (it.isEmpty()) "" else ".$it" }
            return generateSequence(1) { it + 1 }
                .map { File(directory, "$base ($it)$extension") }
                .let { sequenceOf(File(directory, name)) + it }
                .first { !it.exists() }
        }
    }
}
