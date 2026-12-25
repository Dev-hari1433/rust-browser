package dev.rustbrowser

import android.graphics.Color
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextReplacement
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.rustbrowser.ffi.DohMode
import dev.rustbrowser.ffi.RequestOutcome
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.recordCrash
import dev.rustbrowser.ui.FRAME_HISTOGRAM
import dev.rustbrowser.ui.NAME_FIELD
import dev.rustbrowser.ui.SOURCE_FIELD
import dev.rustbrowser.ui.START_PAGE
import dev.rustbrowser.ui.TABS_BUTTON
import dev.rustbrowser.ui.URL_FIELD
import dev.rustbrowser.ui.tabTag
import java.io.File
import java.net.Socket
import java.net.URL
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Privacy, own scripts and styles, saved pages, and the diagnostics. */
@RunWith(AndroidJUnit4::class)
class ToolsTest : AppTest() {
    override val site = TestSite(
        mapOf(
            "/red" to page("red", "background:#f00"),
            "/green" to page("green", "background:#0f0"),
            "/blue" to page("blue", "background:#00f"),
            "/plain" to page("plain", "", "<p>Black on white."),
            "/tall" to page("tall", "margin:0", "<div style='height:2000vh;background:linear-gradient(#0f0,#00f)'></div>"),
            "/styled" to "<!doctype html><title>styled</title><link rel=stylesheet href='/green.css'><p>Kept",
            "/green.css" to "html{background:#0f0}",
            "/log" to page("log", "", "<script>console.log('Hello inspector')</script><script src='https://ad.doubleclick.net/ad.js'></script>"),
            "/store" to page("store", "", "<script>document.cookie='kept=1;max-age=9999';localStorage.setItem('kept','1')</script>"),
            "/stored" to page("", "", "<script>document.title='stored:'+document.cookie+':'+localStorage.getItem('kept')</script>"),
        ),
    )

    // --- Deleting ---

    @Test
    fun burningClosesAndForgetsEverything() {
        visit("/store", "store")
        visit("/stored", "stored:kept=1:1")
        query { addBookmark(site.url("/red"), "Kept bookmark", null, emptyList()) }
        query { openInTab(site.url("/green"), private = false, background = true) }
        waitUntil("two tabs are open") { engine.state.value.tabs.size == 2 }
        menu(R.string.burn)
        waitUntil("one empty tab is left") { engine.state.value.tabs.size == 1 && isTagShown(START_PAGE) }
        waitUntil("the user is told") { isTextShown("Burned") }
        screenshot("burned")
        assertTrue(query { history("", 10u, 0u) }.isEmpty())
        visit("/stored", "stored::null")
        assertEquals(1, query { searchBookmarks("Kept bookmark") }.size)
        query { searchBookmarks("Kept bookmark").forEach { deleteBookmark(it.id) } }
    }

    @Test
    fun theFlameBurnsPrivateTabs() {
        visit("/red", "red")
        menu(R.string.new_private_tab)
        waitUntil("a private tab opened") { tab?.private == true }
        visit("/store", "store")
        button(R.string.burn_private).performClick()
        waitUntil("only the normal tab is left") { engine.state.value.tabs.size == 1 && tab?.title == "red" }
        visit("/stored", "stored::null")
    }

    @Test
    fun chosenDataIsDeleted() {
        visit("/store", "store")
        waitUntil("the visit is remembered") { query { history("", 10u, 0u) }.isNotEmpty() }
        menu(R.string.clear_browsing_data)
        // Keep cookies and the cache.
        click(R.string.clear_sites_choice)
        click(R.string.clear_cache_choice)
        screenshot("clear")
        click(R.string.clear)
        waitUntil("the user is told") { isTextShown("deleted") }
        assertTrue(query { history("", 10u, 0u) }.isEmpty())
        visit("/stored", "stored:kept=1:1")
        showSettings()
        find(R.string.clear_browsing_data)
        click(R.string.clear)
        waitUntil("the user is told") { isTextShown("deleted") }
        pressBack()
        visit("/stored", "stored::null")
    }

    // --- Settings ---

    @Test
    fun linksAreCleaned() {
        open(site.url("/green?id=1&utm_source=mail&fbclid=x"))
        waitForPage("green")
        waitUntil("only the useful part is left") { tab?.url == site.url("/green?id=1") }
        query { updateSettings(settings().copy(stripTracking = false)) }
        open(site.url("/red?utm_source=mail"))
        waitForPage("red")
        assertEquals(site.url("/red?utm_source=mail"), tab?.url)
    }

