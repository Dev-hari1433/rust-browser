package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** What Android and the browser do around a video, with one that behaves like those of YouTube. */
@RunWith(AndroidJUnit4::class)
class VideoTest : FeatureTest() {
    @Before
    fun page() {
        site.on("/film.mp4") { Answer(asset("film.mp4"), "video/mp4") }
        site.on("/film.webm") { Answer(asset("film.webm"), "video/webm") }
        site.page(
            "/film", "Film", "#fff",
            """<h1>Film</h1><video id=film loop playsinline style='width:100%;background:#000'>
                 <source src='/film.webm' type='video/webm'><source src='/film.mp4' type='video/mp4'></video>
               <button onclick="film.play()">Play it</button>
               <button onclick="film.requestFullscreen()">Fill the screen</button>
               <script>
                 navigator.mediaSession.metadata = new MediaMetadata({ title: 'The lighthouse', artist: 'Harbor films' });
                 navigator.mediaSession.setActionHandler('nexttrack', () => say('next one'));
                 film.onplay = () => say('plays');
                 film.onpause = () => say('rests');
                 film.onseeked = () => { if (film.paused) say('moved') };
                 // Shows that time goes on, whoever looks.
                 let seconds = 0;
                 film.ontimeupdate = () => {
                   const second = Math.floor(Date.now() / 1000);
                   if (!film.paused && second != seconds) { seconds = second; fetch('/tick') }
                 };
                 // Whether the video is all that there is to see.
                 let covers = false;
                 setInterval(() => {
                   const { left, top, width, height } = film.getBoundingClientRect();
                   const all = !document.fullscreenElement && !left && !top && Math.abs(width - innerWidth) < 2 && Math.abs(height - innerHeight) < 2
                     && document.elementFromPoint(innerWidth / 2, innerHeight - 2) === film;
                   if (all != covers) say((covers = all) ? 'covers the page' : 'part of the page');
                 }, 300);
                 document.onfullscreenchange = () => say(document.fullscreenElement ? 'full' : 'normal');
               </script>""",
        )
        site.on("/tick") { Answer("") }
        open("/film", "Film")
    }

    private fun play() {
        app.tapInPage("Play it")
        // It plays on without an answer to the question about notifications as well.
        app.allowInAndroid(3_000)
        app.waitUntil("Android plays sound of the app") { app.isPlayingSound() }
    }

    private fun assertItGoesOn(why: String) {
        val before = site.hits("/tick")
        app.waitUntil("$why (it stopped at $before)") { site.hits("/tick") >= before + 4 }
        assertTrue(why, app.isPlayingSound())
    }

    @Test
    fun soundGoesOnBehindOtherApps() {
        play()
        app.waitUntil("Android knows what plays") {
            "The lighthouse" in app.shell("dumpsys media_session") && app.mediaState() in PLAYING
        }
        assertTrue("the notification", "The lighthouse" in app.shell("dumpsys notification --noredact"))
        app.device.pressHome()
        SystemClock.sleep(3_000)
        assertItGoesOn("it plays while the app is away")

        // The buttons of the lock screen and of headphones.
        site.forget()
        app.shell("cmd media_session dispatch pause")
        site.waitForWords("rests")
        app.waitUntil("it is silent") { !app.isPlayingSound() }
        assertTrue("${app.mediaState()}", app.mediaState() in PAUSED)
        app.shell("cmd media_session dispatch play")
        site.waitForWords("plays")
        assertItGoesOn("it plays again")
        app.shell("cmd media_session dispatch next")
        site.waitForWords("next one")
        app.device.openNotification()
        app.see(By.textContains("The lighthouse"))
        app.screenshot("media-notification")
        app.device.pressBack()

        // Without it, the phone is quiet as soon as the app is left.
        app.shell("am start -n $APP/.MainActivity")
        app.openSettings()
        app.setting("Play videos in the background")
        app.leaveSettings()
        assertItGoesOn("the setting is about the background only")
        app.device.pressHome()
        app.waitUntil("it is silent") { !app.isPlayingSound() }
    }

