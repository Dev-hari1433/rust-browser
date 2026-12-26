package dev.rustbrowser.device

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.core.app.NotificationCompat
import dev.rustbrowser.MainActivity
import dev.rustbrowser.R
import org.mozilla.geckoview.WebNotification
import org.mozilla.geckoview.WebNotificationDelegate

/** Shows what websites have to say, if the user allowed them to. */
class SiteNotifications(private val context: Context) : WebNotificationDelegate {
    private val main = Handler(Looper.getMainLooper())
    private val manager = context.getSystemService(NotificationManager::class.java)

    /** By their tags. Another app could only name one, never bring its own. */
    private val shown = HashMap<String, WebNotification>()

    override fun onShowNotification(notification: WebNotification) {
        main.post { show(notification) }
    }

    override fun onCloseNotification(notification: WebNotification) {
        main.post {
            shown.remove(notification.tag)
            manager.cancel(notification.tag, ID)
            notification.dismiss()
        }
    }

    private fun show(notification: WebNotification) {
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, context.getString(R.string.site_notifications), NotificationManager.IMPORTANCE_DEFAULT),
        )
        val open = PendingIntent.getActivity(
            context, notification.tag.hashCode(),
            Intent(context, MainActivity::class.java).setAction(ACTION).putExtra(TAG, notification.tag),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val built = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(notification.title)
            .setContentText(notification.text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(notification.text))
            // Whoever reads it has to know which site it is from.
            .setSubText(notification.source?.let { Uri.parse(it).host })
            .setContentIntent(open)
            .setAutoCancel(true)
            .setSilent(notification.silent)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .build()
        try {
            manager.notify(notification.tag, ID, built)
            shown[notification.tag] = notification
            notification.show()
        } catch (error: RuntimeException) {
            Log.w("RustBrowser", "The notification of a site cannot be shown", error)
            notification.dismiss()
        }
    }

    /** Returns whether the intent came from a notification of a site. */
    fun open(intent: Intent): Boolean {
        if (intent.action != ACTION) return false
        shown.remove(intent.getStringExtra(TAG))?.click()
        return true
    }

    companion object {
        const val CHANNEL = "sites"
        private const val ACTION = "dev.rustbrowser.SITE_NOTIFICATION"
        private const val TAG = "tag"
        private const val ID = 3
    }
}
