package dev.rustbrowser.device

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.util.Log
import androidx.core.content.ContextCompat
import dev.rustbrowser.MainActivity
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.MediaAction
import dev.rustbrowser.engine.MediaCommand
import dev.rustbrowser.engine.Playback
import dev.rustbrowser.engine.now
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/**
 * Tells Android what pages play: for the notification and the lock screen, for headphones, and
 * for other apps that want to be heard. [MediaService] keeps the app alive meanwhile.
 */
class MediaControls(
    private val context: Context,
    private val engine: BrowserEngine,
    private val scope: CoroutineScope,
) {
    val playback: StateFlow<Playback?> get() = engine.playback

    private val notifications = context.getSystemService(NotificationManager::class.java)
    private val audio = context.getSystemService(AudioManager::class.java)
    private var session: MediaSession? = null

    /** Whether other apps were told to be silent. */
    private var focused = false
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                .build(),
        )
        .setOnAudioFocusChangeListener(::onFocus)
        .build()

    fun start() {
        NotificationChannels.create(context)
        ContextCompat.registerReceiver(
            context,
            object : BroadcastReceiver() {
                override fun onReceive(context: Context, intent: Intent) {
                    val action = MediaAction.entries.getOrNull(intent.getIntExtra(ACTION, -1))
                    // Also when headphones are pulled out: nobody wants the loudspeaker then.
                    engine.control(
                        when (action) {
                            MediaAction.FORWARD -> MediaCommand.Skip(SKIP)
                            MediaAction.BACK -> MediaCommand.Skip(-SKIP)
                            else -> MediaCommand.Do(action ?: MediaAction.PAUSE)
                        },
                    )
                }
            },
            IntentFilter(COMMAND).apply { addAction(AudioManager.ACTION_AUDIO_BECOMING_NOISY) },
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        scope.launch {
            var before: Playback? = null
            playback.collect { now ->
                try {
                    update(now, wasPlaying = before?.playing == true)
                } catch (error: RuntimeException) {
                    // The page plays on without controls.
                    Log.w(TAG, "The media controls failed", error)
                }
                before = now
            }
        }
    }

    private fun update(playback: Playback?, wasPlaying: Boolean) {
        if (playback == null) {
            session?.release()
            session = null
            release()
            return
        }
        val session = session ?: MediaSession(context, TAG).also {
            session = it
            it.setCallback(Commands())
            it.isActive = true
        }
        session.setMetadata(playback.metadata())
        session.setPlaybackState(playback.state())
        if (playback.playing && !wasPlaying) {
            if (!focused) focused = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
            ForegroundWork.begin(context, MediaService::class.java)
        }
    }

    private fun release() {
        if (focused) audio.abandonAudioFocusRequest(focus)
        focused = false
    }

    private fun onFocus(change: Int) {
        when (change) {
            AudioManager.AUDIOFOCUS_GAIN -> engine.control(MediaCommand.Resumed)
            AudioManager.AUDIOFOCUS_LOSS -> {
                release()
                engine.control(MediaCommand.Interrupted(shortly = false))
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> engine.control(MediaCommand.Interrupted(shortly = true))
            // Android itself makes it quieter for a moment.
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> Unit
        }
    }

    /** From the lock screen, the notification, headphones, a car or a watch. */
    private inner class Commands : MediaSession.Callback() {
        private fun send(action: MediaAction) = engine.control(MediaCommand.Do(action))

        override fun onPlay() = send(MediaAction.PLAY)
        override fun onPause() = send(MediaAction.PAUSE)
        override fun onStop() = send(MediaAction.STOP)
        override fun onSkipToNext() = send(MediaAction.NEXT)
        override fun onSkipToPrevious() = send(MediaAction.PREVIOUS)
        override fun onFastForward() = send(MediaAction.FORWARD)
        override fun onRewind() = send(MediaAction.BACK)
        override fun onSeekTo(pos: Long) = engine.control(MediaCommand.SeekTo(pos / 1000.0))
    }

    // --- What Android shows ---

    /** What somebody watches in a private tab is not for the lock screen, nor for other apps. */
    private val Playback.shownTitle: String
        get() = title?.takeUnless { private || it.isBlank() }
            ?: context.getString(if (private) R.string.media_private else R.string.media_untitled)

    private fun Playback.metadata(): MediaMetadata = MediaMetadata.Builder().apply {
        putString(MediaMetadata.METADATA_KEY_TITLE, shownTitle)
        duration?.let { putLong(MediaMetadata.METADATA_KEY_DURATION, (it * 1000).toLong()) }
        if (!private) {
            putString(MediaMetadata.METADATA_KEY_ARTIST, artist)
            putString(MediaMetadata.METADATA_KEY_ALBUM, album)
            artwork?.let { putBitmap(MediaMetadata.METADATA_KEY_ART, it) }
        }
    }.build()

    private fun Playback.state(): PlaybackState {
        val known = actions.sumOf { ACTIONS[it] ?: 0L }
        val always = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE
        return PlaybackState.Builder()
            .setActions(known or always)
            .setState(
                if (playing) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED,
                (now() * 1000).toLong(), if (playing) speed.toFloat() else 0f,
            )
            .build()
    }

    /** Also when nothing plays any more, because the service has to show something first. */
    fun notification(): Notification {
        val playback = playback.value
        val open = PendingIntent.getActivity(
            context, 0, Intent(context, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        val buttons = buildList {
            if (playback != null && MediaAction.PREVIOUS in playback.actions) {
                add(button(R.drawable.ic_previous, R.string.media_previous, MediaAction.PREVIOUS))
            }
            add(
                if (playback?.playing == true) button(R.drawable.ic_pause, R.string.media_pause, MediaAction.PAUSE)
                else button(R.drawable.ic_play, R.string.media_play, MediaAction.PLAY),
            )
            if (playback != null && MediaAction.NEXT in playback.actions) {
                add(button(R.drawable.ic_next, R.string.media_next, MediaAction.NEXT))
            }
        }
        return Notification.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(playback?.shownTitle ?: context.getString(R.string.media_untitled))
            .setContentText(playback?.artist.takeUnless { playback?.private == true })
            .setLargeIcon(playback?.artwork.takeUnless { playback?.private == true })
            .setContentIntent(open)
            .setCategory(Notification.CATEGORY_TRANSPORT)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(playback?.playing == true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .apply { buttons.forEach(::addAction) }
            .setStyle(
                Notification.MediaStyle()
                    .setMediaSession(session?.sessionToken)
                    .setShowActionsInCompactView(*IntArray(buttons.size) { it }),
            )
            .build()
    }

    private fun button(icon: Int, label: Int, action: MediaAction): Notification.Action =
        Notification.Action.Builder(Icon.createWithResource(context, icon), context.getString(label), command(context, action)).build()

    companion object {
        /** How far the buttons of the small window skip, in seconds. */
        const val SKIP = 10

        /** What a button outside of the app sends to have something done. */
        fun command(context: Context, action: MediaAction): PendingIntent = PendingIntent.getBroadcast(
            context, action.ordinal, Intent(COMMAND).setPackage(context.packageName).putExtra(ACTION, action.ordinal),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )

        private const val TAG = "RustBrowser"
        private const val CHANNEL = NotificationChannels.MEDIA
        private const val COMMAND = "dev.rustbrowser.MEDIA"
        private const val ACTION = "action"

        private val ACTIONS = mapOf(
            MediaAction.STOP to PlaybackState.ACTION_STOP,
            MediaAction.NEXT to PlaybackState.ACTION_SKIP_TO_NEXT,
            MediaAction.PREVIOUS to PlaybackState.ACTION_SKIP_TO_PREVIOUS,
            MediaAction.FORWARD to PlaybackState.ACTION_FAST_FORWARD,
            MediaAction.BACK to PlaybackState.ACTION_REWIND,
            MediaAction.SEEK to PlaybackState.ACTION_SEEK_TO,
        )
    }
}
