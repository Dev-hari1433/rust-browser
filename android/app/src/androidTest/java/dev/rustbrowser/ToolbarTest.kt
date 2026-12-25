package dev.rustbrowser

import android.accessibilityservice.AccessibilityService
import android.app.UiAutomation
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.graphics.Color
import android.os.Build
import android.os.SystemClock
import android.view.KeyEvent
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import androidx.lifecycle.Lifecycle
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.rustbrowser.device.HomeScreen
import dev.rustbrowser.ui.ADDRESS_BAR
import dev.rustbrowser.ui.FIND_FIELD
import dev.rustbrowser.ui.TABS_BUTTON
import java.net.ServerSocket
import org.junit.Assert.assertEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The toolbar, the menu, the Back key, and what other apps hand over. */
@RunWith(AndroidJUnit4::class)
class ToolbarTest : AppTest() {
    override val site = TestSite(
        mapOf(
            "/red" to page("red", "background:#f00"),
            "/green" to page("green", "background:#0f0"),
            "/blue" to page("blue", "background:#00f"),
            "/video" to page("video", "margin:0", "<a href='/film.mp4' style='display:block;height:100vh;background:#ff0'></a>"),
            "/article" to page(
                "Tides", "",
                "<article><h1>Tides</h1>" +
                    "<p>${"The sea rises and falls twice a day, because the moon pulls at it. ".repeat(8)}</p>".repeat(6) + "</article>",
            ),
        ),
    )

    @Test
    fun holdingAnArrowShowsTheHistory() {
        visit("/red", "red")
        visit("/green", "green")
        visit("/blue", "blue")
        button(R.string.back).performTouchInput { longClick() }
        waitUntil("the pages are listed") { isShown("red") && isShown("green") && isShown("blue") }
        screenshot("history-popup")
        click("red")
        waitForPage("red")
        waitForColor(Color.RED)
        button(R.string.forward).performTouchInput { longClick() }
        click("blue")
        waitForPage("blue")
    }

