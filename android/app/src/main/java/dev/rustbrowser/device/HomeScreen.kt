package dev.rustbrowser.device

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.net.Uri
import android.util.Log
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import dev.rustbrowser.MainActivity

/** Icons on the phone's home screen that open a page in this browser. */
object HomeScreen {
    /** Android asks the user where to put it. Returns whether the home screen can do that. */
    fun pin(context: Context, url: String, title: String): Boolean = try {
        ShortcutManagerCompat.requestPinShortcut(context, shortcut(context, url, title), null)
    } catch (error: RuntimeException) {
        // Android throws if the app has just left the screen, and some home screens do too.
        Log.w("RustBrowser", "The home screen did not take the shortcut", error)
        false
    }

    private fun shortcut(context: Context, url: String, title: String): ShortcutInfoCompat {
        val name = title.ifBlank { url }
        return ShortcutInfoCompat.Builder(context, url)
            .setShortLabel(name.take(MAX_NAME))
            .setLongLabel(name)
            .setIcon(IconCompat.createWithAdaptiveBitmap(letter(name)))
            .setIntent(Intent(Intent.ACTION_VIEW, Uri.parse(url), context, MainActivity::class.java))
            .build()
    }

    private fun letter(name: String): Bitmap {
        val bitmap = Bitmap.createBitmap(ICON_SIZE, ICON_SIZE, Bitmap.Config.ARGB_8888)
        val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = 0xFFFFFFFF.toInt()
            textSize = ICON_SIZE * 0.35f
            textAlign = Paint.Align.CENTER
            isFakeBoldText = true
        }
        Canvas(bitmap).run {
            drawColor(0xFFB7410E.toInt())
            val middle = ICON_SIZE / 2f
            drawText(name.first().uppercase(), middle, middle - (paint.ascent() + paint.descent()) / 2, paint)
        }
        return bitmap
    }

    private const val ICON_SIZE = 432
    private const val MAX_NAME = 24
}
