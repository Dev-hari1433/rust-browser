package dev.rustbrowser.e2e

import android.graphics.Color
import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import java.net.URLDecoder
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Settings count only if they change what the browser does. */
@RunWith(AndroidJUnit4::class)
class SettingsTest : FeatureTest() {
    @Test
    fun searchEngines() {
        site.on("/find") { Answer(site.html("Results", "#fff", "<h1>Found</h1>")) }
        fun searched() = site.requests.filter { it.path == "/find" }
            .map { URLDecoder.decode(it.target.substringAfter("q="), "UTF-8") }

        app.openSettings()
        app.screenshot("settings")
        app.setting("Search engine")
        for (name in listOf("DuckDuckGo", "Google", "Brave Search", "Startpage", "Bing", "Ecosia", "Wikipedia")) {
            app.reach(By.text(name))
        }
        app.screenshot("search-engines")
        app.tap(By.desc("Add search engine"))
        app.fill("Harbor")
        app.fill("no address", 1)
        app.tap("Save")
        SystemClock.sleep(1_000)
        app.see("Add search engine")
        app.fill(site.url("/find?q=%s"), 1)
        app.tap("Save")
        // The name is also in the field, until that is gone.
        app.seeNoMore(By.text("Save"))
        app.tapInList("Harbor")
        app.back()
        app.see("Harbor")
        app.leaveSettings()
        app.type("tide table")
        app.seeInPage("Found")
        assertEquals(listOf("tide table"), searched())

        // For one search only, from the start page.
        app.openSettings()
        app.setting("Search engine")
        app.reach(By.text("Wikipedia"))
        app.tap("Wikipedia")
        app.leaveSettings()
        app.tap(App.address)
        app.fill("moon & sun")
        app.waitUntil("the engine is offered") {
            app.find(By.text("Harbor"), 0) != null || run {
                val row = app.see(By.res("search-chips")).visibleBounds
                // Not from the edge, which is how Android goes back.
                app.device.swipe(row.width() * 3 / 4, row.centerY(), row.width() / 4, row.centerY(), 20)
                false
            }
        }
        app.tap("Harbor")
        app.waitUntil("the other engine is asked") { searched() == listOf("tide table", "moon & sun") }
        // Wikipedia is still the usual one. This part needs the internet.
        app.type("lighthouse")
        app.waitUntil("Wikipedia answers", 60_000) { "Lighthouse" in app.pageTexts() && "wikipedia.org" in app.visibleTexts() }
        app.waitUntil("the page is drawn") { !app.isMostlyEmpty(app.screenshot("wikipedia-search")) }
    }

    @Test
    fun everyGroupOpensAndTheSearchLeadsThere() {
        app.openSettings()
        val screens = listOf(
            "Shields and privacy" to "Trackers and ads", "Search engines" to "Search engine in private tabs",
            "Tabs and tab groups" to "Tab groups", "Home page" to "Home button", "Notifications" to "Media controls",
            "Appearance" to "Theme", "New tab page" to "Choose a background picture", "Videos" to "Small window for videos",
            "Accessibility" to "Zoom for all sites", "Site settings" to "Pop-up windows", "Downloads" to "Ask where to save",
            "Scripts and styles" to "New script", "Diagnostics and about" to "Crash reports",
        )
        for ((name, setting) in screens) {
            app.tapInList(name)
            app.see(setting)
            app.screenshot("settings-${name.lowercase().replace(' ', '-')}")
            app.back()
            app.see(By.res("settings-search"))
            if (app.find(By.text(name), 500) == null) repeat(3) { app.swipeDown() }
        }
        app.findSetting("uBlock Quick Fixes")
        app.see("Content filtering")
        // The search scrolls to the list that was looked for, and there are more than fit.
        app.see("uBlock Quick Fixes")
        app.screenshot("settings-content-filtering")
        repeat(3) { app.swipeDown() }
        app.reach(By.text("EasyPrivacy"))
        app.findSetting("AdGuard Popups")
        app.see("AdGuard Popups")
        app.reach(By.text("Add a list by its address"))
        app.leaveSettings()
        app.openSettings()
        app.fill("no such setting")
        app.see("No setting found. Try another word.")
        app.leaveSettings()
    }

