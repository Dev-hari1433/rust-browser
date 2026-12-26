package dev.rustbrowser.device

import android.app.Activity
import android.app.PictureInPictureParams
import android.app.RemoteAction
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.graphics.Rect
import android.graphics.drawable.Icon
import android.os.Build
import android.util.Log
import android.util.Rational
import dev.rustbrowser.R
import dev.rustbrowser.engine.MediaAction
import dev.rustbrowser.engine.Playback
import dev.rustbrowser.engine.VideoSize
import kotlin.math.roundToInt
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** The small window that a video moves into when the app is left. */
class VideoWindow(
    private val activity: Activity,
    /** Lets a video that is only a part of its page cover it, or not any more. */
    private val fill: (Boolean) -> Unit,
) {
    private val isPossible = activity.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)
    private val _small = MutableStateFlow(false)

    /** Whether the app is that window right now. */
    val small: StateFlow<Boolean> = _small.asStateFlow()

    private data class Plan(val video: VideoSize, val playing: Boolean, val allowed: Boolean, val inPage: Boolean, val area: Rect?) {
        /** A video that rests does not follow the user out of the app. */
        val opens get() = playing && allowed
    }

    private var plan: Plan? = null
    private var sent: Plan? = null

    /** Has to know in advance: with gestures, Android 12 and later open the window themselves. */
    fun update(allowed: Boolean, allowedInPage: Boolean, fullScreen: Boolean, playback: Playback?) {
        val full = playback?.fullScreen?.takeIf { fullScreen }
        // A game or a picture in full screen is not what plays.
        val inPage = playback?.inPage?.takeIf { !fullScreen }
        plan = when {
            full != null -> Plan(full, playback.playing, allowed, inPage = false, plan?.takeIf { !it.inPage }?.area)
            inPage != null -> Plan(inPage, playback.playing, allowedInPage, inPage = true, area = null)
            else -> null
        }
        send()
    }

    /** The window has another size, so the video is elsewhere in it. */
    fun onLayout(width: Int, height: Int) {
        val now = plan?.takeIf { !it.inPage } ?: return
        if (_small.value || width <= 0 || height <= 0) return
        val (left, top, right, bottom) = place(now.video, width, height)
        plan = now.copy(area = Rect(left, top, right, bottom))
        send()
    }

    fun onChanged(small: Boolean) {
        _small.value = small
        if (!small || plan?.inPage == true) fill(small)
    }

    private fun send() {
        val now = plan
        if (now == sent || !isPossible) return
        // Before Android 12, only the window itself needs to hear of changes.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S && !_small.value) return
        sent = now
        attempt { activity.setPictureInPictureParams(params(now)) }
    }

    /** The user presses the home button. */
    fun onLeaving() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) open()
    }

    /** Also for the Back button, which Android does not count as leaving. Returns whether it opens. */
    fun open(): Boolean {
        val now = plan?.takeIf { it.opens } ?: return false
        if (!isPossible || activity.isInPictureInPictureMode) return false
        var opens = false
        attempt { opens = activity.enterPictureInPictureMode(params(now)) }
        return opens
    }

    private fun params(plan: Plan?): PictureInPictureParams = PictureInPictureParams.Builder().apply {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            setAutoEnterEnabled(plan?.opens == true)
            // The picture grows and shrinks with the window, without a black moment.
            setSeamlessResizeEnabled(true)
        }
        if (plan == null) return@apply
        setAspectRatio(shape(plan.video))
        setSourceRectHint(plan.area)
        // Android adds a button to close it, and one to make it large again.
        setActions(
            listOf(
                action(R.drawable.ic_back_10, R.string.media_back, MediaAction.BACK),
                if (plan.playing) action(R.drawable.ic_pause, R.string.media_pause, MediaAction.PAUSE)
                else action(R.drawable.ic_play, R.string.media_play, MediaAction.PLAY),
                action(R.drawable.ic_forward_10, R.string.media_forward, MediaAction.FORWARD),
            ),
        )
    }.build()

    private fun action(icon: Int, label: Int, action: MediaAction): RemoteAction {
        val name = activity.getString(label)
        return RemoteAction(Icon.createWithResource(activity, icon), name, name, MediaControls.command(activity, action))
    }

    /** Refused for example while the screen is locked, or by the user's choice for this app. */
    private fun attempt(action: () -> Unit) {
        try {
            action()
        } catch (error: RuntimeException) {
            Log.w("RustBrowser", "There is no window for the video", error)
        }
    }

    companion object {
        /** Android refuses windows that are narrower or wider than that. */
        private const val WIDEST = 2.39

        internal fun shape(video: VideoSize): Rational {
            val ratio = video.width.toDouble() / video.height
            return when {
                ratio > WIDEST -> Rational(239, 100)
                ratio < 1 / WIDEST -> Rational(100, 239)
                else -> Rational(video.width, video.height)
            }
        }

        /** Left, top, right and bottom of the video in the middle of a window. */
        internal fun place(video: VideoSize, width: Int, height: Int): List<Int> {
            val scale = minOf(width.toDouble() / video.width, height.toDouble() / video.height)
            val left = ((width - video.width * scale) / 2).roundToInt()
            val top = ((height - video.height * scale) / 2).roundToInt()
            return listOf(left, top, width - left, height - top)
        }

        /** How to hold the phone for a page in full screen. */
        internal fun orientation(wanted: Int?, video: VideoSize?): Int = when {
            wanted != null -> wanted
            video == null -> ActivityInfo.SCREEN_ORIENTATION_FULL_USER
            video.width > video.height -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            else -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
        }
    }
}
