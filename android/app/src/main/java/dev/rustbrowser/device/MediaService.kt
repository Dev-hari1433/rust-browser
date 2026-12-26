package dev.rustbrowser.device

import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import dev.rustbrowser.BrowserApplication
import dev.rustbrowser.engine.MediaAction
import dev.rustbrowser.engine.MediaCommand
import dev.rustbrowser.engine.Playback
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/** Shows what plays, and so keeps Android from stopping it once the app is left. */
class MediaService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val controls by lazy { (application as BrowserApplication).media }
    private var updates: Job? = null
    private var latestStart = 0

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        latestStart = startId
        stay()
        updates?.cancel()
        updates = scope.launch {
            var shown: Any? = null
            controls.playback.collect { now ->
                if (now == null) {
                    end()
                } else if (now.looks != shown) {
                    shown = now.looks
                    // While it is paused, the notification can be swiped away.
                    if (now.playing) stay() else pause()
                }
            }
        }
        return START_NOT_STICKY
    }

    /** What the notification shows. Android moves the time on by itself. */
    private val Playback.looks get() = listOf(playing, title, artist, artwork, actions)

    private fun stay() {
        val type =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK else 0
        ForegroundWork.stay(this, ID, controls.notification(), type)
    }

    private fun pause() {
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_DETACH)
        try {
            getSystemService(NotificationManager::class.java).notify(ID, controls.notification())
        } catch (error: RuntimeException) {
            Log.w("RustBrowser", "The media controls cannot be shown", error)
        }
    }

    private fun end() {
        if (!stopSelfResult(latestStart)) return
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        getSystemService(NotificationManager::class.java).cancel(ID)
    }

    override fun onTimeout(startId: Int) = end()

    override fun onTaskRemoved(rootIntent: Intent?) {
        // The app was swiped away, and that is how people end things.
        (application as BrowserApplication).engine.control(MediaCommand.Do(MediaAction.PAUSE))
        end()
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    private companion object {
        const val ID = 2
    }
}
