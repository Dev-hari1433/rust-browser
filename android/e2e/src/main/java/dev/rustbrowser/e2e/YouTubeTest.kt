package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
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
        assumeTrue("NOT PROVEN: YouTube wants to see a person", outcome is Outcome.Loaded)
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
                Log.i("E2E", "RESULT online youtube sound: RobotCheck($check). NOT PROVEN: YouTube wants to see a person")
                app.screenshot("youtube-robot-check")
                // That is no proof of anything, so it must not look like a success either.
                assumeTrue("NOT PROVEN: YouTube wants to see a person: $check", false)
            }
            if (REFUSAL in app.pageTexts()) {
                if (refused) {
                    Log.i("E2E", "RESULT online youtube sound: NOT PROVEN: YouTube refuses this machine, also without the blocker")
                    app.screenshot("youtube-refused")
                    assumeTrue("NOT PROVEN: YouTube refuses this machine, with the blocker and without it", false)
                }
                // YouTube says this to machines it does not trust. It must not be our blocker.
                refused = true
                app.turnShield()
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

    /**
     * The ads come in the same answers as the video. On YouTube's real pages, such answers have
     * to reach its player without them, and with everything else.
     */
    @Test
    fun c_adsAreTakenOutOfAnswers() {
        app.openSettings()
        app.tapInList("Scripts and styles")
        app.tap("New script")
        app.fill(
            "// ==UserScript==\n// @name Probe\n// @match https://m.youtube.com/*\n// @run-at document-end\n// ==/UserScript==\n" +
                "const answer = window.wrappedJSObject.JSON.parse('{\"adPlacements\":[1],\"playerAds\":[1],\"adSlots\":[1],\"videoDetails\":1}');" +
                "const p = document.createElement('h1'); p.textContent = 'fields: ' + window.wrappedJSObject.Object.keys(answer);" +
                "p.style.cssText = 'position:fixed;top:120px;left:0;z-index:99999;background:#fff;color:#000'; document.documentElement.append(p);",
        )
        app.tap("Save")
        app.see("Probe")
        app.back()
        app.back()
        app.see(App.address)
        app.type("https://m.youtube.com/?probe")
        app.waitUntil("the page's own scripts see no ads", 75_000) {
            Regex("fields: (.*)").find(app.pageTexts())?.also { Log.i("E2E", "RESULT online youtube ${it.value}") }
                ?.groupValues?.get(1)?.trim() == "videoDetails"
        }
        app.screenshot("youtube-ads-cut")

        // And it is the shield that does it.
        app.turnShield()
        SystemClock.sleep(2_000)
        app.back()
        app.waitUntil("without the shield they are there", 75_000) { "fields: adPlacements,playerAds,adSlots,videoDetails" in app.pageTexts() }
        app.turnShield()
    }

    /** The proof that the first test can fail. */
    @Test
    fun d_nothingLoadsInAirplaneMode() {
        app.setAirplaneMode(true)
        try {
            val outcome = app.load("https://m.youtube.com/?fresh=${System.nanoTime()}", Regex("YouTube|Search"), "youtube.com", "youtube-offline")
            assertEquals(Outcome.Failed("LoadError Offline"), outcome)
        } finally {
            app.setAirplaneMode(false)
        }
    }
}
