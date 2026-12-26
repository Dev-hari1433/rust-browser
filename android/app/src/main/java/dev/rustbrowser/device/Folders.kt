package dev.rustbrowser.device

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.util.Log
import java.io.File
import java.io.IOException

/** Folders that the user picked for downloads, which only Android's own file picker can name. */
object Folders {
    /** Lets the app write there from now on, also after a restart. */
    fun keep(context: Context, folder: Uri): Boolean = try {
        context.contentResolver.takePersistableUriPermission(
            folder, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION,
        )
        true
    } catch (error: SecurityException) {
        Log.w(TAG, "The folder cannot be kept", error)
        false
    }

    /** `Music/Live` for `…/tree/primary%3AMusic%2FLive`. */
    fun nameOf(folder: String): String = try {
        DocumentsContract.getTreeDocumentId(Uri.parse(folder)).substringAfter(':').ifEmpty { "/" }
    } catch (_: IllegalArgumentException) {
        folder
    }

    /** Copies a file there. Android finds a free name if there is one like it. */
    @Throws(IOException::class)
    fun save(context: Context, folder: String, file: File, name: String, mime: String?): Uri {
        val resolver = context.contentResolver
        val tree = Uri.parse(folder)
        val parent = DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))
        val target = DocumentsContract.createDocument(resolver, parent, mime ?: "application/octet-stream", name)
            ?: throw IOException("No new file in $folder")
        try {
            val output = resolver.openOutputStream(target) ?: throw IOException("No access to $target")
            output.use { file.inputStream().use { input -> input.copyTo(it) } }
        } catch (error: Exception) {
            runCatching { DocumentsContract.deleteDocument(resolver, target) }
            throw error
        }
        return target
    }

    private const val TAG = "RustBrowser"
}
