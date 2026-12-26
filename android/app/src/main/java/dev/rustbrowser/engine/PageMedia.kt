package dev.rustbrowser.engine

import android.graphics.Bitmap
import android.os.SystemClock
import androidx.annotation.MainThread
import org.mozilla.geckoview.GeckoSession
import org.mozilla.geckoview.MediaSession

/** Width and height of a video, in its own pixels. */
data class VideoSize(val width: Int, val height: Int)

/** What a page plays, for the controls that Android shows outside of it. */
data class Playback(
    val tab: ULong,
    val private: Boolean,
    val playing: Boolean,
    val title: String? = null,
    val artist: String? = null,
    val album: String? = null,
    val artwork: Bitmap? = null,
    /** In seconds. Null if unknown, or without an end. */
    val duration: Double? = null,
    val position: Double = 0.0,
    val speed: Double = 1.0,
    /** When [position] was right, in milliseconds since the phone started. */
    val measured: Long = 0,
    /** What the page knows how to do. */
    val actions: Set<MediaAction> = emptySet(),
    /** Null unless a video fills the screen. */
    val fullScreen: VideoSize? = null,
    /** The video that someone watches in the page itself. */
    val inPage: VideoSize? = null,
)

enum class MediaAction { PLAY, PAUSE, STOP, NEXT, PREVIOUS, FORWARD, BACK, SEEK }

sealed interface MediaCommand {
    data class Do(val action: MediaAction) : MediaCommand

    /** Whether the video covers the page, for a window that has no room for more. */
    data class Fill(val on: Boolean) : MediaCommand

    data class SeekTo(val seconds: Double) : MediaCommand

    /** Forward, or back if it is less than zero. Works in every video, whatever the page offers. */
    data class Skip(val seconds: Int) : MediaCommand

    /** Another app makes sound, and has said whether that is over soon. */
    data class Interrupted(val shortly: Boolean) : MediaCommand

    data object Resumed : MediaCommand
}

/** Follows what one page plays. */
@MainThread
class PageMedia(private val page: Page, private val onChange: (Page) -> Unit) : MediaSession.Delegate {
    private var session: MediaSession? = null

    /** Null while the page has nothing to play. */
    var playback: Playback? = null
        private set

    /** The page says so before Android hears that anything plays, or after. */
    var inPage: VideoSize? = null
        set(value) {
            field = value
            if (playback != null) update { this }
        }

    fun carryOut(command: MediaCommand) {
        val session = session ?: return
        when (command) {
            is MediaCommand.Do -> when (command.action) {
                MediaAction.PLAY -> session.play()
                MediaAction.PAUSE -> session.pause()
                MediaAction.STOP -> session.stop()
                MediaAction.NEXT -> session.nextTrack()
                MediaAction.PREVIOUS -> session.previousTrack()
                MediaAction.FORWARD -> session.seekForward()
                MediaAction.BACK -> session.seekBackward()
                MediaAction.SEEK -> Unit
            }
            // Only the extension can.
            is MediaCommand.Fill -> Unit
            is MediaCommand.SeekTo -> session.seekTo(command.seconds, false)
            // Only without the extension, which knows any video.
            is MediaCommand.Skip -> if (command.seconds > 0) session.seekForward() else session.seekBackward()
            is MediaCommand.Interrupted -> session.notifySystemAudioFocusChange(
                if (command.shortly) MediaSession.SYSTEM_AUDIO_FOCUS_TRANSIENT_LOSS else MediaSession.SYSTEM_AUDIO_FOCUS_PERMANENT_LOSS,
            )
            MediaCommand.Resumed -> session.notifySystemAudioFocusChange(MediaSession.SYSTEM_AUDIO_FOCUS_GAIN)
        }
    }

    /** The page is gone, and so is what it played. */
    fun forget() {
        session = null
        if (playback == null) return
        playback = null
        onChange(page)
    }

    private fun update(change: Playback.() -> Playback) {
        val before = playback ?: Playback(page.tab, page.private, playing = false)
        val after = before.change().copy(inPage = inPage)
        if (after == playback) return
        playback = after
        onChange(page)
    }

    override fun onActivated(session: GeckoSession, mediaSession: MediaSession) {
        this.session = mediaSession
        update { this }
    }

    override fun onDeactivated(session: GeckoSession, mediaSession: MediaSession) = forget()

    override fun onMetadata(session: GeckoSession, mediaSession: MediaSession, meta: MediaSession.Metadata) {
        val isSame = playback?.title == meta.title && playback?.artist == meta.artist
        update { copy(title = meta.title, artist = meta.artist, album = meta.album, artwork = artwork.takeIf { isSame }) }
        meta.artwork?.getBitmap(ARTWORK_SIZE)?.accept(
            { picture -> if (picture != null && playback?.title == meta.title) update { copy(artwork = picture) } },
            // It has a picture that Gecko cannot read, or that did not load.
            {},
        )
    }

    override fun onFeatures(session: GeckoSession, mediaSession: MediaSession, features: Long) =
        update { copy(actions = FEATURES.filterKeys { features and it != 0L }.values.toSet()) }

    override fun onPlay(session: GeckoSession, mediaSession: MediaSession) {
        this.session = mediaSession
        update { copy(playing = true, position = now(), measured = SystemClock.elapsedRealtime()) }
    }

    override fun onPause(session: GeckoSession, mediaSession: MediaSession) =
        update { copy(playing = false, position = now(), measured = SystemClock.elapsedRealtime()) }

    override fun onStop(session: GeckoSession, mediaSession: MediaSession) =
        update { copy(playing = false, position = 0.0, measured = SystemClock.elapsedRealtime()) }

    override fun onPositionState(session: GeckoSession, mediaSession: MediaSession, state: MediaSession.PositionState) =
        update {
            copy(
                duration = state.duration.takeIf { it.isFinite() && it > 0 },
                position = state.position,
                speed = state.playbackRate,
                measured = SystemClock.elapsedRealtime(),
            )
        }

    override fun onFullscreen(
        session: GeckoSession,
        mediaSession: MediaSession,
        enabled: Boolean,
        meta: MediaSession.ElementMetadata?,
    ) {
        this.session = mediaSession
        val size = meta?.takeIf { enabled && it.width > 0 && it.height > 0 }
            ?.let { VideoSize(it.width.toInt(), it.height.toInt()) }
        update { copy(fullScreen = size) }
    }

    private companion object {
        const val ARTWORK_SIZE = 512

        val FEATURES = mapOf(
            MediaSession.Feature.PLAY to MediaAction.PLAY,
            MediaSession.Feature.PAUSE to MediaAction.PAUSE,
            MediaSession.Feature.STOP to MediaAction.STOP,
            MediaSession.Feature.NEXT_TRACK to MediaAction.NEXT,
            MediaSession.Feature.PREVIOUS_TRACK to MediaAction.PREVIOUS,
            MediaSession.Feature.SEEK_FORWARD to MediaAction.FORWARD,
            MediaSession.Feature.SEEK_BACKWARD to MediaAction.BACK,
            MediaSession.Feature.SEEK_TO to MediaAction.SEEK,
        )
    }
}

/** Where it is by now, as pages only say so now and then. */
fun Playback.now(at: Long = SystemClock.elapsedRealtime()): Double {
    val moved = if (playing && measured > 0) (at - measured) / 1000.0 * speed else 0.0
    return (position + moved).coerceIn(0.0, duration ?: Double.MAX_VALUE)
}