    @Test
    fun theBarsFollowTheSettings() {
        site.page("/page", "A page")
        app.openSettings()
        app.setting("Back and Forward in the bottom toolbar")
        app.tapInList("Button next to the address")
        app.tap("New tab")
        app.leaveSettings()
        open("/page", "A page")
        app.tap(By.desc("Back"))
        app.see(By.res("start-page"))
        app.tap(By.desc("Forward"))
        app.seeInPage("A page")
        app.screenshot("bars-with-everything")
        app.tap(By.desc("New tab"))
        tabCount(2)

        app.openSettings()
        app.setting("Bottom toolbar")
        app.leaveSettings()
        app.seeNoMore(By.desc("Start a search"))
        val (bar, menu, tabs) = listOf(App.address, By.desc("Menu"), By.res("tabs-button")).map { app.see(it).visibleBounds }
        assertTrue("$bar $tabs $menu", bar.right <= tabs.left && tabs.right <= menu.left)
        app.screenshot("bars-only-at-the-top")
        app.menu("Home page")
        app.see(By.res("start-page"))
    }

    @Test
    fun scriptsCanBeForbiddenEverywhere() {
        site.page("/scripts", "Scripts", "#fff", "<h1>Scripts</h1><noscript>It rests</noscript><script>say('a script ran')</script>")
        app.openSettings()
        app.setting("Block scripts")
        app.leaveSettings()
        open("/scripts", "Scripts")
        app.seeInPage("It rests")
        assertFalse(site.heard("a script ran"))
        // For this site, the user knows better.
        app.openShields()
        app.tapInList("Block scripts")
        site.waitForWords("a script ran")
    }

    @Test
    fun articlesAreOfferedToTheReader() {
        val text = "The sea rises and falls twice a day, because the moon pulls at it. ".repeat(8)
        site.page("/story", "Story", "#0f0", "<article><h1>Story</h1>" + "<p>$text</p>".repeat(6) + "</article><aside>Things to buy</aside>")
        app.withLongMessages {
            // Not without being asked for.
            open("/story", "Story")
            assertEquals(null, app.find(By.text("This page has an article."), 4_000))
            app.openSettings()
            app.setting("Offer reader mode")
            app.leaveSettings()
            open("/story", "Story")
            app.see("This page has an article.")
            app.screenshot("reader-offer")
            app.tap("Open in reader")
            app.waitUntil("only the article is left") { "The sea rises" in app.pageTexts() && "Things to buy" !in app.pageTexts() }
        }
    }

    @Test
    fun privateTabsCanBeLocked() {
        site.page("/secret", "Secret")
        app.openSettings()
        app.withLongMessages {
            app.setting("Lock private tabs")
            app.see("Set a screen lock for this phone first.")
            // It may lie in front of the switch.
            app.seeNoMore(By.text("Set a screen lock for this phone first."), 60_000)
        }
        app.shell("locksettings set-pin 1234")
        try {
            app.tapInList("Lock private tabs")
            SystemClock.sleep(1_000)
            app.screenshot("private-tabs-lock-on")
            app.leaveSettings()
            app.menu("New private tab")
            app.see("Private tab")
            open("/secret", "Secret")
            app.device.pressHome()
            app.waitUntil("the app is left") { app.appOnTop() != APP }
            // A busy phone tells the app about that later.
            app.waitUntil("the app knows") { "mStopped=true" in app.shell("dumpsys activity $APP/.MainActivity") }
            app.shell("am start -n $APP/.MainActivity")
            app.see("Private tabs are locked")
            assertFalse("Secret" in app.visibleTexts())
            app.tap("Go to normal tabs")
            app.see(App.address)
            app.openTabs()
            app.tap(By.textStartsWith("Private ("))
            app.see("Private tabs are locked")
            app.tap("Unlock")
            app.waitUntil("Android asks for the PIN") { app.appOnTop() != APP || app.find(By.textContains("PIN"), 0) != null }
            SystemClock.sleep(1_500)
            app.shell("input text 1234")
            app.device.pressEnter()
            app.see("Secret")
        } finally {
            app.shell("locksettings clear --old 1234")
        }
    }

