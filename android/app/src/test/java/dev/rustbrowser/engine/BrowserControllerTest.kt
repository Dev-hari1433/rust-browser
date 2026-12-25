package dev.rustbrowser.engine

import android.content.Context
import android.view.View
import dev.rustbrowser.ffi.AppFacts
import dev.rustbrowser.ffi.BackAction
import dev.rustbrowser.ffi.BrowserInterface
import dev.rustbrowser.ffi.CrashReport
import dev.rustbrowser.ffi.EngineEvent
import dev.rustbrowser.ffi.InternalException
import dev.rustbrowser.ffi.LoadError
import dev.rustbrowser.ffi.NetworkState
import dev.rustbrowser.ffi.PageView
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** How faults are contained. The fakes say nothing about whether pages load. */
@OptIn(ExperimentalCoroutinesApi::class)
class BrowserControllerTest {
    private class FakeEngine : EnginePort {
        val calls = mutableListOf<String>()
        var fault: RuntimeException? = null

        private fun call(name: String) {
            fault?.let { throw it }
            calls += name
        }

        override fun load(url: String) = call("load $url")
        override fun stop() = call("stop")
        override fun goBack() = call("back")
        override fun reset() = call("reset")
        override fun exitFullScreen() = call("exit full screen")
        override fun setVisible(visible: Boolean) = call("visible $visible")
        override fun createView(context: Context): View = throw UnsupportedOperationException()
        override fun releaseView(view: View) = Unit
    }

    private class FakeCore : BrowserInterface {
        var panics = false
        var ticks = 0
        var backAction = BackAction.HOME
        var view = page(home = true)

        private fun <T> answer(value: T): T = if (panics) throw InternalException("a panic") else value

        override fun open(text: String, now: ULong): String {
            answer(Unit)
            view = page(loading = true)
            return "https://$text/"
        }
        override fun retry(now: ULong): String? = answer("https://again/")
        override fun stop() = answer(Unit)
        override fun back(): BackAction = answer(backAction)
        override fun goHome() = answer(Unit)
        override fun handle(event: EngineEvent, now: ULong): PageView {
            if (event == EngineEvent.Tick) ticks++
            return answer(view)
        }
        override fun view(now: ULong): PageView = answer(view)
        override fun setNetwork(network: NetworkState) = answer(Unit)
        override fun errorReport(app: AppFacts, now: ULong): String = answer("report")
        override fun crashReports(): List<CrashReport> = answer(emptyList())
        override fun clearCrashReports() = answer(Unit)
    }

    private val engine = FakeEngine()
    private val core = FakeCore()
    private lateinit var events: EngineListener

    private fun TestScope.browser(
        startCore: () -> BrowserInterface = { core },
        startEngine: (EngineListener) -> EnginePort = { listener -> events = listener; engine },
    ): BrowserController {
        val dispatcher = UnconfinedTestDispatcher(testScheduler)
        return BrowserController(
            CoroutineScope(backgroundScope.coroutineContext + dispatcher), startCore, startEngine, { 0 }, dispatcher,
        )
    }

    @Test
    fun aRustPanicDoesNotEndTheApp() = runTest {
        val browser = browser()
        core.panics = true
        browser.open("a")
        browser.reload()
        browser.stop()
        browser.goHome()
        events.onEvent(EngineEvent.Painted)
        assertEquals("", browser.errorReport(facts()))
        assertEquals(emptyList<CrashReport>(), browser.crashReports())
        assertFalse("without an answer, Back leaves the app", browser.back())
        assertNull("the browser goes on", browser.failure.value)

        core.panics = false
        browser.open("b")
        assertEquals("load https://b/", engine.calls.last())
    }

    @Test
    fun anExceptionInTheEngineDoesNotEndTheApp() = runTest {
        val browser = browser()
        engine.fault = IllegalStateException("closed")
        browser.open("a")
        browser.back()
        browser.setVisible(true)
        assertNull(browser.failure.value)
    }

    @Test
    fun backFromAnErrorLoadsThePageBeforeAfresh() = runTest {
        val browser = browser()
        core.backAction = BackAction.DISMISSED
        assertTrue(browser.back())
        assertEquals("load https://again/", engine.calls.last())
    }

    @Test
    fun aBrowserThatCannotStartSaysSo() = runTest {
        val noLibrary = browser(startCore = { throw UnsatisfiedLinkError("no library") })
        assertEquals("no library", noLibrary.failure.value)
        noLibrary.open("a")
        assertFalse(noLibrary.back())

        val noEngine = browser(startEngine = { throw IllegalStateException("no engine") })
        assertEquals("no engine", noEngine.failure.value)
        assertNull(noEngine.ready.value)
    }

    @Test
    fun aLostEngineIsNotCalledAgain() = runTest {
        val browser = browser()
        events.onEngineLost("gone")
        assertEquals("gone", browser.failure.value)
        engine.calls.clear()
        browser.open("a")
        browser.setVisible(true)
        assertEquals(emptyList<String>(), engine.calls)
        assertEquals("a report is still possible", "report", browser.errorReport(facts()))
    }

    @Test
    fun timePassesOnlyWhileAPageLoads() = runTest {
        val browser = browser()
        browser.open("a")
        advanceTimeBy(1600)
        assertEquals(3, core.ticks)
        core.view = page()
        events.onEvent(EngineEvent.Ended(true))
        advanceTimeBy(5000)
        assertEquals(3, core.ticks)
    }

    @Test
    fun theEngineStopsWhenRustGivesUp() = runTest {
        val browser = browser()
        core.view = page(error = LoadError.TIMEOUT, stopEngine = true)
        events.onEvent(EngineEvent.Tick)
        assertEquals("stop", engine.calls.last())
        assertEquals(LoadError.TIMEOUT, browser.page.value.error)
    }

    @Test
    fun aPageThatAndroidEndedComesBackWithTheApp() = runTest {
        val browser = browser()
        core.view = page(error = LoadError.PAGE_KILLED)
        events.onEvent(EngineEvent.Killed)
        browser.setVisible(false)
        assertEquals("visible false", engine.calls.last())
        browser.setVisible(true)
        assertEquals("load https://again/", engine.calls.last())
    }

    @Test
    fun everyFileRequestIsAnsweredOnce() = runTest {
        val browser = browser()
        var answers = 0
        val first = FileRequest(emptyList(), false) { answers++ }
        events.onFilePicker(first)
        assertNotNull(browser.files.value)
        val second = FileRequest(emptyList(), false) { answers++ }
        events.onFilePicker(second)
        assertEquals("the page before must not wait forever", 1, answers)
        browser.answerFiles(first, emptyList())
        assertTrue(browser.files.value === second)
        browser.answerFiles(second, emptyList())
        assertEquals(2, answers)
        assertNull(browser.files.value)
    }

    private fun facts() = AppFacts("", "", "", "", "", "")

    private companion object {
        fun page(
            home: Boolean = false,
            loading: Boolean = false,
            error: LoadError? = null,
            stopEngine: Boolean = false,
        ) = PageView(
            home = home, url = "", host = "", title = null, loading = loading, progress = 0u, slow = false,
            error = error, httpError = null, secure = false, ticking = loading, stopEngine = stopEngine,
        )
    }
}
