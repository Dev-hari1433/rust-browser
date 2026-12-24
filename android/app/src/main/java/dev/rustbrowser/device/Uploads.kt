package dev.rustbrowser.device

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * Copies of the files the user picked for a page. Servo reads files by their path, and
 * other apps only lend streams.
 */
object Uploads {
    private fun directory(context: Context) = File(context.cacheDir, "uploads")

    /** Pages of the last run are gone, and so is the need for their files. */
    fun clear(context: Context) {
        directory(context).deleteRecursively()
    }

    @Throws(IOException::class)
    suspend fun copy(context: Context, uris: List<Uri>): List<String> = withContext(Dispatchers.IO) {
        uris.map { uri ->
            // One directory each, because the page gets to see the name.
            val directory = File(directory(context), java.util.UUID.randomUUID().toString())
            if (!directory.mkdirs()) throw IOException("Could not create $directory")
            val file = File(directory, safeName(displayName(context, uri)))
            val input = try {
                context.contentResolver.openInputStream(uri)
            } catch (error: SecurityException) {
                throw IOException(error)
            }
            (input ?: throw IOException("Nothing at $uri")).use { source ->
                file.outputStream().use { source.copyTo(it) }
            }
            file.path
        }
    }

    /** What to show in Android's file picker. */
    fun mimeTypes(extensions: List<String>): Array<String> {
        val types = extensions.map { MimeTypeMap.getSingleton().getMimeTypeFromExtension(it.lowercase()) }
        // Rather offer too much than hide a file that the page would have taken.
        return if (types.isEmpty() || null in types) arrayOf("*/*") else types.filterNotNull().distinct().toTypedArray()
    }

    private fun displayName(context: Context, uri: Uri): String? =
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }

    /** Another app chose this name, so it must not lead out of the directory. */
    internal fun safeName(name: String?): String =
        name.orEmpty().map { if (it == '/' || it == '\\' || it.isISOControl()) '_' else it }.joinToString("")
            .takeLast(100).trim().takeIf { it.isNotEmpty() && it != "." && it != ".." } ?: "file"
}
