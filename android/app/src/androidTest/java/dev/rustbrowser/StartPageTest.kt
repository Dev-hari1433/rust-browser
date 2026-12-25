package dev.rustbrowser

import android.graphics.Color
import android.util.Log
import android.view.WindowManager
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.rustbrowser.ffi.LoadState
import dev.rustbrowser.ui.ADDRESS_BAR
import dev.rustbrowser.ui.ADD_SHORTCUT
import dev.rustbrowser.ui.NAME_FIELD
import dev.rustbrowser.ui.PRIVATE_START_PAGE
import dev.rustbrowser.ui.QUICK_ACTION
import dev.rustbrowser.ui.SEARCH_CHIPS
import dev.rustbrowser.ui.SHIELD_CARD
import dev.rustbrowser.ui.SHORTCUT
import dev.rustbrowser.ui.START_PAGE
import dev.rustbrowser.ui.START_SEARCH
import dev.rustbrowser.ui.URL_FIELD
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** The start page, and searching from there and from the address bar. */
@RunWith(AndroidJUnit4::class)
class StartPageTest : AppTest() {
    override val site = TestSite(
        mapOf(
            "/red" to page("red", "background:#f00"),
            "/green" to page("green", "background:#0f0"),
            "/find" to page("results", "background:#00f"),
            "/ads" to page("ads", "", "<script src='https://ad.doubleclick.net/ad.js'></script>"),
        ),
    )

    @Test
    fun homeCoversThePageAndBackUncoversIt() {
        assertTrue("a new tab starts there", isTagShown(START_PAGE))
        visit("/red", "red")
        waitForColor(Color.RED)
        button(R.string.home).performClick()
        waitUntil("the start page is shown") { tab?.home == true && isTagShown(START_PAGE) }
        val hits = site.hits("/red")
        pressBack()
        waitUntil("the page is back") { tab?.home == false && !isTagShown(START_PAGE) }
        waitForColor(Color.RED)
        assertEquals("without loading it again", hits, site.hits("/red"))
    }

