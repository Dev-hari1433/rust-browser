package dev.rustbrowser.device

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.util.Log
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext

/** The user's own picture behind the start page: a copy, so that it needs no access to the gallery. */
class Wallpaper(private val context: Context) {
    private val file = File(context.filesDir, "wallpaper.jpg")
    private val io = Dispatchers.IO.limitedParallelism(1)

    private val _picture = MutableStateFlow<Bitmap?>(null)
    val picture: StateFlow<Bitmap?> = _picture.asStateFlow()

    suspend fun load() = withContext(io) {
        if (_picture.value == null && file.isFile) _picture.value = BitmapFactory.decodeFile(file.path)
    }

    /** Returns whether it could be read. */
    suspend fun choose(uri: Uri): Boolean = withContext(io) {
        try {
            val picture = read(uri) ?: return@withContext false
            // Written next to it first, as half a picture would be worse than the one before.
            val fresh = File(file.path + ".new")
            fresh.outputStream().use { picture.compress(Bitmap.CompressFormat.JPEG, 88, it) }
            if (!fresh.renameTo(file)) return@withContext false
            _picture.value = picture
            true
        } catch (error: IOException) {
            Log.w("RustBrowser", "The picture cannot be read", error)
            false
        } catch (error: RuntimeException) {
            // The gallery took back its permission, or the file is no picture after all.
            Log.w("RustBrowser", "The picture cannot be read", error)
            false
        }
    }

    suspend fun remove() = withContext(io) {
        file.delete()
        _picture.value = null
    }

    /** Not larger than a screen, however large the photo is. */
    private fun read(uri: Uri): Bitmap? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            return ImageDecoder.decodeBitmap(ImageDecoder.createSource(context.contentResolver, uri)) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val scale = LARGEST.toFloat() / maxOf(info.size.width, info.size.height)
                if (scale < 1) {
                    decoder.setTargetSize(
                        (info.size.width * scale).toInt().coerceAtLeast(1), (info.size.height * scale).toInt().coerceAtLeast(1),
                    )
                }
            }
        }
        fun <T> open(read: (java.io.InputStream) -> T): T? = context.contentResolver.openInputStream(uri)?.use(read)
        val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        open { BitmapFactory.decodeStream(it, null, size) }
        val options = BitmapFactory.Options().apply {
            inSampleSize = 1
            while (maxOf(size.outWidth, size.outHeight) / inSampleSize > LARGEST) inSampleSize *= 2
        }
        return open { BitmapFactory.decodeStream(it, null, options) }
    }

    private companion object {
        const val LARGEST = 2400
    }
}
