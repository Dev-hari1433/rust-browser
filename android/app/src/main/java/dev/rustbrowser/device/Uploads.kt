package dev.rustbrowser.device

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import java.io.File
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Copies of the files the user picked for a page. The engine reads files by their path,
 * and other apps only lend streams.
 */
object Uploads {
    private fun directory(context: Context) = File(context.cacheDir, "uploads")

    @Throws(IOException::class)
    suspend fun copy(context: Context, uris: List<Uri>): List<Uri> = withContext(Dispatchers.IO) {
        // The page before this one has read its files or never will.
        directory(context).deleteRecursively()
        uris.map { uri ->
            // One directory each, because the page gets to see the name.
            val directory = File(directory(context), UUID.randomUUID().toString())
            if (!directory.mkdirs()) throw IOException("Could not create $directory")
            try {
                val file = File(directory, safeName(displayName(context, uri)))
                val input = context.contentResolver.openInputStream(uri) ?: throw IOException("Nothing at $uri")
                input.use { source -> file.outputStream().use { source.copyTo(it) } }
                Uri.fromFile(file)
            } catch (error: RuntimeException) {
                // Other apps can fail in any way while they hand over a file.
                throw IOException(error)
            }
        }
    }

    /** What pages of an earlier run may have left. */
    fun clear(context: Context) {
        directory(context).deleteRecursively()
    }

    /** What to show in Android's file picker. Pages also ask for things like ".pdf". */
    fun mimeTypes(wanted: List<String>): Array<String> {
        val types = wanted.filter { '/' in it }
        // Rather offer too much than hide a file that the page would have taken.
        return if (types.isEmpty() || types.size < wanted.size) arrayOf("*/*") else types.distinct().toTypedArray()
    }

    private fun displayName(context: Context, uri: Uri): String? =
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }

    /** Another app chose this name, so it must not lead out of the directory. */
    internal fun safeName(name: String?): String =
        name.orEmpty().map { if (it == '/' || it == '\\' || it.isISOControl()) '_' else it }.joinToString("")
            .takeLast(100).trim().takeIf { it.isNotEmpty() && it != "." && it != ".." } ?: "file"
}
