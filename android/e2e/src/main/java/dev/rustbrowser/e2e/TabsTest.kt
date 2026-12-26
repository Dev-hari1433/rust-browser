package dev.rustbrowser.e2e

import android.graphics.Bitmap
import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import dev.rustbrowser.e2e.PagesTest.Companion.BLUE
import dev.rustbrowser.e2e.PagesTest.Companion.GREEN
import dev.rustbrowser.e2e.PagesTest.Companion.RED
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/** Several pages at once, private ones, and what is left of them later. */
@RunWith(AndroidJUnit4::class)
class TabsTest : FeatureTest() {
    @Before
    fun pages() {
        site.measuredPage("/red", "Red", "#f00")
        site.measuredPage("/green", "Green", "#0f0")
        site.measuredPage("/blue", "Blue", "#00f")
    }

    private fun openRedAndGreen() {
        open("/red", "Red")
        app.waitForColor(RED)
        app.menu("New tab")
        app.see(By.res("start-page"))
        open("/green", "Green")
        app.waitForColor(GREEN)
    }

    @Test
    fun switchingClosingAndUndo() {
        openRedAndGreen()
        app.openTabs()
        app.see("Normal (2)")
        // The pictures show the pages.
        app.waitUntil("both pictures are there") {
            val (first, second) = listOf("tab-0", "tab-1").map { app.see(By.res(it)).visibleBounds }
            fun colorOf(place: android.graphics.Rect) = app.color(
                place.exactCenterX() / app.device.displayWidth, place.exactCenterY() / app.device.displayHeight,
            )
            app.isNear(colorOf(first), RED) && app.isNear(colorOf(second), GREEN)
        }
        app.screenshot("tabs")
        app.tap(By.res("tab-0"))
        app.seeInPage("Red")
        app.waitForColor(RED)

        // Swiping across the address bar turns to the next tab and back.
        fun swipeBar(left: Boolean) {
            val bar = app.see(App.address).visibleBounds
            val (from, to) = listOf(bar.right - 20, bar.left + 20).let { if (left) it else it.reversed() }
            app.device.swipe(from, bar.centerY(), to, bar.centerY(), 20)
        }
        swipeBar(left = true)
        app.waitForColor(GREEN)
        swipeBar(left = false)
        app.waitForColor(RED)

        app.openTabs()
        app.tap(By.desc("Tab actions"))
        app.tap("Show as list")
        app.tap(By.desc("Tab actions"))
        app.see("Show as grid")
        app.back()
        app.screenshot("tabs-as-list")
        app.waitUntil("both can be closed") { app.device.findObjects(By.desc("Close tab")).size == 2 }
        app.device.findObjects(By.desc("Close tab"))[1].click()
        app.see("Normal (1)")
        app.tap("Undo close")
        app.see("Normal (2)")
        app.tap(By.res("tab-1"))
        app.waitForColor(GREEN)
    }

    /** Made from the menu of a tab and by dragging, used from the strip, and closed as one. */
    @Test
    fun tabsLiveInGroups() {
        openRedAndGreen()
        app.openTabs()
        app.see(By.res("tab-0")).longClick()
        app.tap("Add to group")
        app.see("New group")
        app.fill("Trip")
        app.tap(By.desc("Violet"))
        app.screenshot("group-new")
        app.tap("Create group")
        app.see(By.res("group-0"))
        app.see("Trip")
        app.see("Groups (1)")

        // The other one is dragged into it.
        app.waitUntil("the green tab is in the group") {
            val tab = app.find(By.res("tab-1"), 2_000)?.visibleBounds
            val group = app.find(By.res("group-0"), 2_000)?.visibleBounds
            if (tab != null && group != null) app.device.drag(tab.centerX(), tab.centerY(), group.centerX(), group.centerY(), 40)
            app.find(By.res("tab-1"), 2_000) == null
        }
        app.screenshot("tabs-grouped")
        app.tap("Groups (1)")
        app.tap("Trip")
        app.see(By.res("group-sheet"))
        app.see(By.res("group-tab-1"))
        app.screenshot("group-sheet")
        app.fill("Rome")
        app.tap("New tab in this group")
        app.see(By.res("start-page"))
        tabCount(3)

        // The strip leads to the others.
        app.see(By.res("group-strip"))
        app.tap(By.desc("Red"))
        app.seeInPage("Red")
        app.waitForColor(RED)
        app.screenshot("group-strip")
        app.tap(By.desc("Green"))
        app.waitForColor(GREEN)
        app.tap(By.desc("Group: Rome"))
        app.see(By.res("group-tab-2"))
        app.tap(By.desc("More for this group"))
        app.tap("Ungroup the tabs")
        app.seeNoMore(By.res("group-strip"))
        tabCount(3)

        // Dropped onto another tab, it makes a new group, which goes and comes back as one.
        app.openTabs()
        app.waitUntil("two tabs are a group") {
            val (first, second) = listOf("tab-0", "tab-1").map { app.find(By.res(it), 2_000)?.visibleBounds }
            if (first != null && second != null) app.device.drag(second.centerX(), second.centerY(), first.centerX(), first.centerY(), 40)
            app.find(By.res("group-0"), 2_000) != null
        }
        app.see("2 tabs")
        app.withLongMessages {
            app.tap(By.desc("Close group"))
            app.see("Normal (1)")
            app.tap("Undo close")
            app.see("Normal (3)")
        }
        app.see("2 tabs")
    }

