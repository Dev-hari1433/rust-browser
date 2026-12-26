package dev.rustbrowser.device

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.text.format.DateUtils
import android.text.format.Formatter
import android.util.Log
import androidx.core.app.NotificationCompat
import dev.rustbrowser.BrowserApplication
import dev.rustbrowser.MainActivity
import dev.rustbrowser.R
import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ffi.DownloadState
import dev.rustbrowser.ui.SpeedMeter

/**
 * Tells outside of the app what becomes of downloads: that one rests, failed or is there.
 * While they run, [DownloadService] shows how far they are.
 */
class DownloadNotices(private val context: Context) {
    private val notifications = NotificationChannels.create(context)
    private var before: Map<ULong, DownloadState>? = null

    /** Call with every change. */
    fun update(downloads: List<DownloadInfo>) {
        val known = before
        before = downloads.associate { it.id to it.state }
        // What was there before the app started is no news.
        if (known == null) return forget(downloads)
        (known.keys - downloads.map { it.id }.toSet()).forEach(::withdraw)
        for (download in changed(known, downloads)) {
            when (download.state) {
                DownloadState.SAVED, DownloadState.PAUSED, DownloadState.FAILED -> show(download)
                else -> withdraw(download.id)
            }
        }
    }

    private fun show(download: DownloadInfo) {
        val isSaved = download.state == DownloadState.SAVED
        val name = download.shownName(context)
        val builder = NotificationCompat.Builder(context, if (isSaved) NotificationChannels.DOWNLOADED else NotificationChannels.DOWNLOADS)
            .setSmallIcon(R.drawable.ic_download)
            .setAutoCancel(true)
            .setContentTitle(name)
            .setContentIntent(showList(context))
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
        when (download.state) {
            DownloadState.SAVED -> {
                val size = Formatter.formatShortFileSize(context, download.received.toLong())
                builder.setContentText(context.getString(R.string.download_done, size)).setCategory(NotificationCompat.CATEGORY_STATUS)
                download.publicUri?.let { builder.setContentIntent(openFile(download, it)) }
            }
            DownloadState.PAUSED -> builder
                .setContentText(context.getString(R.string.download_rests))
                .setProgress(100, download.percent ?: 0, false)
                .addAction(R.drawable.ic_play, context.getString(R.string.resume), command(context, download.id, Command.CONTINUE))
                .addAction(R.drawable.ic_remove, context.getString(R.string.cancel), command(context, download.id, Command.CANCEL))
            else -> builder
                .setContentText(download.error ?: context.getString(R.string.failed))
                .addAction(R.drawable.ic_play, context.getString(R.string.try_again), command(context, download.id, Command.CONTINUE))
        }
        try {
            notifications.notify(TAG, download.id.toInt(), builder.build())
        } catch (error: RuntimeException) {
            Log.w("RustBrowser", "The news about a download cannot be shown", error)
        }
    }

    /** Withdraws the news about downloads that ended with the app, as those of private tabs do. */
    private fun forget(downloads: List<DownloadInfo>) {
        val ids = downloads.map { it.id.toInt() }.toSet()
        notifications.activeNotifications.filter { it.tag == TAG && it.id !in ids }.forEach { notifications.cancel(TAG, it.id) }
    }

    private fun withdraw(id: ULong) = notifications.cancel(TAG, id.toInt())

    private fun openFile(download: DownloadInfo, uri: String): PendingIntent {
        val open = Intent(Intent.ACTION_VIEW)
            .setDataAndType(Uri.parse(uri), download.mime ?: "*/*")
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        // The list, if no app knows what to do with the file.
        if (context.packageManager.resolveActivity(open, 0) == null) return showList(context)
        return PendingIntent.getActivity(context, download.id.toInt(), open, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
    }

    enum class Command { PAUSE, CONTINUE, CANCEL }

    companion object {
        /** Those that are not as they were before. Progress alone is no change. */
        internal fun changed(before: Map<ULong, DownloadState>, now: List<DownloadInfo>) = now.filter { before[it.id] != it.state }

        const val SHOW_LIST = "dev.rustbrowser.SHOW_DOWNLOADS"
        private const val TAG = "download"
        internal const val COMMAND = "dev.rustbrowser.DOWNLOAD"
        internal const val DOWNLOAD = "download"
        internal const val ACTION = "action"

        /** Opens the app with the list of downloads. */
        fun showList(context: Context): PendingIntent = PendingIntent.getActivity(
            context, 0, Intent(context, MainActivity::class.java).setAction(SHOW_LIST), PendingIntent.FLAG_IMMUTABLE,
        )

        fun command(context: Context, id: ULong, command: Command): PendingIntent = PendingIntent.getBroadcast(
            context, id.toInt() * Command.entries.size + command.ordinal,
            Intent(context, DownloadCommands::class.java).setAction(COMMAND).putExtra(DOWNLOAD, id.toLong()).putExtra(ACTION, command.ordinal),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }
}

/**
 * The buttons of the notifications. Android starts the app for them if it has ended it, because
 * a download that rests can wait there for days.
 */
class DownloadCommands : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val id = intent.getLongExtra(DownloadNotices.DOWNLOAD, -1).takeIf { it >= 0 }?.toULong() ?: return
        val command = DownloadNotices.Command.entries.getOrNull(intent.getIntExtra(DownloadNotices.ACTION, -1)) ?: return
        val app = context.applicationContext as BrowserApplication
        // Otherwise only the activity asks for them, and nothing would keep the app alive.
        app.downloads
        app.engine.send {
            when (command) {
                DownloadNotices.Command.PAUSE -> pauseDownload(id)
                DownloadNotices.Command.CONTINUE -> resumeDownload(id)
                DownloadNotices.Command.CANCEL -> removeDownload(id)
            }
        }
    }
}

/** What comes from a private tab is not for everybody who sees the phone. */
fun DownloadInfo.shownName(context: Context): String = if (private) context.getString(R.string.private_file) else fileName

/** Null if the server did not say how much it is. */
val DownloadInfo.percent: Int?
    get() = total?.toLong()?.takeIf { it > 0 }?.let { (received.toLong() * 100 / it).toInt().coerceIn(0, 100) }

/** "12 MB of 40 MB, 3 MB/s, 00:09 left", as far as it is known. */
fun DownloadInfo.progressText(context: Context, meter: SpeedMeter): String {
    fun size(bytes: Long) = Formatter.formatShortFileSize(context, bytes)
    val soFar = size(received.toLong())
    return listOfNotNull(
        total?.let { context.getString(R.string.received_of, soFar, size(it.toLong())) } ?: soFar,
        meter.speed(id)?.let { context.getString(R.string.speed, size(it)) },
        meter.remaining(this)?.let { context.getString(R.string.time_left, DateUtils.formatElapsedTime(it)) },
    ).joinToString(", ")
}