    @Test
    fun fullScreenTakesTheWholePhone() {
        play()
        val upright = app.device.displayWidth
        assertTrue(upright < app.device.displayHeight)
        app.tapInPage("Fill the screen")
        site.waitForWords("full")
        app.seeNoMore(App.address)
        app.waitUntil("the phone turned with the video") { app.device.displayWidth > app.device.displayHeight }
        app.closeFullScreenHint()
        val window = app.shell("dumpsys window windows").substringAfter("$APP/$APP.MainActivity").take(4_000)
        assertTrue("the screen stays on: ${window.take(1_500)}", "KEEP_SCREEN_ON" in window)
        app.screenshot("video-full-screen")
        assertItGoesOn("it plays in full screen")

        // Home makes a small window of it.
        app.device.pressHome()
        app.waitUntil("it is a small window") { isSmallWindow() }
        assertItGoesOn("it plays in the small window")
        SystemClock.sleep(1_500)
        app.screenshot("picture-in-picture")

        // Another theme or size of the letters leaves it alone.
        val pid = app.pid()
        try {
            app.shell("cmd uimode night no")
            app.shell("settings put system font_scale 1.15")
            SystemClock.sleep(3_000)
            assertTrue("it is still small", isSmallWindow())
            assertItGoesOn("it plays with another theme")
        } finally {
            app.shell("cmd uimode night yes")
            app.shell("settings put system font_scale 1.0")
        }
        assertEquals(pid, app.pid())

        // Its own buttons, which come with a touch and go again.
        fun inWindow(name: String) = app.waitUntil("the window has \"$name\"") {
            app.find(By.desc(name), 1_000)?.let {
                runCatching { it.click() }.isSuccess
            } ?: run {
                app.find(By.pkg(APP), 1_000)?.let { runCatching { it.visibleCenter.let { at -> app.device.click(at.x, at.y) } } }
                false
            }
        }
        // They go after a moment, and a tap at that time does nothing.
        fun press(name: String, word: String) {
            site.forget()
            app.waitUntil("\"$name\" works") {
                if (!site.heard(word)) inWindow(name)
                runCatching { site.waitForWords(word, 5_000) }.isSuccess
            }
        }
        press("Pause", "rests")
        app.waitUntil("it is silent") { !app.isPlayingSound() }
        app.screenshot("picture-in-picture-paused")
        press("Forward 10 seconds", "moved")
        press("Back 10 seconds", "moved")
        press("Play", "plays")
        assertItGoesOn("it plays again in the small window")
        app.shell("am start -n $APP/.MainActivity")
        app.waitUntil("it is large again") { !isSmallWindow() }
        assertItGoesOn("it plays in the large window")

        // Back leaves the full screen first, then the page.
        app.waitUntil("the app is in front") { app.appOnTop() == APP }
        app.back()
        site.waitForWords("normal")
        app.see(App.address)
        app.waitUntil("the phone is as before") { app.device.displayWidth == upright }
        app.seeInPage("Film")
        val after = app.shell("dumpsys window windows").substringAfter("$APP/$APP.MainActivity").take(4_000)
        assertFalse("the screen may go off again", "KEEP_SCREEN_ON" in after)
        app.back()
        app.see(By.res("start-page"))
        app.waitUntil("nothing plays any more") { !app.isPlayingSound() }
        app.waitUntil("the controls are gone") { app.mediaState() == null }
        Log.i("E2E", "RESULT video: full screen, small window and back")
    }

    /** As most videos are watched: in the page, with other things around them. */
    @Test
    fun aVideoInThePageBecomesASmallWindow() {
        play()
        app.screenshot("video-in-page")
        app.device.pressHome()
        app.waitUntil("it is a small window") { isSmallWindow() }
        assertItGoesOn("it plays in the small window")
        SystemClock.sleep(1_500)
        app.screenshot("picture-in-picture-from-page")
        site.waitForWords("covers the page")

        app.shell("am start -n $APP/.MainActivity")
        app.waitUntil("it is large again") { !isSmallWindow() }
        site.waitForWords("part of the page")
        app.see(App.address)
        app.seeInPage("Film")
        assertItGoesOn("it plays in the page again")

        // One that rests stays where it is.
        site.forget()
        app.shell("cmd media_session dispatch pause")
        site.waitForWords("rests")
        app.waitUntil("it is silent") { !app.isPlayingSound() }
        app.device.pressHome()
        SystemClock.sleep(3_000)
        assertFalse("nothing to see in a window", isSmallWindow())
    }

    /** What someone watches there is nobody else's business. */
    @Test
    fun privateVideosHaveNoName() {
        app.menu("New private tab")
        app.see("Private tab")
        app.type(site.url("/film"))
        app.seeInPage("Film")
        play()
        app.waitUntil("Android has controls for it") { app.mediaState() in PLAYING }
        for (place in listOf("media_session", "notification --noredact")) {
            val said = app.shell("dumpsys $place")
            assertFalse(place, "The lighthouse" in said || "Harbor films" in said)
        }
        assertEquals("it says that it is private", true, "Playing in a private tab" in app.shell("dumpsys media_session"))
    }

    private fun isSmallWindow() = app.shell("dumpsys activity activities").lineSequence()
        .any { "mWindowingMode=pinned" in it || "mode=pinned" in it || "WindowingMode: pinned" in it }

    private companion object {
        /** Newer versions of Android write the names, older ones the numbers. */
        val PLAYING = listOf("PLAYING", "3")
        val PAUSED = listOf("PAUSED", "2")
    }
}
