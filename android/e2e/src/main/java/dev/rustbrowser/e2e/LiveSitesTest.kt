package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.FixMethodOrder
import org.junit.Test
import org.junit.runner.RunWith
import org.junit.runners.MethodSorters

/** The real sites of Gate 1, over the public internet. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class LiveSitesTest {
    private class Site(val typed: String, val expected: String, val host: String)

    private val app = App()

    private val sites = listOf(
        Site("https://example.com", "Example Domain", "example.com"),
        Site("en.wikipedia.org", "Wikipedia", "wikipedia.org"),
        // Typed words go to the default search engine. The results name the weather in
        // links, the search box alone does not count.
        Site("weather", "forecast|°[CF]", "duckduckgo.com"),
        Site("https://www.google.com/search?q=weather", "forecast|°[CF]", "google.com"),
        Site("https://search.brave.com/search?q=weather", "forecast|°[CF]", "search.brave.com"),
        Site("https://m.youtube.com", "YouTube|Search", "youtube.com"),
    )

    @Before
    fun start() = app.start()

    @After
    fun reconnect() = app.setAirplaneMode(false)

    private fun load(site: Site) = app.load(site.typed, Regex(site.expected, RegexOption.IGNORE_CASE), site.host)

    @Test
    fun a_realSitesLoad() {
        val results = sites.associateWith { site ->
            // Other people's sites fail too, so there is one more try, which is reported.
            load(site).let { first ->
                if (first is Outcome.Failed) {
                    Log.w("E2E", "RETRY ${site.host}: ${first.reason}")
                    load(site)
                } else {
                    first
                }
            }
        }
        for ((site, outcome) in results) Log.i("E2E", "RESULT online ${site.host}: $outcome")
        val failed = results.filterValues { it is Outcome.Failed }
        assertTrue(failed.map { (site, outcome) -> "${site.host}: $outcome" }.joinToString("\n"), failed.isEmpty())
        // Robot checks are theirs to make, but not on sites that never have any.
        for (host in listOf("example.com", "wikipedia.org")) {
            assertEquals(host, Outcome.Loaded, results.entries.first { it.key.host == host }.value)
        }
    }

    /** The proof that the test above can fail: without a network, all of it must. */
    @Test
    fun b_nothingLoadsInAirplaneMode() {
        app.setAirplaneMode(true)
        for (site in sites) {
            val outcome = load(site)
            Log.i("E2E", "RESULT offline ${site.host}: $outcome")
            assertEquals(site.host, Outcome.Failed("LoadError Offline"), outcome)
            assertTrue(app.device.hasObject(By.text("You are offline")))
        }
        app.setAirplaneMode(false)
        assertEquals(Outcome.Loaded, load(sites.first()))
    }

    /** Plays a video and asks Android whether the app is making sound. */
    @Test
    fun c_youTubePlaysWithSound() {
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
            if (!isPlaying()) app.device.click(app.device.displayWidth / 2, app.device.displayHeight / 4)
            SystemClock.sleep(6_000)
            sound = isPlaying()
        }
        app.screenshot("youtube-video")
        Log.i("E2E", "RESULT online youtube sound: playing=$sound\n${app.report()}")
        assertTrue("No sound. Texts: ${app.pageTexts().take(500)}", sound)
    }

    private fun isPlaying(): Boolean {
        val uid = Regex("userId=(\\d+)|uid:(\\d+)").find(app.shell("cmd package list packages -U $APP"))
            ?.groupValues?.drop(1)?.first(String::isNotEmpty) ?: error("The app has no user id")
        return app.shell("dumpsys audio").lineSequence().any { line ->
            "AudioPlaybackConfiguration" in line && "u/pid:$uid/" in line && "state:started" in line
        }
    }
}
