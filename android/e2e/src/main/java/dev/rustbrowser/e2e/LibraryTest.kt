package dev.rustbrowser.e2e

import android.graphics.Bitmap
import android.graphics.Color
import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.StaleObjectException
import java.io.ByteArrayOutputStream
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
        // Not done before the test has seen it on its way, however busy the phone is.
        var speed = 20_000
        site.on("/tides.bin") { Answer(small, "application/octet-stream", headers = headers("e2e-tides.bin")) }
        site.on("/waves.bin") { Answer(large, "application/octet-stream", headers = headers("e2e-waves.bin"), speed = { speed }) }
        site.page(
            "/files", "Files", "#fff",
            "<h1>Files</h1><a class=big href='/tides.bin'>Get tides</a><a class=big href='/waves.bin'>Get waves</a>",
        )
        app.shell("rm -f /sdcard/Download/e2e-tides.bin /sdcard/Download/e2e-waves.bin")
        open("/files", "Files")
        app.tapInPage("Get tides")
        app.allowInAndroid()
        app.waitUntil("the whole file is in the shared folder") { sha256Of("e2e-tides.bin") == sha256(small) }

        app.waitUntil("Android tells that it is there") {
            app.shell("dumpsys notification --noredact").let { "Download complete" in it && "e2e-tides.bin" in it }
        }

        app.tapInPage("Get waves")
        app.waitUntil("Android shows how far it is") {
            app.shell("dumpsys notification --noredact").let { "e2e-waves.bin" in it && " of 3" in it }
        }
        app.device.openNotification()
        app.see(By.textContains("e2e-waves.bin"))
        SystemClock.sleep(1_500)
        app.screenshot("download-notifications")
        app.device.pressBack()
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
        speed = 500_000
        app.tap(By.desc("Continue"))
        app.waitUntil("the large file is whole", 90_000) { sha256Of("e2e-waves.bin") == sha256(large) }
        val ranges = site.requests.filter { it.path == "/waves.bin" }.map { it.headers["range"] }
        Log.i("E2E", "RESULT download ranges: $ranges")
        assertTrue("it went on where it stopped: $ranges", ranges.any { it != null && it != "bytes=0-" })
    }

    /** Android ends apps that nobody looks at, but the notification stays. */
    @Test
    fun aDownloadGoesOnAfterTheAppHasEnded() {
        val content = ByteArray(1_500_000) { (it * 13 + it / 700).toByte() }
        var speed = 10_000
        site.on("/night.bin") {
            Answer(
                content, "application/octet-stream", speed = { speed },
                headers = listOf("Content-Disposition: attachment; filename=\"e2e-night.bin\"", "ETag: \"night\""),
            )
        }
        site.page("/night", "Night", "#fff", "<h1>Night</h1><a class=big href='/night.bin'>Get night</a>")
        app.shell("rm -f /sdcard/Download/e2e-night.bin")
        open("/night", "Night")
        app.tapInPage("Get night")
        app.allowInAndroid(3_000)
        app.menu("Downloads")
        app.tap(By.desc("Pause"))
        app.see(By.textContains("paused"))
        speed = 500_000
        app.device.pressHome()
        app.waitUntil("Android has ended the app") {
            app.shell("am kill $APP")
            app.pid().isEmpty()
        }
        app.device.openNotification()
        app.see(By.text("Download paused"))
        app.screenshot("download-paused")
        app.tap(By.text("Continue"))
        app.waitUntil("the file is whole", 90_000) { sha256Of("e2e-night.bin") == sha256(content) }
        app.see(By.textContains("Download complete"))
        app.device.pressBack()
        app.shell("rm -f /sdcard/Download/e2e-night.bin")
    }

    /** Where a file goes, and what can be done with it afterwards. */
    @Test
    fun downloadsAreSortedFoundRenamedAndDeleted() {
        val picture = ByteArrayOutputStream().also {
            Bitmap.createBitmap(200, 200, Bitmap.Config.ARGB_8888).apply { eraseColor(Color.RED) }.compress(Bitmap.CompressFormat.PNG, 100, it)
        }.toByteArray()
        val notes = "High water at noon".toByteArray()
        fun attachment(name: String) = listOf("Content-Disposition: attachment; filename=\"$name\"")
        site.on("/beach.png") { Answer(picture, "image/png", headers = attachment("e2e-beach.png")) }
        site.on("/notes.txt") { Answer(notes, "text/plain", headers = attachment("e2e-notes.txt")) }
        site.page(
            "/things", "Things", "#fff",
            "<h1>Things</h1><a class=big href='/beach.png'>Get picture</a><a class=big href='/notes.txt'>Get notes</a>",
        )
        val names = listOf("e2e-beach.png", "e2e-notes.txt", "e2e-tide table.txt", "e2e-high tide.txt")
        fun remains() = app.shell("ls /sdcard/Download").lines().filter { it in names }.sorted()
        app.shell("rm -f /sdcard/Download/e2e-beach.png /sdcard/Download/e2e-notes.txt")
        open("/things", "Things")
        app.tapInPage("Get picture")
        app.allowInAndroid()
        app.waitUntil("the picture is saved") { "e2e-beach.png" in remains() }

        // Asked first, the user gives it another name.
        app.openSettings()
        app.setting("Ask where to save")
        app.leaveSettings()
        app.tapInPage("Get notes")
        app.see("Folder")
        app.screenshot("ask-where-to-save")
        app.fill("e2e-tide table.txt")
        app.tap("Download")
        app.waitUntil("the notes are saved") { "e2e-tide table.txt" in remains() }

        app.menu("Downloads")
        app.see("Today")
        app.see(By.textContains(" free"))
        app.see("e2e-beach.png")
        app.see("e2e-tide table.txt")
        SystemClock.sleep(1_000)
        app.screenshot("downloads-sorted")
        app.tap("Images")
        app.seeNoMore(By.text("e2e-tide table.txt"))
        app.see("e2e-beach.png")
        app.tap("Audio")
        app.see("No downloads like that")
        app.tap("All")
        app.fill("tide")
        app.seeNoMore(By.text("e2e-beach.png"))

        app.tap(By.desc("More for this file"))
        app.tap("Rename")
        // A dialog is a window of its own, where Compose does not tell the names of its parts.
        fun field(name: String) = By.clazz("android.widget.EditText").text(name)
        app.waitUntil("the name is typed") {
            app.find(field("e2e-tide table.txt"), 1_000)?.text = "e2e-high tide.txt"
            app.find(field("e2e-high tide.txt"), 1_000) != null
        }
        // The keyboard may move the dialog.
        SystemClock.sleep(1_000)
        // The title says the same.
        app.device.findObjects(By.text("Rename")).maxBy { it.visibleCenter.y }.click()
        app.seeNoMore(By.text("Cancel"))
        app.see("e2e-high tide.txt")
        app.waitUntil("Android calls it that, too") { remains() == listOf("e2e-beach.png", "e2e-high tide.txt") }

        app.tap(By.desc("More for this file"))
        app.tap("Delete")
        app.see("Remove this download?")
        app.tap("Delete the file from this phone, too")
        app.tap("Delete")
        app.see("No downloads like that")
        app.waitUntil("the file is gone") { remains() == listOf("e2e-beach.png") }

        // The other one only leaves the list.
        app.tap(By.desc("Clear"))
        app.see("e2e-beach.png")
        app.tap(By.desc("More for this file"))
        app.tap("Delete")
        app.see("Remove this download?")
        app.tap("Delete")
        app.see("No downloads")
        SystemClock.sleep(2_000)
        assertEquals(listOf("e2e-beach.png"), remains())
        app.shell("rm -f /sdcard/Download/e2e-beach.png")
    }

    /**
     * Files that are finished in a moment, one after the other. Each of them starts and ends
     * the service that keeps the app alive, and Android ends apps that mix up the two.
     */
    @Test
    fun manySmallDownloadsInARow() {
        val count = 25
        val content = ByteArray(5_000) { it.toByte() }
        site.on("/small.bin") { request ->
            val name = "e2e-small-${request.target.substringAfter('=')}.bin"
            Answer(content, "application/octet-stream", headers = listOf("Content-Disposition: attachment; filename=\"$name\""))
        }
        site.page(
            "/many", "Many files", "#fff",
            """<h1>Many files</h1><button onclick="next(0)">Get them all</button><script>
               function next(number) {
                 if (number == $count) return say('all asked for');
                 // In a frame of its own, because another page to go to would replace the one before.
                 const frame = document.createElement('iframe');
                 frame.src = '/small.bin?number=' + number;
                 document.body.append(frame);
                 // At every distance, to meet the moment in which the service ends.
                 setTimeout(next, 100 + number % 9 * 90, number + 1);
               }</script>""",
        )
        val files = (0 until count).map { "/sdcard/Download/e2e-small-$it.bin" }
        app.shell("rm -f ${files.joinToString(" ")}")
        open("/many", "Many files")
        val pid = app.pid()
        app.tapInPage("Get them all")
        app.allowInAndroid()
        site.waitForWords("all asked for", 90_000)
        val sum = sha256(content)
        fun missing() = app.shell("sha256sum ${files.joinToString(" ")}").let { sums -> files.filter { "$sum  $it" !in sums } }
        val end = SystemClock.uptimeMillis() + 90_000
        while (missing().isNotEmpty() && SystemClock.uptimeMillis() < end) SystemClock.sleep(1_000)
        assertEquals("every file is there and whole", emptyList<String>(), missing())
        val copies = app.shell("ls /sdcard/Download").lines().filter { it.startsWith("e2e-small-") }
        assertEquals("and none is there twice: $copies", count, copies.size)
        // Android says so only ten seconds after a promise that was not kept.
        SystemClock.sleep(12_000)
        assertEquals("the app never ended", pid, app.pid())
    }

    /** Someone who cannot decide, with several files at once, and without notifications. */
    @Test
    fun downloadsSurviveRapidTaps() {
        val files = (1..5).associateWith { file -> ByteArray(4_000_000) { (it * file + it / 1000).toByte() } }
        // Slow, so that none of them is done before the tapping is, however long a busy phone needs for it.
        var speed = 5_000
        for ((number, content) in files) {
            val headers = listOf("Content-Disposition: attachment; filename=\"e2e-rapid-$number.bin\"", "ETag: \"$number\"")
            site.on("/rapid-$number.bin") { Answer(content, "application/octet-stream", headers = headers, speed = { speed }) }
        }
        site.page(
            "/rapid", "Several files", "#fff",
            "<h1>Several files</h1>" + files.keys.joinToString("") { "<a class=big href='/rapid-$it.bin'>File $it</a>" },
        )
        app.shell("rm -f ${files.keys.joinToString(" ") { "/sdcard/Download/e2e-rapid-$it.bin" }}")
        open("/rapid", "Several files")
        val pid = app.pid()
        app.tapInPage("File 1")
        app.refuseInAndroid()
        for (number in 2..5) app.tapInPage("File $number")
        app.menu("Downloads")
        app.waitUntil("all are in the list") { files.keys.all { app.find(By.text("e2e-rapid-$it.bin"), 0) != null } }

        fun buttons(name: String) = app.device.findObjects(By.desc(name))
        fun unlessItChanges(action: () -> Unit) = try {
            action()
        } catch (error: StaleObjectException) {
            Log.i("E2E", "It changed in that moment")
        }
        fun touch(name: String, index: Int) = unlessItChanges { buttons(name).getOrNull(index)?.click() }
        repeat(12) { round ->
            for (index in 4 downTo 0) touch("Pause", index)
            for (index in 4 downTo 0) touch("Continue", index)
            // Two taps on the same place, faster than anything can answer.
            unlessItChanges {
                buttons(if (round % 2 == 0) "Pause" else "Continue").firstOrNull()?.visibleCenter?.let {
                    app.device.click(it.x, it.y)
                    app.device.click(it.x, it.y)
                }
            }
            if (round == 5) {
                app.device.pressHome()
                SystemClock.sleep(1_000)
                app.shell("am start -n $APP/.MainActivity")
                app.see("Downloads")
            }
        }
        app.screenshot("downloads-rapid")
        // Two of them are not wanted any more, while they run.
        repeat(2) { gone ->
            app.waitUntil("${4 - gone} are left") {
                unlessItChanges { if (app.device.findObjects(REMOVE).size > 4 - gone) app.device.findObjects(REMOVE).first().click() }
                SystemClock.sleep(500)
                app.device.findObjects(REMOVE).size == 4 - gone
            }
        }
        val left = files.keys.filter { app.find(By.text("e2e-rapid-$it.bin"), 0) != null }
        assertEquals("three are left", 3, left.size)
        speed = 100_000
        app.waitUntil("they are whole", 480_000) {
            touch("Continue", 0)
            left.all { sha256Of("e2e-rapid-$it.bin") == sha256(files.getValue(it)) }
        }
        assertEquals("the app never ended", pid, app.pid())
        for (gone in files.keys - left.toSet()) {
            assertEquals("nothing of it is left", "", app.shell("ls /sdcard/Download").lines().filter { "e2e-rapid-$gone" in it }.joinToString())
        }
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

    private companion object {
        /** What it is called depends on whether the download still runs. */
        val REMOVE: BySelector = By.desc(Pattern.compile("Cancel|Remove from the list"))
    }
}
