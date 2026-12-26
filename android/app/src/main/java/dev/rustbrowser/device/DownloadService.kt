package dev.rustbrowser.device

import android.app.Notification
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.SystemClock
import android.util.Log
import androidx.core.app.NotificationCompat
import dev.rustbrowser.BrowserApplication
import dev.rustbrowser.R
import dev.rustbrowser.ffi.DownloadInfo
import dev.rustbrowser.ui.SpeedMeter
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Shows the progress of downloads, and so keeps Android from stopping them. */
class DownloadService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val notifications by lazy { getSystemService(NotificationManager::class.java) }
    private var updates: Job? = null
    private var latestStart = 0
    private val meter = SpeedMeter()

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val downloads = (application as BrowserApplication).engine.downloads
        NotificationChannels.create(this)
        latestStart = startId
        val type =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC else 0
        // Has to happen at once, even if the download is already over.
        if (!ForegroundWork.stay(this, ID, notification(downloads.value.filter { it.isActive }), type)) {
            // The downloads go on while the app lives.
            stopSelfResult(startId)
            return START_NOT_STICKY
        }
        updates?.cancel()
        updates = scope.launch {
            downloads.collect { all ->
                val active = all.filter { it.isActive }
                if (active.isEmpty()) {
                    // Not if another download has just asked for the service again.
                    stopSelfResult(latestStart)
                } else {
                    meter.update(active, SystemClock.elapsedRealtime())
                    show(active)
                    // Android drops notifications that change more often than that.
                    delay(UPDATE_MS)
                }
            }
        }
        return START_NOT_STICKY
    }

    /** Android 15 allows six hours a day. */
    override fun onTimeout(startId: Int, fgsType: Int) = expire()

    /** The few minutes that are left once those hours are used up. */
    override fun onTimeout(startId: Int) = expire()

    private fun expire() {
        updates?.cancel()
        stopSelfResult(latestStart)
    }

    private fun show(active: List<DownloadInfo>) {
        try {
            notifications.notify(ID, notification(active))
        } catch (error: RuntimeException) {
            // Some phones throw if there are too many of them. The download does not need it.
            Log.w("RustBrowser", "The progress of downloads cannot be shown", error)
        }
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    private fun notification(active: List<DownloadInfo>): Notification {
        val single = active.singleOrNull()
        val total = active.sumOf { it.total?.toLong() ?: 0 }
        val known = active.isNotEmpty() && active.all { it.total != null } && total > 0
        val percent = if (known) (active.sumOf { it.received.toLong() } * 100 / total).toInt() else 0
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_download)
            .setContentTitle(
                single?.shownName(this)
                    ?: resources.getQuantityString(R.plurals.downloading, active.size, active.size),
            )
            .setProgress(100, percent, !known)
            .setSubText(if (known) getString(R.string.percent, percent) else null)
            .setContentIntent(DownloadNotices.showList(this))
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .apply { if (single != null) describe(single) else list(active) }
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            // File names say what someone reads; the lock screen shows only the app's name.
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .build()
    }

    private fun NotificationCompat.Builder.describe(download: DownloadInfo) {
        val context = this@DownloadService
        setContentText(download.progressText(context, meter))
        val pause = DownloadNotices.command(context, download.id, DownloadNotices.Command.PAUSE)
        val cancel = DownloadNotices.command(context, download.id, DownloadNotices.Command.CANCEL)
        addAction(R.drawable.ic_pause, getString(R.string.pause), pause)
        addAction(R.drawable.ic_remove, getString(R.string.cancel), cancel)
    }

    private fun NotificationCompat.Builder.list(active: List<DownloadInfo>) {
        val context = this@DownloadService
        val lines = NotificationCompat.InboxStyle()
        for (download in active.take(MAX_LINES)) {
            val name = download.shownName(context)
            lines.addLine(download.percent?.let { getString(R.string.with_state, name, getString(R.string.percent, it)) } ?: name)
        }
        setStyle(lines)
    }

    private companion object {
        const val MAX_LINES = 6
        const val CHANNEL = NotificationChannels.DOWNLOADS
        const val ID = 1
        const val UPDATE_MS = 500L
    }
}