    @Test
    fun everySwitchInTheSettingsWorks() {
        showSettings()
        val switches = listOf<Pair<Int, (Settings) -> Any>>(
            R.string.force_dark to { it.forceDark },
            R.string.search_suggestions to { it.searchSuggestions },
            R.string.strip_tracking to { it.stripTracking },
            R.string.block_annoyances to { it.blockAnnoyances },
            R.string.block_ads to { it.blockAds },
            R.string.https_only to { it.httpsOnly },
            R.string.global_privacy_control to { it.globalPrivacyControl },
            R.string.save_history to { it.saveHistory },
            R.string.restore_session to { it.restoreSession },
            R.string.developer_tools to { it.developerTools },
            R.string.diagnostic_server to { it.diagnosticServer },
        )
        for ((label, value) in switches) {
            val before = value(checkNotNull(engine.settings.value))
            find(label)
            waitUntil("${string(label)} changed") { value(checkNotNull(engine.settings.value)) != before }
        }
        for ((label, value) in switches.dropLast(2)) {
            val before = value(checkNotNull(engine.settings.value))
            find(label)
            waitUntil("${string(label)} changed back") { value(checkNotNull(engine.settings.value)) != before }
        }
        find(R.string.private_dns)
        click(R.string.dns_strict)
        waitUntil("lookups are encrypted") { engine.settings.value?.dohMode == DohMode.STRICT }
        find(R.string.private_dns)
        click(R.string.dns_off)
        waitUntil("lookups are as before") { engine.settings.value?.dohMode == DohMode.OFF }
        find(R.string.live_tabs)
        click("4")
        waitUntil("four pages are kept") { engine.settings.value?.maxLiveTabs == 4u }
        find(R.string.own_homepage)
        find(R.string.homepage)
        node(hasSetTextAction()).performTextReplacement(site.url("/blue"))
        click(R.string.save)
        waitUntil("the home page is ours") { engine.settings.value?.homepage == site.url("/blue") }
        pressBack()
        button(R.string.home).performClick()
        waitForPage("blue")
    }

    @Test
    fun tabsWakeUpWhenTheyAreNeeded() {
        query { updateSettings(settings().copy(maxLiveTabs = 2u)) }
        visit("/red", "red")
        for (path in listOf("/green", "/blue")) {
            query { openInTab(site.url(path), private = false, background = false) }
            waitForPage(path.drop(1))
        }
        waitUntil("the first one sleeps") { engine.state.value.tabs.first().hibernated }
        tagged(TABS_BUTTON).performClick()
        tagged(tabTag(0)).performClick()
        waitForPage("red")
        waitForColor(Color.RED)
    }

    // --- Changes to pages ---

    @Test
    fun brightPagesTurnDark() {
        visit("/plain", "plain")
        waitUntil("the page is bright") { Color.red(cornerColor()) > 240 }
        showSettings()
        find(R.string.force_dark)
        pressBack()
        waitUntil("the page is dark") { Color.red(cornerColor()) < 60 }
        screenshot("dark")
    }

    @Test
    fun ownStylesAndScriptsChangePages() {
        visit("/green", "green")
        waitForColor(Color.GREEN)
        showSettings()
        find(R.string.user_content)
        click(R.string.new_style)
        tagged(NAME_FIELD).performTextReplacement("Blue pages")
        tagged(URL_FIELD).performTextReplacement("127.0.0.1")
        tagged(SOURCE_FIELD).performTextReplacement("body, html { background: #00f !important }")
        click(R.string.save)
        waitUntil("the style is listed") { isShown("Blue pages") }

        click(R.string.new_script)
        tagged(SOURCE_FIELD).performTextReplacement("document.title = 'no header'")
        click(R.string.save)
        waitUntil("the mistake is explained") { isTextShown("==UserScript==") }
        tagged(SOURCE_FIELD).performTextReplacement(
            "// ==UserScript==\n// @name Title\n// @match http://127.0.0.1/*\n// ==/UserScript==\ndocument.title += '!'",
        )
        click(R.string.save)
        waitUntil("the script is listed") { isShown("Title") }
        screenshot("user-content")
        pressBack()
        pressBack()
        waitForColor(Color.BLUE)
        waitForPage("green!")

        showSettings()
        find(R.string.user_content)
        node(hasContentDescription("Blue pages")).performClick()
        waitUntil("the style is off") { query { userContent() }.any { it.name == "Blue pages" && !it.enabled } }
        repeat(2) {
            val left = query { userContent() }.size
            compose.onAllNodes(hasContentDescription(string(R.string.delete)))[0].performClick()
            waitUntil("one less") { query { userContent() }.size == left - 1 }
        }
        pressBack()
        pressBack()
        waitForColor(Color.GREEN)
        waitForPage("green")
    }

    // --- Saved pages ---

