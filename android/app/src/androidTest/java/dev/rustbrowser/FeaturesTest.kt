package dev.rustbrowser

import android.graphics.Color
import android.net.Uri
import android.os.SystemClock
import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeLeft
import androidx.compose.ui.test.swipeRight
import androidx.core.view.accessibility.AccessibilityNodeInfoCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.rustbrowser.ffi.DownloadState
import dev.rustbrowser.ffi.LoadState
import dev.rustbrowser.ffi.Theme
import dev.rustbrowser.ffi.ToolbarPosition
import dev.rustbrowser.ui.ADDRESS_BAR
import dev.rustbrowser.ui.FIND_FIELD
import dev.rustbrowser.ui.PROMPT_FIELD
import dev.rustbrowser.ui.TABS_BUTTON
import dev.rustbrowser.ui.tabTag
import java.io.File
import org.junit.After
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Everything around the page: tabs, privacy, dialogs, settings and tools. */
@RunWith(AndroidJUnit4::class)
class FeaturesTest : AppTest() {
    private val file = ByteArray(300_000) { (it * 7).toByte() }

    override val site = TestSite(
        mapOf(
            "/red" to page("red", "background:#f00"),
            "/green" to page("green", "background:#0f0"),
            "/lighthouse" to page("Lighthouses of the north", "background:#0f0"),
            "/ads" to page(
                "ads", "margin:0;background:#0f0",
                "<script src='https://ad.doubleclick.net/ad.js'></script>" +
                    "<script src='https://www.google-analytics.com/analytics.js'></script>",
            ),
            "/secret" to page(
                "secret", "background:#00f",
                "<script>document.cookie='private=1;max-age=9999';localStorage.setItem('private','1')</script>",
            ),
            "/traces" to page(
                "traces", "",
                "<script>document.title='traces:'+document.cookie+':'+localStorage.getItem('private')</script>",
            ),
            "/dialogs" to page(
                "dialogs", "",
                """<script>setTimeout(() => {
                    alert('Hello there');
                    const sure = confirm('Are you sure?');
                    const name = prompt('Your name?', 'nobody');
                    document.title = 'answers:' + sure + ':' + name;
                }, 300)</script>""",
            ),
            "/select" to page(
                "select", "margin:0",
                "<select style='width:100%;height:60vh;font-size:40px' onchange=\"document.title='chose '+value\">" +
                    "<option>apple<option>banana<option disabled>cherry</select>",
            ),
            "/find" to page("find", "font-size:20px", "<p>One whale, two whales.<p style='margin-top:300vh'>Whale."),
            "/article" to page(
                "Tides", "",
                "<div>Menu Shop Sale</div><article><h1>Tides</h1>" +
                    "<p>${"The sea rises and falls twice a day, because the moon pulls at it. ".repeat(8)}</p>".repeat(6) +
                    "</article><div>Other things to buy</div>",
            ),
            "/download" to page(
                "download", "margin:0", "<a href='/files/tides.bin' style='display:block;height:100vh;background:#ff0'></a>",
            ),
            "/phone" to page("phone", "margin:0", "<a href='tel:+15550100' style='display:block;height:100vh'>Call</a>"),
            "/location" to page(
                "location", "",
                "<script>navigator.geolocation.getCurrentPosition(p => document.title='located', " +
                    "e => document.title='refused ' + e.code)</script>",
            ),
            "/spoken" to page(
                "spoken", "font-size:30px", "<h1>A spoken heading</h1><p><a href='/green'>Go to the green page</a></p>",
            ),
        ),
        mapOf("/files/tides.bin" to file),
    )

    @Test
    fun blocksAdsUnlessTheShieldIsOff() {
        visit("/ads", "ads")
        // Servo may ask for a script twice: to fetch it early, and to run it.
        waitUntil("both trackers are blocked") { (tab?.blockedOnPage ?: 0u) >= 2u }

        compose.onNode(hasContentDescription(string(R.string.site_info), substring = true)).performClick()
        screenshot("site")
        click(R.string.shield)
        waitUntil("the shield is down") { tab?.shieldEnabled == false }
        pressBack()
        button(R.string.reload).performClick()
        waitUntil("nothing is blocked") { tab?.blockedOnPage == 0u && tab?.title == "ads" && !loading() }
    }

