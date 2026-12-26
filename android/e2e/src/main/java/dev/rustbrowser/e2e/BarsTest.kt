package dev.rustbrowser.e2e

import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The bars, the menu and the start page: every button does what it says. */
@RunWith(AndroidJUnit4::class)
class BarsTest : FeatureTest() {
    private fun isKeyboardOpen() = "mInputShown=true" in app.shell("dumpsys input_method")

    @Test
    fun theFiveButtons() {
        // Android 14 hides most of the keyboard otherwise, because the emulator has a real one.
        app.shell("settings put secure show_ime_with_hard_keyboard 1")
        site.page("/page", "A page")
        open("/page", "A page")
        val names = listOf("Home page", "Bookmarks", "Start a search", "Show 1 tabs", "Menu")
        val places = names.map { app.see(By.desc(it)).visibleBounds }
        assertEquals("from left to right", places.sortedBy { it.left }, places)
        assertEquals("in one row", 1, places.map { it.centerY() / 10 }.distinct().size)
        val middle = app.device.displayWidth / 2
        assertTrue("the search is in the middle: ${places[2]}", places[2].centerX() in middle - 10..middle + 10)

        app.tap(By.desc("Bookmarks"))
        app.see("No bookmarks here")
        app.back()
        app.tap(By.desc("Start a search"))
        app.see(By.res("address-bar").clazz("android.widget.EditText"))
        app.waitUntil("the keyboard is open") { isKeyboardOpen() }
        app.screenshot("typing")
        app.back()
        app.waitUntil("the keyboard is closed") { !isKeyboardOpen() }
        if (app.find(By.res("address-bar").clazz("android.widget.EditText"), 1_000) != null) app.back()
        app.seeInPage("A page")

        app.see(By.res("tabs-button")).hold()
        app.see("New private tab")
        app.screenshot("tabs-button-menu")
        app.tap("New tab")
        tabCount(2)
        app.see(By.res("tabs-button")).hold()
        app.tap("Close tab")
        tabCount(1)
        app.seeInPage("A page")
        app.goHome()
        app.see(By.res("start-page"))
        app.back()
        app.seeInPage("A page")
        app.openMenu()
        app.screenshot("menu")
    }

    @Test
    fun theMenuIsMadeToMeasure() {
        app.menu("Customize menu")
        app.tap("New private tab")
        app.tap("History")
        app.tap(By.desc("Move Downloads up"))
        app.screenshot("customize-menu")
        app.back()
        app.see(App.address)
        app.tap(By.desc("Menu"))
        app.see("New tab")
        val texts = app.visibleTexts()
        assertFalse(texts, "New private tab" in texts || "History" in texts)
        assertTrue(texts, "Downloads" in texts)
        app.tapInList("Customize menu")
        app.tap("Reset")
        app.back()
        app.menu("History")
        app.see("No visited pages")
    }

    @Test
    fun closedTabsAndSiteData() {
        site.page(
            "/data", "Data", "#fff",
            "<h1>Data</h1><script>say('cookie:' + document.cookie); document.cookie = 'kept=1;max-age=9999'</script>",
        )
        site.page("/other", "Other")
        open("/data", "Data")
        site.waitForWords("cookie:")
        site.forget()
        app.menu("Reload")
        site.waitForWords("cookie:kept=1")
        app.menu("Shred site data")
        app.see(By.textStartsWith("Delete everything that 127.0.0.1"))
        app.screenshot("shred-question")
        site.forget()
        app.tap("Shred")
        // The page is loaded again, and starts with nothing. Then it sets its cookie once more.
        site.waitForWords("cookie:")
        assertFalse("the old cookie is gone at once", site.heard("cookie:kept=1"))

        app.menu("New tab")
        open("/other", "Other")
        app.see(By.res("tabs-button")).hold()
        app.tap("Close tab")
        tabCount(1)
        app.menu("Recent tabs")
        app.screenshot("recent-tabs")
        app.tap("Other")
        tabCount(2)
        app.seeInPage("Other")
    }

    @Test
    fun linksAreCopiedWithoutTracking() {
        site.page("/item", "Item")
        // The lists take it from what is opened, so it is added by the page itself.
        site.page("/start", "Start", "#fff", "<h1>Start</h1><script>history.replaceState(0, '', '/item?id=7&utm_source=mail&fbclid=abc')</script>")
        open("/start", "Start")
        app.tap(App.address)
        app.withLongMessages {
            app.tap("Copy clean link")
            app.see("Link copied without tracking")
        }
        app.waitForClipboardPreview()
        app.tap(App.address)
        app.tap("Paste and go")
        app.seeInPage("Item")
        assertEquals("/item?id=7", site.requests.last { it.path == "/item" }.target)
    }

    @Test
    fun theStartPageIsMadeToMeasure() {
        site.page("/often", "Seen often")
        repeat(3) { open("/often?$it", "Seen often") }
        app.goHome()
        app.see(By.res("shield-card"))
        app.screenshot("start-page-full")
        val before = app.color(0.5f, 0.72f)
        app.tap(App.address)
        val field = By.res("address-bar").clazz("android.widget.EditText")
        app.see(field)
        SystemClock.sleep(1_500)
        // The first may only close the keyboard.
        app.back()
        if (app.find(field, 2_000) != null) app.back()
        app.seeNoMore(field)
        SystemClock.sleep(1_000)
        assertTrue("the picture stays where it is", app.isNear(before, app.color(0.5f, 0.72f)))

        app.tap(By.desc("Customize the start page"))
        app.see("Ember")
        app.screenshot("customize-start-page")
        app.tap("Tide")
        app.tapInList("Show what was blocked")
        app.tapInList("Frequently visited")
        app.back()
        app.seeNoMore(By.res("shield-card"))
        app.see("Seen often").hold()
        app.see("Add to favorites")
        app.screenshot("frequent-sites")
        app.tap("Open in new tab")
        tabCount(2)
        app.see("Seen often").hold()
        app.tap("Remove")
        app.see("Sites that you visit often will show up here.")
        app.tap("Show favorites instead")
        app.see(By.res("add-shortcut"))
    }

    @Test
    fun exitEndsTheSession() {
        site.page("/page", "A page")
        open("/page", "A page")
        app.menu("Exit")
        app.waitUntil("the app is gone") { app.appOnTop() != APP }
        app.start()
        app.see(App.address)
    }
}
