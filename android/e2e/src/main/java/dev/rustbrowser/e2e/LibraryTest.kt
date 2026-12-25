package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import java.security.MessageDigest
import java.util.regex.Pattern
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** What the browser keeps for its user: bookmarks, history, files and pages. */
@RunWith(AndroidJUnit4::class)
class LibraryTest : FeatureTest() {
    @Test
    fun bookmarksHistoryAndSuggestions() {
        site.page("/lighthouse", "Lighthouses of the north")
        site.page("/other", "Something else")
        open("/lighthouse", "Lighthouses of the north")
        app.menu("Add bookmark")
        open("/other", "Something else")

        app.tap(App.address)
        app.fill("lighth")
        app.see("Lighthouses of the north")
        app.screenshot("suggestions")
        app.tap("Lighthouses of the north")
        app.seeInPage("Lighthouses of the north")

        app.menu("Edit bookmark")
        app.fill("Towers with lights")
        app.tap("Save")
        app.menu("Bookmarks")
        app.see("Towers with lights")
        app.tap(By.desc("New folder"))
        app.fill("Sea")
        app.tap("Save")
        app.see("Sea")
        app.screenshot("bookmarks")
        app.fill("towers")
        app.seeNoMore(By.text("Sea"))
        app.back()
        app.back()

        app.menu("History")
        app.see("Something else")
        app.screenshot("history")
        app.tap("Something else")
        app.seeInPage("Something else")
        app.menu("History")
        app.tap(By.desc("Clear history"))
        app.see("Forget all pages you visited?")
        app.tap("Clear history")
        app.see("No visited pages")
        app.back()
        // Bookmarks are not history.
        app.menu("Bookmarks")
        app.see("Towers with lights")
        app.tap(By.desc("Delete"))
    }

    private fun sha256(bytes: ByteArray) =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    private fun sha256Of(name: String) = app.shell("sha256sum /sdcard/Download/$name").substringBefore(' ')

    @Test
    fun downloads() {
        val small = ByteArray(300_000) { (it * 7).toByte() }
        val large = ByteArray(3_000_000) { (it * 31 + it / 1000).toByte() }
        fun headers(name: String) = listOf("Content-Disposition: attachment; filename=\"$name\"", "ETag: \"$name\"")
        site.on("/tides.bin") { Answer(small, "application/octet-stream", headers = headers("e2e-tides.bin")) }
        site.on("/waves.bin") { Answer(large, "application/octet-stream", headers = headers("e2e-waves.bin"), bytesPerSecond = 150_000) }
        site.page(
            "/files", "Files", "#fff",
            "<h1>Files</h1><a class=big href='/tides.bin'>Get tides</a><a class=big href='/waves.bin'>Get waves</a>",
        )
        app.shell("rm -f /sdcard/Download/e2e-tides.bin /sdcard/Download/e2e-waves.bin")
        open("/files", "Files")
        app.tapInPage("Get tides")
        app.allowInAndroid()
        app.waitUntil("the whole file is in the shared folder") { sha256Of("e2e-tides.bin") == sha256(small) }

        app.tapInPage("Get waves")
        app.menu("Downloads")
        app.see("e2e-tides.bin")
        app.see("e2e-waves.bin")
        app.waitUntil("it is on its way") { app.shell("dumpsys notification --noredact").contains("e2e-waves") || app.find(By.desc("Pause"), 0) != null }
        SystemClock.sleep(3_000)
        app.screenshot("downloads")
        app.tap(By.desc("Pause"))
        app.see(By.textContains("paused"))
        val asked = site.hits("/waves.bin")
        SystemClock.sleep(3_000)
        assertEquals("it rests", asked, site.hits("/waves.bin"))
        app.tap(By.desc("Continue"))
        app.waitUntil("the large file is whole", 90_000) { sha256Of("e2e-waves.bin") == sha256(large) }
        val ranges = site.requests.filter { it.path == "/waves.bin" }.map { it.headers["range"] }
        Log.i("E2E", "RESULT download ranges: $ranges")
        assertTrue("it went on where it stopped: $ranges", ranges.any { it != null && it != "bytes=0-" })
    }

    @Test
    fun savedPagesOpenWithoutTheSite() {
        site.on("/picture.svg") { Answer("<svg xmlns='http://www.w3.org/2000/svg' width='300' height='300'><rect width='300' height='300' fill='#0000ff'/></svg>".toByteArray(), "image/svg+xml") }
        site.page("/keep", "Worth keeping", "#fff", "<h1>Worth keeping</h1><img src='/picture.svg' style='width:100%;height:70vh'>")
        open("/keep", "Worth keeping")
        app.waitForColor(PagesTest.BLUE)
        app.menu("Save page offline")
        app.see("Saved for offline reading: Worth keeping")
        site.close()
        app.type(site.url("/keep"))
        app.see("The site refuses the connection")
        app.menu("Saved pages")
        app.see("Worth keeping")
        app.screenshot("saved-pages")
        app.tap("Worth keeping")
        app.seeInPage("Worth keeping")
        app.waitForColor(PagesTest.BLUE)
        app.see(By.descContains("saved copy"))
    }

    @Test
    fun findingWordsInThePage() {
        site.page(
            "/whales", "Whales", "#fff",
            """<h1>Animals</h1><p>One whale, two whales.</p><div style='height:3000px'></div><p id=last>The last whale</p>
               <script>new IntersectionObserver(e => { if (e[0].isIntersecting) say('scrolled there') }).observe(last)</script>""",
        )
        open("/whales", "Animals")
        app.menu("Find in page")
        app.fill("whale")
        app.see("1/3")
        app.tap(By.desc("Next match"))
        app.see("2/3")
        app.tap(By.desc("Next match"))
        app.see("3/3")
        site.waitForWords("scrolled there")
        SystemClock.sleep(1_000)
        app.screenshot("find-in-page")
        app.fill("octopus")
        app.see("0/0")
        app.tap(By.desc("Close"))
        app.see(App.address)
    }

    @Test
    fun readerMode() {
        val text = "The sea rises and falls twice a day, because the moon pulls at it. ".repeat(8)
        site.page(
            "/tides", "Tides", "#0f0",
            "<nav>Shop Sale Login</nav><article><h1>Tides</h1>" + "<p>$text</p>".repeat(6) + "</article><aside>Other things to buy</aside>",
        )
        open("/tides", "Tides")
        app.menu("Reader mode")
        app.waitUntil("only the article is left") {
            val texts = app.pageTexts()
            "The sea rises" in texts && "Other things to buy" !in texts
        }
        app.waitUntil("the reader's own colors are shown") { !app.isNear(app.color(0.02f, 0.5f), PagesTest.GREEN) }
        app.screenshot("reader")
        app.back()
        app.waitForColor(PagesTest.GREEN, 0.01f, 0.5f)
    }

    @Test
    fun sharingAndTheHomeScreen() {
        site.page("/share", "Worth sharing")
        open("/share", "Worth sharing")
        app.menu("Share page")
        app.waitUntil("Android offers apps") { app.device.findObject(App.address) == null }
        SystemClock.sleep(1_500)
        app.screenshot("share")
        assertTrue("Chooser" in app.shell("dumpsys activity activities"))
        app.back()
        app.see(App.address)

        app.menu("Add to home screen")
        // Every Android version words this differently.
        app.tap(By.clazz("android.widget.Button").text(Pattern.compile("(?i)add automatically|add to home screen|add")))
        app.waitUntil("Android knows the icon") { "Worth sharing" in app.shell("dumpsys shortcut") && site.url("/share") in app.shell("dumpsys shortcut") }
        app.screenshot("home-screen")
    }
}