    @Test
    fun ownSearchEnginesAreCheckedAndUsed() {
        showSettings()
        find(R.string.search_engine)
        button(R.string.add_search_engine).performClick()
        tagged(NAME_FIELD).performTextReplacement("Mine")
        tagged(URL_FIELD).performTextReplacement(site.url("/find"))
        click(R.string.save)
        waitUntil("the mistake is explained") {
            compose.onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.Error)).fetchSemanticsNodes().isNotEmpty()
        }
        screenshot("engine-problem")
        tagged(URL_FIELD).performTextReplacement(site.url("/find?q=%s"))
        click(R.string.save)
        waitUntil("the engine is listed") { isShown("Mine") }
        screenshot("engines")
        click("Mine")
        waitUntil("it is the usual one") { engine.settings.value?.searchName == "Mine" }
        pressBack()
        pressBack()

        open("two words")
        waitForPage("results")
        assertTrue("${tab?.url}", tab?.url in listOf(site.url("/find?q=two+words"), site.url("/find?q=two%20words")))

        showSettings()
        find(R.string.search_engine)
        waitUntil("the engine is listed") { isShown("Mine") }
        button(R.string.delete).performClick()
        waitUntil("another one replaces it") { engine.settings.value?.searchName == "DuckDuckGo" && !isShown("Mine") }
        click("Startpage")
        waitUntil("the choice counts") { engine.settings.value?.searchName == "Startpage" }
        pressBack()
        pressBack()
    }

    @Test
    fun chipsSearchElsewhereOnce() {
        query { addSearchEngine("Once", site.url("/find?q=%s")) }
        visit("/red", "red")
        // With words, a chip searches at once.
        type("tides")
        chip("Once")
        waitForPage("results")
        assertTrue("${tab?.url}", tab?.url.orEmpty().endsWith("q=tides"))

        // Without, it waits for them.
        button(R.string.home).performClick()
        waitUntil("the start page is shown") { isTagShown(START_PAGE) }
        screenshot("start")
        chip("Once")
        waitUntil("the field says where") { isShown(string(R.string.search_with, "Once")) }
        tagged(ADDRESS_BAR).performTextInput("moon")
        tagged(ADDRESS_BAR).performImeAction()
        waitUntil("the search is open") { tab?.url.orEmpty().endsWith("q=moon") }
        assertEquals("the usual engine stays", "DuckDuckGo", engine.settings.value?.searchName)
        query { removeSearchEngine("Once") }
    }

    @Test
    fun theSearchBarStartsTyping() {
        tagged(START_SEARCH).performClick()
        open(site.url("/green"))
        waitForPage("green")
    }

    @Test
    fun speedDialCanBeArranged() {
        fun add(name: String, path: String) {
            tagged(ADD_SHORTCUT).performClick()
            tagged(NAME_FIELD).performTextReplacement(name)
            tagged(URL_FIELD).performTextReplacement(site.url(path))
            click(R.string.save)
            waitUntil("$name is there") { shortcut(name) }
        }
        fun choose(name: String, label: Int) {
            node(hasTestTag(SHORTCUT) and hasText(name)).performTouchInput { longClick() }
            click(label)
        }
        add("One", "/red")
        add("Two", "/green")
        screenshot("speed-dial")
        choose("Two", R.string.move_forward)
        waitUntil("they changed places") { query { shortcuts() }.map { it.title } == listOf("Two", "One") }
        choose("Two", R.string.move_back)
        waitUntil("and back") { query { shortcuts() }.map { it.title } == listOf("One", "Two") }
        choose("One", R.string.edit)
        tagged(NAME_FIELD).performTextReplacement("First")
        click(R.string.save)
        waitUntil("the new name is there") { shortcut("First") }
        choose("Two", R.string.open_in_new_tab)
        waitUntil("it opened behind") { engine.state.value.tabs.size == 2 && tab?.home == true }

        node(hasTestTag(SHORTCUT) and hasText("First")).performClick()
        waitForPage("red")
        button(R.string.home).performClick()
        choose("First", R.string.remove)
        choose("Two", R.string.remove)
        waitUntil("none is left") { !isTagShown(SHORTCUT) }
        assertTrue(query { shortcuts() }.isEmpty())
    }

    @Test
    fun quickActionsOpenTheirScreens() {
        for (label in listOf(R.string.bookmarks, R.string.history, R.string.downloads, R.string.saved_pages, R.string.settings)) {
            action(label)
            // Its title, because what it covers cannot be found.
            waitUntil("${string(label)} opened") { !isTagShown(START_PAGE) && isShown(string(label)) }
            button(R.string.back).performClick()
            waitUntil("the start page is back") { isTagShown(START_PAGE) }
        }
        action(R.string.private_tab)
        waitUntil("a private tab opened") { tab?.private == true && isTagShown(PRIVATE_START_PAGE) }
        assertTrue(isShown(string(R.string.private_not_saved)))
        val window = compose.activity.window
        assertTrue("hidden from recents", window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE != 0)
        // For once, to see what it looks like.
        instrumentation.runOnMainSync { window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
        Thread.sleep(500)
        screenshot("private")
    }

    @Test
    fun theShieldCardCounts() {
        val before = engine.state.value.blockedTotal
        visit("/ads", "ads")
        waitUntil("something was blocked") { engine.state.value.blockedTotal > before }
        button(R.string.home).performClick()
        tagged(SHIELD_CARD).performScrollTo()
        waitUntil("the card shows it") { isShown("%,d".format(engine.state.value.blockedTotal.toLong())) }
    }

    /** Needs the internet. Their pages may change, but the address has to lead there. */
    @Test
    fun everySearchEngineIsReached() {
        for (known in query { searchEngines() }.filter { it.builtIn }) {
            val host = known.template.substringAfter("://").substringBefore('/').split('.').takeLast(2).joinToString(".")
            query { searchWith(known.name, "tides") }
            waitUntil("${known.name} answers") { tab?.url.orEmpty().contains(host) && tab?.state == LoadState.COMPLETE }
            Log.i("RustBrowser", "search ${known.name}: ${tab?.title} ${tab?.url}")
            Thread.sleep(1_000)
            screenshot("search-${known.name.lowercase().replace(' ', '-')}")
        }
    }

    private fun shortcut(name: String) =
        compose.onAllNodes(hasTestTag(SHORTCUT) and hasText(name)).fetchSemanticsNodes().size == 1

    private fun action(label: Int) =
        node(hasTestTag(QUICK_ACTION) and hasText(string(label))).performScrollTo().performClick()

    private fun chip(name: String) {
        waitUntil("the chips are there") {
            compose.onAllNodesWithTag(SEARCH_CHIPS).fetchSemanticsNodes().singleOrNull()?.children?.isNotEmpty() == true
        }
        tagged(SEARCH_CHIPS).performScrollToNode(hasText(name))
        node(hasText(name)).performClick()
        compose.waitForIdle()
    }
}