    @Test
    fun appearanceStaysAfterARestart() {
        site.page("/white", "White page", "#fff", "<h1>White page</h1><script>say('dark ' + matchMedia('(prefers-color-scheme: dark)').matches)</script>")
        fun barAtTheTop() = app.see(App.address).visibleBounds.centerY() < app.device.displayHeight / 2
        val before = barAtTheTop()
        app.openSettings()
        app.setting("Address bar")
        app.tap(if (before) "At the bottom" else "At the top")
        app.tapInList("Theme")
        app.tap("Black")
        app.leaveSettings()
        assertEquals("the bar moved", !before, barAtTheTop())
        app.waitForColor(Color.BLACK, 0.02f, 0.5f)
        app.screenshot("black-start-page")
        open("/white", "White page")
        site.waitForWords("dark true")
        // The page has no dark design, and is not changed without being asked.
        app.waitForColor(Color.WHITE)
        app.openSettings()
        app.setting("Dark websites")
        app.leaveSettings()
        app.type(site.url("/white"))
        app.waitUntil("the page is dark") { Color.luminance(app.color()) < 0.1f }
        app.screenshot("dark-website")

        app.start()
        assertEquals("the bar stays there", !before, barAtTheTop())
        app.waitUntil("the page is still dark") { Color.luminance(app.color()) < 0.1f }
    }

    @Test
    fun zoomAndDesktopSites() {
        site.page(
            "/size", "Size", "#fff",
            "<h1>Size</h1><button onclick='tell()'>Measure</button><script>function tell() { say('width ' + innerWidth + ' ' + (/Mobile/.test(navigator.userAgent) ? 'phone' : 'computer')) }; tell()</script>",
        )
        fun measure(): Pair<Int, String> {
            site.forget()
            app.tapInPage("Measure")
            val (_, width, kind) = site.waitForWords(Regex("^width")).split(' ')
            return width.toInt() to kind
        }
        open("/size", "Size")
        val (normal, kind) = measure()
        assertEquals("phone", kind)
        fun textHeight() = app.seeInPage("Measure").height()
        val before = textHeight()
        app.menu("Zoom on this site")
        repeat(4) { app.tap(By.desc("Larger")) }
        app.see("175%")
        app.back()
        app.waitUntil("the text is larger") { textHeight() > before * 1.5 }
        app.screenshot("zoomed")
        measure()
        app.menu("Zoom on this site")
        app.tap("175%")
        app.see("100%")
        app.back()
        app.waitUntil("the text is as before") { textHeight() < before * 1.1 }
        site.forget()
        app.menu("Desktop site")
        site.waitForWords(Regex("computer$"))
        val (wide, asComputer) = measure()
        app.screenshot("desktop-site")
        assertEquals("computer", asComputer)
        assertTrue("$wide is not wider than $normal", wide >= normal)
        site.forget()
        app.menu("Desktop site")
        site.waitForWords(Regex("phone$"))
    }

    @Test
    fun anOwnHomePageAndShortcuts() {
        site.page("/home", "My own home")
        app.tap(By.res("add-shortcut"))
        app.fill("Harbor")
        app.fill(site.url("/home"), 1)
        app.tap("Save")
        app.see("Harbor")
        app.screenshot("start-page")
        app.tap("Harbor")
        app.seeInPage("My own home")
        app.goHome()
        app.see("Harbor").hold()
        app.tap("Remove")
        app.seeNoMore(By.text("Harbor"))

        app.openSettings()
        app.setting("Use a website as home page")
        app.tapInList("Address of the home page")
        app.fill(site.url("/home"))
        app.tap("Save")
        app.leaveSettings()
        app.goHome()
        app.seeInPage("My own home")
        // New tabs still offer everything that the start page has.
        app.menu("New tab")
        app.see(By.res("start-page"))
    }

