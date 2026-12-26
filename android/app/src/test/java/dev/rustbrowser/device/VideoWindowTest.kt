package dev.rustbrowser.device

import android.content.pm.ActivityInfo
import dev.rustbrowser.engine.VideoSize
import org.junit.Assert.assertEquals
import org.junit.Test

class VideoWindowTest {
    @Test
    fun thePhoneTurnsTheWayTheVideoIsMade() {
        val wide = VideoSize(1920, 1080)
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE, VideoWindow.orientation(null, wide))
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT, VideoWindow.orientation(null, VideoSize(1080, 1920)))
        // Games and pictures in full screen turn with the phone.
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_FULL_USER, VideoWindow.orientation(null, null))
        // What the page asks for comes first.
        val portrait = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        assertEquals(portrait, VideoWindow.orientation(portrait, wide))
    }

    @Test
    fun theSmallWindowGrowsOutOfTheVideo() {
        val wide = VideoSize(1920, 1080)
        assertEquals("black at the sides", listOf(210, 0, 2190, 1114), VideoWindow.place(wide, 2400, 1114).map { it })
        assertEquals("black above and below", listOf(0, 896, 1080, 1504), VideoWindow.place(wide, 1080, 2400))
    }
}
