package dev.rustbrowser.e2e

import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Measures, and fails only if there is nothing to measure. An emulator without a graphics card says
 * little about a phone, but the same test on two APKs (`apk_run`) says which of them is faster.
 */
@RunWith(AndroidJUnit4::class)
class SpeedTest : FeatureTest() {
    @Test
    fun startingCold() {
        val times = List(5) {
            val before = System.currentTimeMillis() / 1000
            app.start()
            var line: String? = null
            // The address bar can be read before it is drawn.
            app.waitUntil("Android says when the browser was there") {
                line = app.shell("logcat -d -T $before.000 -s ActivityTaskManager:I").lineSequence().lastOrNull { "Displayed $APP/" in it }
                line != null
            }
            millis(checkNotNull(line))
        }
        Log.i("E2E", "RESULT speed cold start: median ${times.sorted()[2]} ms of $times")
    }

    @Test
    fun movingSmoothly() {
        site.page("/long", "Long page", body = "<h1>Long page</h1>" + "<p>Tides come and go.</p>".repeat(400))
        open("/long", "Long page")
        // Here only the bars are Android's; the page itself is drawn by Gecko.
        frames("bars moving with a page") {
            repeat(4) {
                app.swipeUp()
                app.swipeDown()
            }
        }
        frames("tab overview opening") {
            repeat(4) {
                app.openTabs()
                app.see(By.res("tab-0"))
                app.back()
                app.see(App.address)
            }
        }
        app.menu("Settings")
        app.seeNoMore(By.res("tabs-button"))
        frames("settings scrolling") {
            repeat(4) {
                app.swipeUp()
                app.swipeDown()
            }
        }
    }

    private fun frames(what: String, action: () -> Unit) {
        app.shell("dumpsys gfxinfo $APP reset")
        action()
        val stats = app.shell("dumpsys gfxinfo $APP")
        fun find(name: String) = Regex("$name: (.+)").find(stats)?.groupValues?.get(1)?.trim()
        val total = find("Total frames rendered")?.toInt() ?: 0
        Log.i(
            "E2E",
            "RESULT speed $what: $total frames, janky ${find("Janky frames")}, " +
                "half within ${find("50th percentile")}, nine of ten within ${find("90th percentile")}",
        )
        assertTrue("nothing moved: $what", total > 0)
    }

    /** From `+1s234ms`. */
    private fun millis(line: String): Int {
        val (seconds, millis) = checkNotNull(Regex("""\+(?:(\d+)s)?(\d+)ms""").find(line)) { line }.destructured
        return (seconds.toIntOrNull() ?: 0) * 1_000 + millis.toInt()
    }
}
