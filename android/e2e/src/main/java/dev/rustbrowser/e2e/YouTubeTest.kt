package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters

private val REFUSAL = Regex("This content isn.t available")

/** By far the heaviest site of Gate 1. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class YouTubeTest {
    private val app = App()

    @Before
    fun start() = app.start()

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
        var refused = false
        SystemClock.sleep(15_000)
        var sound = false
        var end = SystemClock.uptimeMillis() + 60_000
        while (!sound && SystemClock.uptimeMillis() < end) {
            val check = App.ROBOT_CHECK.find(app.pageTexts() + app.visibleTexts())?.value
            if (check != null) {
                Log.i("E2E", "RESULT online youtube sound: RobotCheck($check)")
                app.screenshot("youtube-robot-check")
                return
            }
            if (REFUSAL in app.pageTexts()) {
                if (refused) {
                    Log.i("E2E", "RESULT online youtube sound: refused, also without the blocker")
                    app.screenshot("youtube-refused")
                    return
                }
                // YouTube says this to machines it does not trust. It must not be our blocker.
                refused = true
                app.tap(By.descStartsWith("About this site"))
                app.tap("Block ads and trackers on this site")
                SystemClock.sleep(3_000)
                app.back()
                SystemClock.sleep(15_000)
                end = SystemClock.uptimeMillis() + 60_000
                continue
            }
            // The player is at the top of the page. Browsers must wait for a tap.
            if (!app.isPlayingSound()) app.device.click(app.device.displayWidth / 2, app.device.displayHeight / 4)
            SystemClock.sleep(6_000)
            sound = app.isPlayingSound()
        }
        app.screenshot("youtube-video")
        Log.i("E2E", "RESULT online youtube sound: playing=$sound\n${app.report()}")
        assertFalse("The blocker keeps the video from playing", refused && sound)
        assertTrue("No sound. Texts: ${app.pageTexts().take(500)}", sound)
    }
}
