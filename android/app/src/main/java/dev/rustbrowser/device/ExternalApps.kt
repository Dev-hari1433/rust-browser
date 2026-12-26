package dev.rustbrowser.device

import android.content.ActivityNotFoundException
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import dev.rustbrowser.MainActivity
import dev.rustbrowser.R

/** Everything that hands something to another app. Functions return whether one took it. */
object ExternalApps {
    /** Opens a link such as `tel:` or `intent:`, after the user agreed to it. */
    fun openLink(context: Context, url: String): Boolean {
        val intent = linkIntent(url) ?: return false
        return start(context, intent)
    }

    /**
     * What a page may ask for. It gets to choose an app and an address, but neither one
     * particular screen of an app nor access to files of this one.
     */
    internal fun linkIntent(url: String): Intent? {
        val intent = if (url.startsWith("intent:", ignoreCase = true)) {
            runCatching { Intent.parseUri(url, Intent.URI_INTENT_SCHEME) }.getOrNull() ?: return null
        } else {
            Intent(Intent.ACTION_VIEW, Uri.parse(url))
        }
        if (intent.data?.scheme?.lowercase() in setOf("file", "content", "javascript", "data")) return null
        return intent.apply {
            component = null
            selector = null
            clipData = null
            flags = 0
            addCategory(Intent.CATEGORY_BROWSABLE)
        }
    }

    fun share(context: Context, text: String): Boolean = start(
        context,
        Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), null),
    )

    /** Lets the user pick another browser or player for a page, but not this app again. */
    fun openPage(context: Context, url: String): Boolean {
        val view = Intent(Intent.ACTION_VIEW, Uri.parse(url)).addCategory(Intent.CATEGORY_BROWSABLE)
        val own = arrayOf(ComponentName(context, MainActivity::class.java))
        return start(context, Intent.createChooser(view, null).putExtra(Intent.EXTRA_EXCLUDE_COMPONENTS, own))
    }

    /** Where Android lets the user choose the default browser. */
    fun chooseDefaultBrowser(context: Context): Boolean =
        start(context, Intent(Settings.ACTION_MANAGE_DEFAULT_APPS_SETTINGS))

    fun openFile(context: Context, uri: String, mime: String?): Boolean = start(
        context,
        Intent(Intent.ACTION_VIEW)
            .setDataAndType(Uri.parse(uri), mime ?: "*/*")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
    )

    fun shareFile(context: Context, uri: String, mime: String?): Boolean {
        val send = Intent(Intent.ACTION_SEND)
            .setType(mime ?: "*/*")
            .putExtra(Intent.EXTRA_STREAM, Uri.parse(uri))
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        return start(context, Intent.createChooser(send, context.getString(R.string.share)))
    }

    private fun start(context: Context, intent: Intent): Boolean = try {
        context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        true
    } catch (_: ActivityNotFoundException) {
        false
    } catch (_: SecurityException) {
        // The app keeps this screen to itself.
        false
    }
}
