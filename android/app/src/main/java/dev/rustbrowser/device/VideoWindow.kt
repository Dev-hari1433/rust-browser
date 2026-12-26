package dev.rustbrowser.device

import android.app.Activity
import android.app.PictureInPictureParams
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import android.util.Rational
import dev.rustbrowser.engine.Playback
import dev.rustbrowser.engine.VideoSize

/** The small window that a video in full screen moves into when the app is left. */
class VideoWindow(private val activity: Activity) {
    private val isPossible = activity.packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)
    private var video: VideoSize? = null

    /** Has to know in advance: with gestures, Android 12 and later open the window themselves. */
    fun update(allowed: Boolean, fullScreen: Boolean, playback: Playback?) {
        val next = playback?.takeIf { allowed && fullScreen && it.playing }?.fullScreen
        if (next == video) return
        video = next
        if (!isPossible || Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return
        attempt { activity.setPictureInPictureParams(params(next).setAutoEnterEnabled(next != null).build()) }
    }

    /** The user presses the home button. */
    fun onLeaving() {
        val video = video ?: return
        if (!isPossible || Build.VERSION.SDK_INT >= Build.VERSION_CODES.S || activity.isInPictureInPictureMode) return
        attempt { activity.enterPictureInPictureMode(params(video).build()) }
    }

    private fun params(video: VideoSize?) = PictureInPictureParams.Builder().apply {
        if (video != null) setAspectRatio(shape(video))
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

        /** How to hold the phone for a page in full screen. */
        internal fun orientation(wanted: Int?, video: VideoSize?): Int = when {
            wanted != null -> wanted
            video == null -> ActivityInfo.SCREEN_ORIENTATION_FULL_USER
            video.width > video.height -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            else -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
        }
    }
}