    @Test
    fun ownScriptsAndStyles() {
        site.page("/plain", "Plain", "#fff")
        app.openSettings()
        app.findSetting("Scripts and styles")
        app.tap("New script")
        app.fill(
            "// ==UserScript==\n// @name Greeter\n// @match http://127.0.0.1/*\n// @run-at document-end\n// ==/UserScript==\n" +
                "const p = document.createElement('p'); p.textContent = 'Added by my script'; document.body.append(p);",
        )
        app.tap("Save")
        app.see("Greeter")
        app.tap("New style")
        app.fill("Green")
        app.fill("127.0.0.1", 1)
        app.fill("html { background: #00ff00 !important }", 2)
        app.tap("Save")
        app.see(By.textContains("Style"))
        app.screenshot("scripts-and-styles")
        app.leaveSettings()
        open("/plain", "Plain")
        app.seeInPage("Added by my script")
        app.waitForColor(PagesTest.GREEN)

        app.openSettings()
        app.findSetting("Scripts and styles")
        app.tap(By.desc("Greeter"))
        app.leaveSettings()
        app.type(site.url("/plain?again"))
        app.waitForColor(PagesTest.GREEN)
        app.seeInPage("Plain")
        assertFalse("Added by my script" in app.pageTexts())
    }

    /** Needs the internet. */
    @Test
    fun privateDnsIsReallyUsed() {
        app.openSettings()
        app.setting("Private DNS")
        app.screenshot("private-dns")
        app.tap("Always, or load nothing")
        app.leaveSettings()
        app.type("https://example.com")
        app.seeInPage("Example Domain")
        // With a server that does not exist, nothing may load any more.
        app.openSettings()
        app.setting("Private DNS server")
        app.fill("https://127.0.0.1:9/dns-query")
        app.tap("Save")
        app.leaveSettings()
        app.type("https://www.wikipedia.org/?fresh")
        app.see("This site cannot be found", 60_000)
        // Off is the way out.
        app.openSettings()
        app.setting("Private DNS")
        app.tap("Off: ask the network’s server")
        app.leaveSettings()
        app.tap("Try again")
        app.waitUntil("the site is there", 60_000) { "Wikipedia" in app.pageTexts() }
    }

    @Test
    fun developerTools() {
        app.openSettings()
        app.setting("Developer tools")
        app.leaveSettings()
        site.page("/debug", "Debug", "#fff", "<h1>Debug</h1><script>console.log('a message for the console'); fetch('/data')</script>")
        open("/debug", "Debug")
        app.type("about:inspector")
        app.see(By.textContains("GET ${site.url("/debug")}"))
        app.see(By.textContains("GET ${site.url("/data")}"))
        app.screenshot("inspector")
        app.tap("Console")
        app.see(By.textContains("a message for the console"))
    }

    /** Needs the internet. */
    @Test
    fun diagnostics() {
        app.type("about:net")
        app.see("Network check")
        app.fill("example.com")
        app.tap("Check")
        app.see("Get an answer")
        app.screenshot("about-net")
        assertEquals("all four steps", 4, app.device.findObjects(By.desc("Works")).size)
        app.fill("no-such-site.invalid")
        app.tap("Check")
        app.waitUntil("the first step fails") { app.find(By.desc("Failed"), 0) != null }
        app.back()

        app.type("about:perf")
        app.see(By.textEndsWith(" MB"))
        Log.i("E2E", "RESULT about:perf ${app.visibleTexts()}")
        app.back()
        app.type("about:version")
        app.see("Engine")
        app.screenshot("about-version")
        val texts = app.visibleTexts()
        Log.i("E2E", "RESULT about:version $texts")
        assertTrue(texts, "162.0" in texts)
    }
}
