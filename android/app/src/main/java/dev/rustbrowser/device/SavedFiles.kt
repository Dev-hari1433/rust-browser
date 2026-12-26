package dev.rustbrowser.device

import android.app.DownloadManager
import android.content.ActivityNotFoundException
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.StatFs
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.util.Log
import android.util.Size
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** Downloaded files after they were saved, where other apps can change them, too. */
object SavedFiles {
    /** How much the phone holds, in bytes. */
    data class Space(val free: Long, val total: Long)

    suspend fun space(): Space? = attempt {
        @Suppress("DEPRECATION") // It is where Downloads is, whatever the app itself may see of it.
        val storage = StatFs(Environment.getExternalStorageDirectory().path)
        Space(storage.availableBytes, storage.totalBytes)
    }

    /** False if it was deleted or moved outside of the browser. */
    suspend fun exists(context: Context, uri: String): Boolean =
        attempt { context.contentResolver.openFileDescriptor(Uri.parse(uri), "r")?.use { true } } == true

    /** Returns where it is from then on, or null if it kept its name. */
    suspend fun rename(context: Context, uri: String, name: String): String? = attempt {
        val file = Uri.parse(uri)
        val resolver = context.contentResolver
        if (DocumentsContract.isDocumentUri(context, file)) {
            // Null means that the address stays the same.
            (DocumentsContract.renameDocument(resolver, file, name) ?: file).toString()
        } else {
            val values = ContentValues().apply { put(MediaStore.MediaColumns.DISPLAY_NAME, name) }
            uri.takeIf { resolver.update(file, values, null, null) > 0 }
        }
    }

    suspend fun delete(context: Context, uri: String): Boolean = attempt {
        val file = Uri.parse(uri)
        val resolver = context.contentResolver
        if (DocumentsContract.isDocumentUri(context, file)) DocumentsContract.deleteDocument(resolver, file)
        else resolver.delete(file, null, null) > 0
    } == true

    /** Before Android 10 there is none, and the kind of file is shown instead. */
    suspend fun picture(context: Context, uri: String, size: Int): Bitmap? =
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) null
        else attempt { context.contentResolver.loadThumbnail(Uri.parse(uri), Size(size, size), null) }

    /** Shows the folder in the file manager. Returns whether there is one. */
    fun openFolder(context: Context, folder: String?): Boolean {
        val chosen = folder?.let {
            val tree = Uri.parse(it)
            Intent(Intent.ACTION_VIEW)
                .setDataAndType(
                    DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree)),
                    DocumentsContract.Document.MIME_TYPE_DIR,
                )
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        return listOfNotNull(chosen, Intent(DownloadManager.ACTION_VIEW_DOWNLOADS)).any { intent ->
            try {
                context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                true
            } catch (_: ActivityNotFoundException) {
                false
            } catch (_: SecurityException) {
                false
            }
        }
    }

    /** Other apps answer here, and fail in many ways. */
    private suspend fun <T> attempt(action: () -> T?): T? = withContext(Dispatchers.IO) {
        try {
            action()
        } catch (error: IOException) {
            Log.i(TAG, "A saved file is out of reach", error)
            null
        } catch (error: RuntimeException) {
            Log.i(TAG, "A saved file is out of reach", error)
            null
        }
    }

    private const val TAG = "RustBrowser"
}