    @Test
    fun backUndoesOneThingAtATime() {
        visit("/red", "red")
        query { openLink(site.url("/article"), background = false) }
        waitForPage("Tides")
        menu(R.string.reader_mode)
        waitUntil("the reader is on") { tab?.readerActive == true }
        menu(R.string.find_in_page)
        waitUntil("the search is open") { isTagShown(FIND_FIELD) }
        // The keyboard takes the first press, once it is there. It is slow to come and to go.
        SystemClock.sleep(1_000)
        repeat(3) {
            if (isTagShown(FIND_FIELD)) pressBack()
            SystemClock.sleep(1_000)
        }
        waitUntil("the search is closed") { !isTagShown(FIND_FIELD) }
        assertTrue("still in the reader", tab?.readerActive == true)
        pressBack()
        waitUntil("the reader is off") { tab?.readerActive == false }
        waitForPage("Tides")
        pressBack()
        waitForPage("red")
        assertEquals("the tab is closed", 1, engine.state.value.tabs.size)
        // Nothing is left to undo, so this leaves the app, which goes on in the background.
        val activity = compose.activity
        instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
        waitForState(Lifecycle.State.CREATED)
        activity.startActivity(Intent(activity, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        waitForState(Lifecycle.State.RESUMED)
        waitForColor(Color.RED)
        assertSame(activity, compose.activity)
    }

    @Test
    fun theAddressCanBeCopiedClearedAndPasted() {
        visit("/red", "red")
        tagged(ADDRESS_BAR).performClick()
        waitUntil("the tools are there") { isShown(string(R.string.copy)) && isShown(string(R.string.share)) }
        screenshot("address")
        assertEquals(1, countChoosers { click(R.string.share) })
        click(R.string.copy)
        waitUntil("it is copied") { clipboard() == site.url("/red") }
        waitUntil("the toolbar is back") { isTagShown(TABS_BUTTON) }
        tagged(ADDRESS_BAR).performClick()
        button(R.string.clear).performClick()
        waitUntil("the field is empty") {
            val field = node(hasTestTag(ADDRESS_BAR) and hasSetTextAction()).fetchSemanticsNode()
            field.config[SemanticsProperties.EditableText].text.isEmpty()
        }
        // Clearing an empty field ends typing.
        button(R.string.cancel).performClick()
        waitUntil("the toolbar is back") { isTagShown(TABS_BUTTON) }

        instrumentation.runOnMainSync {
            compose.activity.getSystemService(ClipboardManager::class.java)
                .setPrimaryClip(ClipData.newPlainText(null, site.url("/green")))
        }
        tagged(ADDRESS_BAR).performClick()
        click(R.string.paste_and_go)
        waitForPage("green")
    }

    @Test
    fun stopEndsLoading() {
        // Nobody answers there.
        val silent = ServerSocket(0)
        open("http://127.0.0.1:${silent.localPort}/")
        button(R.string.stop).performClick()
        waitUntil("it stopped") {
            compose.onAllNodes(hasContentDescription(string(R.string.stop))).fetchSemanticsNodes().isEmpty()
        }
        silent.close()
        visit("/green", "green")
    }

    @Test
    fun zoomsAndAsksForTheDesktopSite() {
        visit("/red", "red")
        button(R.string.menu).performClick()
        button(R.string.zoom_in).performClick()
        waitUntil("it is larger") { tab?.zoomPercent == 110u }
        button(R.string.zoom_out).performClick()
        waitUntil("it is as before") { tab?.zoomPercent == 100u }
        button(R.string.zoom_out).performClick()
        waitUntil("it is smaller") { tab?.zoomPercent == 90u }
        screenshot("menu")
        click(string(R.string.percent, 90))
        waitUntil("it is normal") { tab?.zoomPercent == 100u }
        find(R.string.desktop_site)
        waitUntil("the desktop site is on") { tab?.desktopMode == true }
        waitForPage("red")
        menu(R.string.desktop_site)
        waitUntil("it is off again") { tab?.desktopMode == false }
    }

    @Test
    fun pagesGoToOtherApps() {
        visit("/video", "video")
        waitForColor(Color.YELLOW)
        assertEquals("shared", 1, countChoosers { menu(R.string.share_page) })
        assertEquals("opened elsewhere", 1, countChoosers { menu(R.string.open_in_other_app) })
        // Links to films in particular, which Servo cannot play.
        press(millis = 900)
        waitUntil("the menu is shown") { isShown(string(R.string.open_in_other_app)) }
        assertEquals("a film", 1, countChoosers { click(R.string.open_in_other_app) })
    }

    @Test
    fun iconsOnTheHomeScreenOpenTheirPage() {
        visit("/red", "red")
        // The question whether to add it belongs to the home screen app.
        menu(R.string.add_to_home_screen)
        waitUntil("the home screen asks") { !compose.activity.hasWindowFocus() }
        SystemClock.sleep(1_000)
        screenshot("pin")
        instrumentation.uiAutomation.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK)
        waitUntil("the question is gone") { compose.activity.hasWindowFocus() }
        val shortcut = HomeScreen.shortcut(compose.activity, site.url("/green"), "Green")
        assertEquals("Green", shortcut.shortLabel.toString())
        instrumentation.runOnMainSync { compose.activity.startActivity(shortcut.intent) }
        waitForPage("green")
    }

    @Test
    fun sharedTextOpensOrSearches() {
        fun share(text: String) = instrumentation.runOnMainSync {
            val intent = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
            // Without naming the activity, this also checks what the manifest says.
            compose.activity.startActivity(intent.setPackage(compose.activity.packageName))
        }
        share("A fine page: ${site.url("/green")}")
        waitForPage("green")
        share("tides and moon")
        waitUntil("it is searched for") {
            tab?.url.orEmpty().let { it.contains("duckduckgo") && it.contains("tides") }
        }
    }

    @Test
    fun turningThePhoneKeepsThePage() {
        visit("/red", "red")
        waitForColor(Color.RED)
        val (hits, activity) = site.hits("/red") to compose.activity
        try {
            turn(UiAutomation.ROTATION_FREEZE_90, wide = true)
            waitForColor(Color.RED)
            screenshot("landscape")
            if (Build.VERSION.SDK_INT >= 30) shell("cmd uimode night yes")
            waitForColor(Color.RED)
        } finally {
            if (Build.VERSION.SDK_INT >= 30) shell("cmd uimode night no")
            turn(UiAutomation.ROTATION_FREEZE_0, wide = false)
        }
        waitForColor(Color.RED)
        instrumentation.uiAutomation.setRotation(UiAutomation.ROTATION_UNFREEZE)
        assertSame("the screen was not started again", activity, compose.activity)
        assertEquals("the page was not loaded again", hits, site.hits("/red"))
    }

    /** Android forgets a request that comes while it is still busy with another change. */
    private fun turn(rotation: Int, wide: Boolean) = waitUntil(if (wide) "it is wide" else "it is tall") {
        instrumentation.uiAutomation.setRotation(rotation)
        SystemClock.sleep(1_000)
        surface().width > surface().height == wide
    }

    private fun waitForState(state: Lifecycle.State) = waitUntil("the app is $state") {
        compose.activity.lifecycle.currentState == state
    }

    private fun clipboard(): String? {
        var text: String? = null
        instrumentation.runOnMainSync {
            text = compose.activity.getSystemService(ClipboardManager::class.java).primaryClip?.getItemAt(0)?.text?.toString()
        }
        return text
    }
}
