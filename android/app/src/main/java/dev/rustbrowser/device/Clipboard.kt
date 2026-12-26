package dev.rustbrowser.device

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.util.Log

/** What the user copied. Some phones protect it in ways of their own, and then throw. */
object Clipboard {
    /** Returns whether it worked. */
    fun copy(context: Context, text: String): Boolean = try {
        manager(context).setPrimaryClip(ClipData.newPlainText(null, text))
        true
    } catch (error: RuntimeException) {
        Log.w(TAG, "Could not copy", error)
        false
    }

    /** Unlike reading it, this does not make Android tell the user about it. */
    fun hasText(context: Context): Boolean = try {
        manager(context).run { hasPrimaryClip() && primaryClipDescription?.hasMimeType("text/*") == true }
    } catch (error: RuntimeException) {
        Log.w(TAG, "Could not look at the clipboard", error)
        false
    }

    fun text(context: Context): String? = try {
        manager(context).primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString()
    } catch (error: RuntimeException) {
        Log.w(TAG, "Could not read the clipboard", error)
        null
    }

    private fun manager(context: Context) = context.getSystemService(ClipboardManager::class.java)

    private const val TAG = "RustBrowser"
}
