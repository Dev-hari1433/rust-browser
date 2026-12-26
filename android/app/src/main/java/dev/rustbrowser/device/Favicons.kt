package dev.rustbrowser.device

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.util.Log
import android.util.LruCache
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Icons of sites that were visited, in memory and in a folder. Never asked for from anywhere
 * else than the site itself, and never for a private page.
 */
class Favicons(private val directory: File, private val scope: CoroutineScope) {
    private val memory = LruCache<String, Bitmap>(64)
    private val disk = Dispatchers.IO.limitedParallelism(1)

    private val _changes = MutableStateFlow(0)
    /** Goes up when there is something new to [load]. */
    val changes: StateFlow<Int> = _changes.asStateFlow()

    /** What needs no waiting. */
    fun known(host: String): Bitmap? = memory[key(host)]

    suspend fun load(host: String): Bitmap? = known(host) ?: withContext(disk) {
        val file = file(host)
        val picture = if (file.isFile) BitmapFactory.decodeFile(file.path) else null
        picture?.also {
            memory.put(key(host), it)
            // The folder forgets what was not needed for the longest time.
            file.setLastModified(System.currentTimeMillis())
        }
    }

    fun store(host: String, png: ByteArray) {
        scope.launch(disk) {
            val picture = BitmapFactory.decodeByteArray(png, 0, png.size) ?: return@launch
            memory.put(key(host), picture)
            contained {
                directory.mkdirs()
                file(host).writeBytes(png)
                directory.listFiles()?.takeIf { it.size > MOST }
                    ?.sortedBy(File::lastModified)?.take(MOST / 4)?.forEach(File::delete)
            }
            _changes.update { it + 1 }
        }
    }

    /** They tell which sites were visited. */
    fun clear() {
        memory.evictAll()
        scope.launch(disk) {
            contained { directory.deleteRecursively() }
            memory.evictAll()
            _changes.update { it + 1 }
        }
    }

    private fun contained(action: () -> Unit) {
        try {
            action()
        } catch (error: Exception) {
            Log.w("RustBrowser", "The icons of sites cannot be stored", error)
        }
    }

    private fun key(host: String) = host.lowercase().removePrefix("www.")

    /** A hash, because hosts can be longer than names of files may be. */
    private fun file(host: String): File {
        val hash = MessageDigest.getInstance("SHA-256").digest(key(host).toByteArray())
        return File(directory, hash.take(16).joinToString("") { "%02x".format(it) } + ".png")
    }

    private companion object {
        const val MOST = 400
    }
}
