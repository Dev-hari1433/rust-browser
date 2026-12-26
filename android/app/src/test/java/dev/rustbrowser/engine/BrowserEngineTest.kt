package dev.rustbrowser.engine

import android.content.Context
import android.content.Intent
import android.view.View
import dev.rustbrowser.device.Favicons
import dev.rustbrowser.ffi.AppFacts
import dev.rustbrowser.ffi.BrowserException
import dev.rustbrowser.ffi.BrowserInterface
import dev.rustbrowser.ffi.BrowserListener
import dev.rustbrowser.ffi.EngineCall
import dev.rustbrowser.ffi.InternalException
import dev.rustbrowser.ffi.Prompt
import dev.rustbrowser.ffi.PromptAnswer
import dev.rustbrowser.ffi.PromptKind
import java.io.File
import java.lang.reflect.InvocationHandler
import java.lang.reflect.Proxy
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** How faults are contained. The fakes say nothing about whether pages load. */
@OptIn(ExperimentalCoroutinesApi::class)
class BrowserEngineTest {
    private class FakeEngine : Engine {
        val calls = mutableListOf<String>()
        var fault: RuntimeException? = null

        override fun connect(core: BrowserInterface) {
            calls += "connect"
        }
        override fun execute(call: EngineCall) = Unit
        override fun createView(context: Context): View = throw UnsupportedOperationException()
        override fun releaseView(view: View) = Unit
        override fun control(command: MediaCommand) {
            calls += command.toString()
        }
        override fun preconnect(url: String) {
            calls += "preconnect $url"
        }
        override fun onIntent(intent: Intent) = false
        override fun exitFullScreen() {
            fault?.let { throw it }
            calls += "exit full screen"
        }
    }

    /** Notes what it is asked for. The interface has too many functions to write them all here. */
    private val calls = mutableListOf<String>()
    private var fault: Exception? = null
    private val anyCore = Proxy.newProxyInstance(
        javaClass.classLoader, arrayOf(BrowserInterface::class.java),
        InvocationHandler { _, method, arguments ->
            fault?.let { throw it }
            val name = method.name.substringBefore('-')
            calls += (listOf(name) + arguments.orEmpty()).joinToString(" ")
            when (name) {
                "errorReport" -> "report"
                "settings" -> SETTINGS
                else -> null
            }
        },
    ) as BrowserInterface

    private val core = object : BrowserInterface by anyCore {
        override fun addSearchEngine(name: String, template: String) = throw BrowserException.Invalid("not like this")
    }

    private val engine = FakeEngine()
    private lateinit var rust: BrowserListener
    private lateinit var host: EngineHost

    private fun TestScope.browser(
        startCore: () -> BrowserInterface = { core },
        startEngine: () -> Engine = { engine },
    ): BrowserEngine {
        val dispatcher = UnconfinedTestDispatcher(testScheduler)
        val scope = CoroutineScope(backgroundScope.coroutineContext + dispatcher)
        return BrowserEngine(
            scope,
            { listener, _ ->
                rust = listener
                startCore()
            },
            {
                host = it
                startEngine()
            },
            Favicons(File("none"), scope),
            dispatcher,
        )
    }

    private fun TestScope.messagesOf(browser: BrowserEngine): List<Message> {
        val messages = mutableListOf<Message>()
        backgroundScope.launch(UnconfinedTestDispatcher(testScheduler)) { browser.messages.collect { messages += it } }
        return messages
    }

    @Test
    fun aRustPanicDoesNotEndTheApp() = runTest {
        val browser = browser()
        val messages = messagesOf(browser)
        fault = InternalException("a panic")
        browser.send { open("a") }
        browser.change { clearHistory() }
        assertEquals("nothing", browser.ask("nothing") { diagnosticsAddress() })
        assertFalse(browser.attempt { updateFilters() })
        assertEquals(4, messages.size)
        assertTrue(messages.all { it is Message.Resource })
        assertNull("the browser goes on", browser.failure.value)

        fault = null
        browser.send { open("b") }
        assertEquals("open b", calls.last())
    }

    @Test
    fun whatRustRefusesIsShownInItsOwnWords() = runTest {
        val browser = browser()
        val messages = messagesOf(browser)
        browser.change { addSearchEngine("", "") }
        assertEquals(listOf(Message.Text("not like this")), messages)
        var problem = ""
        assertFalse(browser.attempt({ problem = it }) { addSearchEngine("", "") })
        assertEquals("not like this", problem)
        assertEquals("only where it belongs", 1, messages.size)
    }

    @Test
    fun anExceptionInTheEngineDoesNotEndTheApp() = runTest {
        val browser = browser()
        engine.fault = IllegalStateException("closed")
        host.onFullScreen(true)
        browser.exitFullScreen()
        assertFalse(browser.fullScreen.value)
        assertNull(browser.failure.value)
    }