    /** Needs the internet: downloads the lists that a person gets. */
    @Test
    fun updatesTheBlockLists() {
        query { updateFilters() }
        visit("/ads", "ads")
        // Servo may ask for a script twice: to fetch it early, and to run it.
        waitUntil("both trackers are blocked") { (tab?.blockedOnPage ?: 0u) >= 2u }
    }

    @Test
    fun switchesTabs() {
        visit("/red", "red")
        waitForColor(Color.RED)
        menu(R.string.new_tab)
        waitUntil("a new tab opened") { engine.state.value.tabs.size == 2 && tab?.url == null }
        screenshot("start")
        visit("/green", "green")
        waitForColor(Color.GREEN)

        compose.onNodeWithTag(TABS_BUTTON).performClick()
        waitUntil("both tabs are shown") { isTagShown(tabTag(1)) }
        waitUntil("both have a picture") { engine.state.value.tabs.all { it.thumbnailVersion > 0u } }
        SystemClock.sleep(500) // Only for the screenshot.
        screenshot("tabs")
        compose.onNodeWithTag(tabTag(0)).performClick()
        waitUntil("the first tab is back") { tab?.title == "red" }
        waitForColor(Color.RED)

        // Swiping across the address bar turns to the next tab and back.
        compose.onNodeWithTag(ADDRESS_BAR).performTouchInput { swipeLeft() }
        waitUntil("the next tab is shown") { tab?.title == "green" }
        compose.onNodeWithTag(ADDRESS_BAR).performTouchInput { swipeRight() }
        waitUntil("the first tab is shown") { tab?.title == "red" }

        compose.onNodeWithTag(TABS_BUTTON).performClick()
        waitUntil("the tabs are shown") { isTagShown(tabTag(1)) }
        compose.onAllNodes(hasContentDescription(string(R.string.close_tab)))[1].performClick()
        waitUntil("one tab is left") { engine.state.value.tabs.size == 1 }
        click(R.string.undo_close)
        waitUntil("the tab is back") { engine.state.value.tabs.any { it.url == site.url("/green") } }
        pressBack()
    }

    @Test
    fun privateTabsLeaveNothingBehind() {
        menu(R.string.new_private_tab)
        waitUntil("a private tab opened") { tab?.private == true }
        visit("/secret", "secret")
        visit("/traces", "traces:private=1:1")

        compose.onNodeWithTag(TABS_BUTTON).performClick()
        waitUntil("only the private tab is shown") { isTagShown(tabTag(0)) }
        compose.onAllNodesWithTag(tabTag(1)).assertCountEquals(0)
        click(R.string.close_all)
        waitUntil("no private tab is left") { engine.state.value.tabs.none { it.private } }
        pressBack()

        visit("/traces", "traces::null")
        assertTrue("not in the history", query { history("secret", 10u, 0u) }.isEmpty())
        assertTrue("not suggested", query { suggestions("secret", 10u) }.isEmpty())
        assertFalse("nothing to undo", engine.state.value.canUndoClose && engine.state.value.tabs.any { it.private })
    }

    @Test
    fun suggestsVisitedPagesAndBookmarks() {
        visit("/lighthouse", "Lighthouses of the north")
        waitUntil("the visit is remembered") { query { suggestions("lighth", 5u) }.isNotEmpty() }
        visit("/red", "red")

        compose.onNodeWithTag(ADDRESS_BAR).performClick()
        compose.waitForIdle()
        compose.onNodeWithTag(ADDRESS_BAR).performTextReplacement("lighth")
        waitUntil("the page is suggested") { isShown("Lighthouses of the north") }
        screenshot("suggestions")
        click("Lighthouses of the north")
        waitForPage("Lighthouses of the north")

        button(R.string.menu).performClick()
        button(R.string.add_bookmark).performClick()
        waitUntil("the page is bookmarked") { tab?.bookmarked == true }
        menu(R.string.bookmarks)
        waitUntil("the bookmark is listed") { isShown("Lighthouses of the north") }
        screenshot("bookmarks")
        button(R.string.delete).performClick()
        waitUntil("the bookmark is gone") { isShown(string(R.string.no_bookmarks)) }
        pressBack()
    }

