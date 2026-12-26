package dev.rustbrowser.device

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.provider.Settings
import dev.rustbrowser.R
import dev.rustbrowser.ui.ChannelState

/** The kinds of notifications, which Android's settings list by name. */
object NotificationChannels {
    /** How far downloads are. */
    const val DOWNLOADS = "downloads"

    /** That one is there. */
    const val DOWNLOADED = "downloaded"
    const val MEDIA = "media"
    const val SITES = "sites"

    /** Android ignores what it knows already, and keeps what the user chose. */
    fun create(context: Context): NotificationManager {
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannels(
            listOf(
                NotificationChannel(DOWNLOADS, context.getString(R.string.downloads), NotificationManager.IMPORTANCE_LOW),
                NotificationChannel(DOWNLOADED, context.getString(R.string.downloaded_channel), NotificationManager.IMPORTANCE_DEFAULT)
                    .apply { setSound(null, null) },
                NotificationChannel(MEDIA, context.getString(R.string.media_channel), NotificationManager.IMPORTANCE_LOW)
                    .apply { setShowBadge(false) },
                NotificationChannel(SITES, context.getString(R.string.site_notifications), NotificationManager.IMPORTANCE_DEFAULT),
            ),
        )
        return manager
    }

    fun areAllowed(context: Context) = context.getSystemService(NotificationManager::class.java).areNotificationsEnabled()

    fun states(context: Context): List<ChannelState> {
        val manager = create(context)
        val names = listOf(DOWNLOADS to R.string.downloads, DOWNLOADED to R.string.downloaded_channel, MEDIA to R.string.media_channel, SITES to R.string.site_notifications)
        return names.map { (id, name) ->
            val shown = manager.areNotificationsEnabled() &&
                manager.getNotificationChannel(id)?.importance != NotificationManager.IMPORTANCE_NONE
            ChannelState(id, name, shown)
        }
    }

    /** What the app itself may not change. */
    fun openSettings(context: Context, channel: String?) {
        val intent = if (channel == null) {
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
        } else {
            Intent(Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_CHANNEL_ID, channel)
        }
        try {
            context.startActivity(intent.putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName))
        } catch (_: ActivityNotFoundException) {
            // Nothing to open on a device without such settings.
        }
    }
}
