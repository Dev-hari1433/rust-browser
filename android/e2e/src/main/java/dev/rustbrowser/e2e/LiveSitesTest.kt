package dev.rustbrowser.e2e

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

/** The real sites of Gate 1 except YouTube, over the public internet. */
@RunWith(AndroidJUnit4::class)
@FixMethodOrder(MethodSorters.NAME_ASCENDING)
class LiveSitesTest {
    private class Site(val typed: String, val expected: String, val host: String)

    private val app = App()

    private val sites = listOf(
        Site("https://example.com", "Example Domain", "example.com"),
        Site("en.wikipedia.org", "Wikipedia", "wikipedia.org"),
        // Typed words go to the default search engine. The results name the weather in
        // links or show temperatures, the search box alone does not count.
        Site("weather", WEATHER, "duckduckgo.com"),
        Site("https://www.google.com/search?q=weather", WEATHER, "google.com"),
        // Brave's page gives screen readers its title only, although it shows everything.
        // So the picture has to be full of content, see `App.isMostlyEmpty`.
        Site("https://search.brave.com/search?q=weather", "weather - Brave Search", "search.brave.com"),
    )

    @Before
    fun start() = app.start()

    @After
    fun reconnect() = app.setAirplaneMode(false)

    private fun load(site: Site, picture: String = "load") =
        app.load(site.typed, Regex(site.expected, RegexOption.IGNORE_CASE), site.host, "$picture-${site.host}")

    @Test
    fun a_realSitesLoad() {
        val results = sites.associateWith { site ->
            // Other people's sites fail too, so there is one more try, which is reported.
            load(site).let { first ->
                if (first is Outcome.Failed) {
                    Log.w("E2E", "RETRY ${site.host}: ${first.reason}")
                    load(site, "again")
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
            // Pages that were kept from the test above may be shown without a network.
            val fresh = site.typed + when {
                "." !in site.typed -> ""
                "?" in site.typed -> "&fresh=${System.nanoTime()}"
                else -> "/?fresh=${System.nanoTime()}"
            }
            val outcome = load(Site(fresh, site.expected, site.host), "offline")
            Log.i("E2E", "RESULT offline ${site.host}: $outcome")
            assertEquals(site.host, Outcome.Failed("LoadError Offline"), outcome)
            assertTrue(app.device.hasObject(By.text("You are offline")))
        }
        app.setAirplaneMode(false)
        assertEquals(Outcome.Loaded, load(sites.first(), "online-again"))
    }

    private companion object {
        /** Degrees are often a text of their own, apart from the number. */
        const val WEATHER = """forecast|\d\s*°"""
    }
}