    @Test
    fun answersDialogsOfThePage() {
        openPath("/dialogs")
        waitUntil("the alert is shown") { isShown("Hello there") }
        screenshot("alert")
        click(R.string.ok)
        waitUntil("the question is shown") { isShown("Are you sure?") }
        click(R.string.cancel)
        waitUntil("the prompt is shown") { isTagShown(PROMPT_FIELD) }
        compose.onNodeWithTag(PROMPT_FIELD).performTextReplacement("Asha")
        click(R.string.ok)
        waitUntil("the page got the answers") { tab?.title == "answers:false:Asha" }
    }

    @Test
    fun choosesFromADropDown() {
        visit("/select", "select")
        waitUntil("the page is drawn") { capture() != null }
        SystemClock.sleep(500)
        tap(y = 0.3f)
        waitUntil("the choices are shown") { isShown("banana") }
        screenshot("select")
        click("banana")
        waitUntil("the page knows the choice") { tab?.title == "chose banana" }
    }

    @Test
    fun keepsSettings() {
        menu(R.string.settings)
        screenshot("settings")
        click(R.string.toolbar_position)
        click(R.string.top)
        waitUntil("the address bar is at the top") {
            engine.settings.value?.toolbarPosition == ToolbarPosition.TOP
        }
        click(R.string.theme)
        click(R.string.theme_amoled)
        waitUntil("the theme is black") { engine.settings.value?.theme == Theme.AMOLED }
        pressBack()
        visit("/green", "green")
        waitForColor(Color.GREEN)
        screenshot("black")

        val saved = File(compose.activity.filesDir, "browser/config.json").readText()
        assertTrue(saved, saved.contains("\"top\"") && saved.contains("\"amoled\""))
        compose.activityRule.scenario.recreate()
        waitForColor(Color.GREEN)
        val bar = compose.onNodeWithTag(ADDRESS_BAR).fetchSemanticsNode().boundsInWindow
        assertTrue("above the page: $bar", bar.bottom < compose.activity.window.decorView.height / 2)
    }

    @Test
    fun findsTextInThePage() {
        visit("/find", "find")
        menu(R.string.find_in_page)
        compose.onNodeWithTag(FIND_FIELD).performTextReplacement("whale")
        waitUntil("three are found") { engine.state.value.find?.total == 3u }
        button(R.string.find_next).performClick()
        waitUntil("the second one is shown") { engine.state.value.find?.current == 2u }
        screenshot("find")
        button(R.string.close).performClick()
        waitUntil("the search is over") { engine.state.value.find == null }
    }

    @Test
    fun showsArticlesInReaderMode() {
        visit("/article", "Tides")
        menu(R.string.reader_mode)
        // The reader has its own background, unlike the page, which is white.
        waitUntil("the reader is on screen") { tab?.readerActive == true && Color.red(cornerColor()) in 246..253 }
        waitForText()
        screenshot("reader")
        menu(R.string.reader_mode)
        waitUntil("the page is back") { tab?.readerActive == false && Color.red(cornerColor()) == 255 }
    }

    @Test
    fun downloadsToTheSharedFolder() {
        visit("/download", "download")
        waitForColor(Color.YELLOW)
        tap()
        waitUntil("the file is saved") {
            engine.downloads.value.any { it.fileName == "tides.bin" && it.state == DownloadState.SAVED }
        }
        val download = engine.downloads.value.first { it.fileName == "tides.bin" }
        val uri = Uri.parse(checkNotNull(download.publicUri))
        val saved = compose.activity.contentResolver.openInputStream(uri).use { checkNotNull(it).readBytes() }
        assertArrayEquals(file, saved)
        assertFalse("the original is gone", File(download.path).exists())
        menu(R.string.downloads)
        waitUntil("it is listed") { isShown("tides.bin") }
        screenshot("downloads")
        button(R.string.remove_from_list).performClick()
        waitUntil("the list is empty") { engine.downloads.value.isEmpty() }
        pressBack()
    }