    /** Otherwise all downloads of earlier days would be news with every start. */
    @Test
    fun noDownloadsIsNotTheSameAsNotKnown() = runTest {
        val browser = browser()
        assertNull(browser.knownDownloads.value)
        rust.onDownloadsChanged(emptyList())
        assertEquals(emptyList<Any>(), browser.knownDownloads.value)
    }

    @Test
    fun aBrowserThatCannotStartSaysSo() = runTest {
        val noLibrary = browser(startCore = { throw UnsatisfiedLinkError("no library") })
        assertEquals("no library", noLibrary.failure.value)
        noLibrary.send { open("a") }
        assertEquals("", noLibrary.errorReport(facts()))

        val noEngine = browser(startEngine = { throw IllegalStateException("no engine") })
        assertEquals("no engine", noEngine.failure.value)
        assertNull(noEngine.engine.value)
        assertEquals(emptyList<String>(), calls)
    }

    @Test
    fun aLostEngineIsReportedOnce() = runTest {
        val browser = browser()
        host.onEngineLost("gone")
        rust.onEngineFailed("also this")
        assertEquals("gone", browser.failure.value)
        assertEquals("a report is still possible", "report", browser.errorReport(facts()))
    }

    @Test
    fun promptsAreAnsweredOnceAndInOrder() = runTest {
        val browser = browser()
        val first = Prompt(1uL, "a.test", false, PromptKind.Alert("one"))
        val second = Prompt(2uL, "a.test", false, PromptKind.Alert("two"))
        rust.onPrompt(first)
        rust.onPrompt(second)
        browser.answer(first, PromptAnswer.Accept)
        assertEquals(listOf(second), browser.prompts.value)
        rust.onPromptDismissed(2uL)
        assertEquals(emptyList<Prompt>(), browser.prompts.value)
        assertEquals(1, calls.count { it.startsWith("answerPrompt") })
    }

    @Test
    fun everyPermissionRequestIsAnsweredOnce() = runTest {
        val browser = browser()
        val answers = mutableListOf<Boolean>()
        val request = PermissionRequest(listOf("camera")) { answers += it }
        host.onAndroidPermissions(request)
        assertEquals(listOf(request), browser.permissions.value)
        browser.answer(request, true)
        browser.answer(request, false)
        assertEquals(listOf(true), answers)
        assertEquals(emptyList<PermissionRequest>(), browser.permissions.value)
    }

    private fun facts() = AppFacts("", "", "", "", "", "")

    private companion object {
        val SETTINGS = dev.rustbrowser.ffi.Settings(
            homepage = "about:home", searchName = "", searchTemplate = "", searchSuggestions = false, httpsOnly = true,
            globalPrivacyControl = true, blockAds = true, blockAnnoyances = false, aggressiveBlocking = false,
            blockFingerprinting = true, dynamicColors = false, hideToolbar = true,
            showStatistics = true, backgroundPlayback = true,
            hideShorts = false, hidePromoted = true, hideMembersOnly = false, stripTracking = true,
            restoreSession = true, saveHistory = true, dohMode = dev.rustbrowser.ffi.DohMode.OFF, dohEndpoint = "",
            toolbarPosition = dev.rustbrowser.ffi.ToolbarPosition.TOP, theme = dev.rustbrowser.ffi.Theme.SYSTEM,
            forceDark = false, maxLiveTabs = 8u, developerTools = false, diagnosticServer = false,
            privateSearchName = null, httpsStrict = true, blockScripts = false,
            blockCookies = dev.rustbrowser.ffi.CookieBlocking.CROSS_SITE, forgetSites = false, disabledLists = emptyList(),
            customLists = emptyList(), blockPopups = true, openExternalApps = true, blockLocation = false, blockCamera = false,
            blockMicrophone = false, blockNotifications = false, privateScreenshotsBlocked = true, lockPrivateTabs = false,
            closeTabsOnExit = false, bottomToolbar = true, pinNavigation = false, homeButton = true,
            toolbarShortcut = dev.rustbrowser.ffi.ToolbarShortcut.OFF, menuOrder = emptyList(), menuHidden = emptyList(),
            wallpaper = "random", topSites = dev.rustbrowser.ffi.TopSites.FAVORITES, hiddenTopSites = emptyList(),
            freshStartMinutes = 0u, tabGroups = true, linksStayInGroup = true, archiveDays = 0u, offerUndo = true,
            tabsAsList = false, pictureInPicture = true, protectedMedia = true, defaultZoom = 100u, forceZoom = false,
            offerReader = true, pullToRefresh = true, downloadFolder = null, askWhereToSave = false, parallelDownloads = 3u,
        )
    }
}