    @Test
    fun savedPagesOpenWithoutTheSite() {
        visit("/styled", "styled")
        waitForColor(Color.GREEN)
        menu(R.string.save_page)
        waitUntil("the page is saved") { query { savedPages() }.size == 1 }
        site.close()
        menu(R.string.saved_pages)
        waitUntil("it is listed") { isShown("styled") }
        screenshot("saved")
        click("styled")
        waitUntil("the copy is shown") { tab?.offline == true && tab?.title == "styled" }
        waitForColor(Color.GREEN)
        menu(R.string.saved_pages)
        button(R.string.delete).performClick()
        waitUntil("it is gone") { query { savedPages() }.isEmpty() }
        assertEquals(0, File(compose.activity.filesDir, "browser/saved").list().orEmpty().size)
        pressBack()
    }

    // --- Diagnostics ---

    @Test
    fun internalPagesOpenByAddress() {
        visit("/tall", "tall")
        drag(fromY = 0.8f, toY = 0.2f)
        drag(fromY = 0.8f, toY = 0.2f)
        open("about:perf")
        waitUntil("the figures are shown") { isTagShown(FRAME_HISTOGRAM) }
        screenshot("perf")
        pressBack()

        open("about:adblock")
        waitUntil("the lists are shown") { isShown(string(R.string.filter_lists)) }
        screenshot("adblock")
        find(R.string.update_filters)
        waitUntil("the lists are new") { isTextShown(string(R.string.filters_updated)) }
        assertTrue("from the internet", query { adblockInfo() }.lists.any { it.updatedAtMillis != null })
        pressBack()

        open("about:version")
        waitUntil("Servo's version is shown") { isShown("0.9.0") }
        screenshot("version")
        for (label in listOf(R.string.performance, R.string.adblock, R.string.inspector, R.string.crash_reports)) {
            find(label)
            waitUntil("${string(label)} opened") { !isShown(string(R.string.version_servo)) && isShown(string(label)) }
            pressBack()
            waitUntil("the versions are back") { isShown(string(R.string.version_servo)) }
        }
        pressBack()

        open("about:settings")
        waitUntil("the settings are shown") { isShown(string(R.string.appearance)) }
        pressBack()
        assertEquals("the page is still there", "tall", tab?.title)
    }

    @Test
    fun theInspectorSeesRequestsAndMessages() {
        open("about:inspector")
        click(R.string.developer_tools)
        waitUntil("it is on") { engine.settings.value?.developerTools == true }
        pressBack()
        visit("/log", "log")
        open("about:inspector")
        waitUntil("the page is listed") { isTextShown("/log") && isTextShown(string(R.string.outcome_blocked)) }
        screenshot("network")
        assertTrue(query { requestLog(50u) }.any { it.outcome == RequestOutcome.BLOCKED })
        click(R.string.console)
        waitUntil("the message is listed") { isTextShown("Hello inspector") }
        screenshot("console")
        button(R.string.clear_logs).performClick()
        waitUntil("both are empty") { isShown(string(R.string.no_console)) && query { requestLog(50u) }.isEmpty() }
        pressBack()

        query { updateSettings(settings().copy(diagnosticServer = true)) }
        val address = checkNotNull(query { diagnosticsAddress() })
        val report = read(URL(address))
        assertTrue(report, report.contains("\"servo\":\"0.9.0\""))
        query { updateSettings(settings().copy(developerTools = false, diagnosticServer = false)) }
        assertEquals(null, query { diagnosticsAddress() })
    }

    @Test
    fun crashesAreOfferedOnceAndHoldNoAddresses() {
        val directory = File(compose.activity.filesDir, "browser").path
        recordCrash(directory, "android", "Cannot open https://secret.example/me", "at dev.rustbrowser.Main")
        compose.activityRule.scenario.recreate()
        waitUntil("the user is asked") { isShown(string(R.string.crashed_before)) }
        screenshot("crash")
        click(R.string.view_report)
        waitUntil("the report is shown") { isTextShown("Cannot open") }
        assertFalse(isTextShown("secret.example"))
        screenshot("crash-report")
        assertEquals(1, countChoosers { button(R.string.share).performClick() })
        button(R.string.delete_all).performClick()
        waitUntil("it is gone") { isShown(string(R.string.no_crash_reports)) }
        pressBack()
        compose.activityRule.scenario.recreate()
        waitUntil("the app is back") { isTagShown(TABS_BUTTON) }
        assertFalse(isShown(string(R.string.crashed_before)))
    }

    /** Over a plain socket, because Android forbids the app's own code requests without TLS. */
    private fun read(url: URL): String = Socket(url.host, url.port).use { socket ->
        socket.getOutputStream().write("GET ${url.path} HTTP/1.1\r\nHost: ${url.authority}\r\nConnection: close\r\n\r\n".toByteArray())
        socket.getInputStream().bufferedReader().readText()
    }

    private fun isTextShown(part: String) =
        compose.onAllNodes(hasText(part, substring = true)).fetchSemanticsNodes().isNotEmpty()
}
