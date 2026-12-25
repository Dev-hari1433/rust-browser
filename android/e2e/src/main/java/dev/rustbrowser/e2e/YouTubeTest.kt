package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters

/** By far the heaviest site of Gate 1. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class YouTubeTest {
    private val app = App()

    /**
     * YouTube draws something with WebGL. The graphics of the emulators hang in that for good,
     * of the whole device and not just of this app, so here the engine has to do without it.
     */
    @Before
    fun start() {
        app.switchWebGl(false)
        app.start()
    }

    @After
    fun restore() = app.switchWebGl(true)

    @Test
    fun a_theSiteLoads() {
        val outcome = app.load("https://m.youtube.com", Regex("YouTube|Search"), "youtube.com")
        Log.i("E2E", "RESULT online youtube.com: $outcome")
        assertFalse(outcome.toString(), outcome is Outcome.Failed)
    }

    /** Plays a video and asks Android whether the app is making sound. */
    @Test
    fun b_aVideoPlaysWithSound() {
        app.type("https://m.youtube.com/watch?v=aqz-KE-bpKQ")
        SystemClock.sleep(15_000)
        var sound = false
        val end = SystemClock.uptimeMillis() + 60_000
        while (!sound && SystemClock.uptimeMillis() < end) {
            val check = App.ROBOT_CHECK.find(app.pageTexts() + app.visibleTexts())?.value
            if (check != null) {
                Log.i("E2E", "RESULT online youtube sound: RobotCheck($check)")
                app.screenshot("youtube-robot-check")
                return
            }
            // The player is at the top of the page. Browsers must wait for a tap.
            if (!app.isPlayingSound()) app.device.click(app.device.displayWidth / 2, app.device.displayHeight / 4)
            SystemClock.sleep(6_000)
            sound = app.isPlayingSound()
        }
        app.screenshot("youtube-video")
        Log.i("E2E", "RESULT online youtube sound: playing=$sound\n${app.report()}")
        assertTrue("No sound. Texts: ${app.pageTexts().take(500)}", sound)
    }
}