    @Test
    fun asksBeforeOpeningAnotherApp() {
        visit("/phone", "phone")
        SystemClock.sleep(500)
        tap()
        waitUntil("the number is shown") { isShown(string(R.string.open_other_app, "+15550100")) }
        screenshot("external")
        click(R.string.cancel)
        assertEquals("phone", tab?.title)
    }

    @Test
    fun asksBeforeGivingAwayTheLocation() {
        openPath("/location")
        waitUntil("the user is asked") { isShown(string(R.string.block)) }
        screenshot("permission")
        click(R.string.block)
        waitUntil("the page is refused") { tab?.title == "refused 1" }
        assertTrue("not remembered", query { sitePermissions() }.isEmpty())
    }

    @Test
    fun longPressOffersWhatCanBeDoneWithALink() {
        visit("/download", "download")
        waitForColor(Color.YELLOW)
        press(millis = 900)
        waitUntil("the menu is shown") { isShown(string(R.string.copy_link)) }
        screenshot("context")
        click(R.string.open_in_private_tab)
        waitUntil("a private tab opened") { tab?.private == true }
    }

    @Test
    fun pullingDownReloads() {
        visit("/green", "green")
        waitForColor(Color.GREEN)
        val before = site.hits("/green")
        gesture(List(40) { 0.2f + 0.6f * it / 39 }, stepMs = 16)
        waitUntil("the page was requested again") { site.hits("/green") > before }
    }

    /** Reads the page the way TalkBack does, and follows a link in it. */
    @Test
    fun screenReadersCanUseThePage() {
        visit("/spoken", "spoken")
        waitUntil("the heading is spoken") { findSpoken("A spoken heading")?.isHeadingCompat() == true }
        val link = checkNotNull(findSpoken("Go to the green page")) { "There is no link" }
        assertTrue(link.isClickable)
        assertTrue(link.performAction(AccessibilityNodeInfo.ACTION_CLICK))
        waitForPage("green")
    }

    /** A test that fails halfway must not change the outcome of the next one. */
    @After
    fun restoreChoices() {
        query { updateSettings(settings().copy(toolbarPosition = ToolbarPosition.BOTTOM, theme = Theme.SYSTEM)) }
        waitUntil("the settings are as before") { engine.settings.value?.theme == Theme.SYSTEM }
        if (tab?.shieldEnabled == false) {
            query { setShield(true) }
            waitUntil("the shield is up again") { tab?.shieldEnabled == true }
        }
    }

    // --- Helpers ---

    private fun openPath(path: String) = open(site.url(path))

    private fun visit(path: String, title: String) {
        openPath(path)
        waitForPage(title)
    }

    private fun pressBack() {
        // The real key, because it also has to reach menus, which are windows of their own.
        instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
        compose.waitForIdle()
    }

    private fun cornerColor() = capture()?.getPixel(5, 5) ?: Color.BLACK

    private fun loading() = tab?.state != LoadState.COMPLETE

    private fun press(millis: Long) = gesture(listOf(0.5f, 0.5f), stepMs = millis)

    private fun findSpoken(text: String): AccessibilityNodeInfo? {
        fun find(node: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            if (node.contentDescription?.toString() == text) return node
            return (0 until node.childCount).firstNotNullOfOrNull { index -> node.getChild(index)?.let(::find) }
        }
        return instrumentation.uiAutomation.rootInActiveWindow?.let(::find)
    }

    private fun AccessibilityNodeInfo.isHeadingCompat() =
        AccessibilityNodeInfoCompat.wrap(this).isHeading
}