    @Test
    fun privateTabsLeaveNothingBehind() {
        site.page(
            "/secret", "Secret", "#00f",
            """<h1>Secret</h1><script>
               document.cookie = 'secret=1;max-age=9999'; localStorage.secret = '1'; say('kept')</script>""",
        )
        site.page(
            "/traces", "Traces", "#fff",
            "<h1>Traces</h1><script>say('traces:' + document.cookie + ':' + localStorage.secret)</script>",
        )
        app.menu("New private tab")
        app.see("Private tab")
        app.type(site.url("/secret"))
        site.waitForWords("kept")
        app.seeInPage("Secret")
        SystemClock.sleep(1_000)
        assertFalse("a private page is on a screenshot", showsColor(BLUE))
        app.type(site.url("/traces"))
        site.waitForWords("traces:secret=1:1")

        app.openTabs()
        app.see("Private (1)")
        app.tap(By.desc("Close private tabs and delete their data"))
        app.see(By.res("start-page"))
        app.type(site.url("/traces"))
        site.waitForWords("traces::undefined")
        app.menu("History")
        app.see("Traces")
        app.fill("secret")
        app.see("No visited pages")
        app.back()
        app.back()

        // And a new private session knows nothing of the last one.
        site.forget()
        app.menu("New private tab")
        app.see("Private tab")
        app.type(site.url("/traces"))
        site.waitForWords("traces::undefined")
    }

    /** Android hands out black, or nothing, for windows that are protected. */
    private fun showsColor(color: Int): Boolean {
        val picture = InstrumentationRegistry.getInstrumentation().uiAutomation.takeScreenshot()
            ?.copy(Bitmap.Config.ARGB_8888, false) ?: return false
        return (1..9).any { app.isNear(picture.getPixel(picture.width / 2, picture.height * it / 10), color) }
    }

    @Test
    fun tabsComeBackAfterAStart() {
        openRedAndGreen()
        // Written shortly after the last change.
        SystemClock.sleep(3_000)
        app.start()
        tabCount(2)
        app.seeInPage("Green")
        app.waitForColor(GREEN)
        app.openTabs()
        app.tap(By.res("tab-0"))
        app.seeInPage("Red")

        app.openSettings()
        app.setting("Reopen tabs at the next start")
        SystemClock.sleep(3_000)
        app.start()
        app.see(By.res("start-page"))
        tabCount(1)
    }

    @Test
    fun tabsBeyondTheLimitSleepAndWakeUp() {
        app.openSettings()
        app.setting("Pages kept in memory")
        app.tap("2")
        app.see(By.text("2"))
        app.leaveSettings()
        open("/blue", "Blue")
        open("/red", "Red")
        for (path in listOf("/green" to "Green", "/blue" to "Blue")) {
            app.menu("New tab")
            app.see(By.res("start-page"))
            open(path.first, path.second)
        }
        app.type("about:perf")
        app.see("Hibernated tabs")
        app.screenshot("about-perf")
        app.waitUntil("one of three sleeps") {
            val texts = app.visibleTexts()
            "Hibernated tabs | 1" in texts && "Tabs in memory | 2" in texts
        }
        app.back()
        app.screenshot("after-about-perf")
        site.forget()
        app.openTabs()
        app.tap(By.res("tab-0"))
        app.seeInPage("Red")
        app.waitForColor(RED)
        assertEquals("loaded again", 1, site.hits("/red"))
        // It still knows where it has been.
        app.back()
        app.seeInPage("Blue")
        assertTrue(site.hits("/blue") >= 1)
    }

    /** It loads completely before it is on the screen for the first time. */
    @Test
    fun aPageFromTheBackgroundCanBeRead() {
        site.page("/links", "Links", "#fff", "<h1>Links</h1><a class=big href='/loaded'>Read later</a>")
        site.page("/loaded", "Loaded", "#0f0", "<h1>Loaded</h1><script>onload = () => say('loaded')</script>")
        open("/links", "Links")
        app.holdInPage("Read later")
        app.tapInList("Open in new tab")
        tabCount(2)
        site.waitForWords("loaded")
        SystemClock.sleep(2_000)
        app.openTabs()
        app.tap(By.res("tab-1"))
        app.waitForColor(GREEN)
        app.seeInPage("Loaded")
    }

    @Test
    fun burningEndsTheSession() {
        site.page("/login", "Login", "#fff", "<h1>Login</h1><script>document.cookie='user=me;max-age=9999'</script>")
        site.page("/who", "Who", "#fff", "<h1>Who</h1><script>say('cookie:' + document.cookie)</script>")
        open("/login", "Login")
        app.menu("Burn session now")
        app.see(By.res("start-page"))
        tabCount(1)
        SystemClock.sleep(2_000)
        app.type(site.url("/who"))
        site.waitForWords("cookie:")
        app.menu("History")
        app.see("Who")
        assertFalse("Login" in app.visibleTexts())
    }
}
