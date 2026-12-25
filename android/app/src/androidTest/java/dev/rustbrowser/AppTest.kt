package dev.rustbrowser

import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.graphics.Color
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.util.Log
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.PixelCopy
import android.view.View
import android.view.ViewGroup
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import androidx.test.platform.app.InstrumentationRegistry
import dev.rustbrowser.engine.BrowserSurfaceView
import dev.rustbrowser.ffi.Browser
import dev.rustbrowser.ffi.LoadState
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ui.ADDRESS_BAR
import dev.rustbrowser.ui.MENU
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.abs
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.rules.TestName

/** What the tests of the whole app share. They use it the way a person does. */
abstract class AppTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    @get:Rule
    val testName = TestName()

    protected val instrumentation = InstrumentationRegistry.getInstrumentation()
    protected val engine get() = (compose.activity.application as BrowserApplication).engine
    protected val tab get() = engine.state.value.activeTab
    protected abstract val site: TestSite

    /** All tests run in one process, because the engine can only start once in each. */
    @Before
    fun startWithOneTab() {
        for (permission in listOf("POST_NOTIFICATIONS", "WRITE_EXTERNAL_STORAGE", "READ_EXTERNAL_STORAGE")) {
            shell("pm grant ${compose.activity.packageName} android.permission.$permission")
        }
        waitUntil("the engine runs") { engine.settings.value != null && tab != null }
        // The tests begin with a new installation, so the first one finds the defaults.
        val settings = defaults ?: checkNotNull(engine.settings.value).also { defaults = it }
        query { updateSettings(settings) }
        query { newTab(false) }
        waitUntil("there is a new tab") { tab?.url == null && tab?.private == false }
        val current = tab?.id
        engine.state.value.tabs.filter { it.id != current }.forEach { query { closeTabById(it.id) } }
        waitUntil("the other tabs are closed") { engine.state.value.tabs.size == 1 }
    }

    @After
    fun tearDown() = site.close()

    protected fun page(title: String, style: String, body: String = "") =
        "<!doctype html><meta name=viewport content='width=device-width'>" +
            "<title>$title</title><body style='$style'>$body"

    protected fun string(id: Int, vararg arguments: Any) = compose.activity.getString(id, *arguments)

    /**
     * The one thing on screen that matches, once there is one. The engine updates the
     * screen whenever it likes, so what a test wants to use may be about to appear.
     */
    protected fun node(matcher: SemanticsMatcher): SemanticsNodeInteraction {
        waitUntil("there is one node where ${matcher.description}") {
            compose.onAllNodes(matcher).fetchSemanticsNodes().size == 1
        }
        return compose.onNode(matcher)
    }

    protected fun button(label: Int) = node(hasContentDescription(string(label)))

    protected fun tagged(tag: String) = node(hasTestTag(tag))

    protected fun click(label: Int) = click(string(label))

    protected fun click(text: String) {
        node(hasText(text)).performClick()
        compose.waitForIdle()
    }

    protected fun isShown(text: String) = compose.onAllNodes(hasText(text)).fetchSemanticsNodes().size == 1

    protected fun isTagShown(tag: String) = compose.onAllNodes(hasTestTag(tag)).fetchSemanticsNodes().isNotEmpty()

    /** Opens the menu and chooses something in it. */
    protected fun menu(label: Int) {
        button(R.string.menu).performClick()
        node(hasText(string(label)) and hasAnyAncestor(hasTestTag(MENU))).performScrollTo().performClick()
        compose.waitForIdle()
    }

    /** For things that may be further down on the screen. */
    protected fun find(text: String) = node(hasText(text)).performScrollTo().performClick()

    protected fun find(label: Int) = find(string(label))

    protected fun showSettings() {
        menu(R.string.settings)
        waitUntil("the settings are shown") { isShown(string(R.string.appearance)) }
    }

    protected fun openPath(path: String) = open(site.url(path))

    protected fun visit(path: String, title: String) {
        openPath(path)
        waitForPage(title)
    }

    protected fun pressBack() {
        // The real key, because it also has to reach menus, which are windows of their own.
        instrumentation.sendKeyDownUpSync(KeyEvent.KEYCODE_BACK)
        compose.waitForIdle()
    }

    /** Messages cover what is at the lower edge for a few seconds. */
    protected fun waitForMessage(part: String) {
        fun isTold() = compose.onAllNodes(hasText(part, substring = true)).fetchSemanticsNodes().isNotEmpty()
        waitUntil("the user is told '$part'") { isTold() }
        waitUntil("the message is gone") {
            // The clock of the user interface hardly moves by itself in tests.
            compose.mainClock.advanceTimeBy(1_000)
            !isTold()
        }
    }

    protected fun cornerColor() = capture()?.getPixel(5, 5) ?: Color.BLACK

    protected fun press(millis: Long) = gesture(listOf(0.5f, 0.5f), stepMs = millis)

    /** Counts the requests to other apps while [action] runs, without leaving this one. */
    protected fun countChoosers(action: () -> Unit): Int {
        val monitor = instrumentation.addMonitor(IntentFilter(Intent.ACTION_CHOOSER), null, true)
        try {
            action()
            val deadline = SystemClock.elapsedRealtime() + 5_000
            while (monitor.hits == 0 && SystemClock.elapsedRealtime() < deadline) SystemClock.sleep(50)
            return monitor.hits
        } finally {
            instrumentation.removeMonitor(monitor)
        }
    }

    protected fun <T> query(block: Browser.() -> T): T = runBlocking { engine.query(block) }

    protected fun shell(command: String): String =
        ParcelFileDescriptor.AutoCloseInputStream(instrumentation.uiAutomation.executeShellCommand(command))
            .bufferedReader().use { it.readText() }

    protected fun open(address: String) {
        type(address)
        addressField().performImeAction()
    }

    /** Types into the address bar without going there. */
    protected fun type(address: String) {
        tagged(ADDRESS_BAR).performClick()
        addressField().performTextReplacement(address)
    }

    /** The address bar has the same tag whether it is being edited or not. */
    private fun addressField() = node(hasTestTag(ADDRESS_BAR) and hasSetTextAction())

    protected fun waitForPage(title: String) = waitUntil("page '$title' loaded") {
        tab?.title == title && tab?.state == LoadState.COMPLETE
    }

    protected fun waitForColor(color: Int) = waitUntil("the page shows ${Integer.toHexString(color)}") {
        val pixels = capture() ?: return@waitUntil false
        isClose(pixels.getPixel(pixels.width / 2, pixels.height * 3 / 4), color)
    }

    /** Waits until something dark is drawn, because a loaded page can still be blank. */
    protected fun waitForText() {
        val start = SystemClock.elapsedRealtime()
        waitUntil("the text is on screen") {
            val pixels = capture() ?: return@waitUntil false
            (0 until pixels.width * pixels.height step 5).any {
                val color = pixels.getPixel(it % pixels.width, it / pixels.width)
                Color.red(color) < 100 && Color.green(color) < 100
            }
        }
        Log.i("RustBrowser", "text of ${tab?.url} drawn after ${SystemClock.elapsedRealtime() - start} ms")
    }

    protected fun waitUntil(what: String, condition: () -> Boolean) {
        val deadline = SystemClock.elapsedRealtime() + TIMEOUT_MS
        while (!condition()) {
            if (SystemClock.elapsedRealtime() > deadline) {
                screenshot("failure-${testName.methodName}")
                throw AssertionError("Timed out until $what; tab: $tab; failure: ${engine.failure.value}")
            }
            compose.waitForIdle()
            SystemClock.sleep(50)
        }
        compose.waitForIdle()
    }

    protected fun isClose(a: Int, b: Int) =
        abs(Color.red(a) - Color.red(b)) < 8 &&
            abs(Color.green(a) - Color.green(b)) < 8 &&
            abs(Color.blue(a) - Color.blue(b)) < 8

    protected fun surface(): BrowserSurfaceView {
        fun find(view: View): BrowserSurfaceView? = when (view) {
            is BrowserSurfaceView -> view
            is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { find(view.getChildAt(it)) }
            else -> null
        }
        return checkNotNull(find(compose.activity.window.decorView)) { "There is no page view" }
    }

    /** What the compositor shows for the page, or null if there is no surface now. */
    protected fun capture(): Bitmap? {
        val view = surface()
        if (view.width == 0 || !view.holder.surface.isValid) return null
        val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
        val done = CountDownLatch(1)
        var result = PixelCopy.ERROR_UNKNOWN
        PixelCopy.request(view, bitmap, { result = it; done.countDown() }, Handler(Looper.getMainLooper()))
        done.await(5, TimeUnit.SECONDS)
        return bitmap.takeIf { result == PixelCopy.SUCCESS }
    }

    /** The colour of the toolbar's lower edge as it is on screen. */
    protected fun colorAbovePage() = colorOnScreen(takeScreen()) { -2 }

    /** The page may be smaller than its place, which [capture] would not notice. */
    protected fun colorAtPageEnd(screen: Bitmap = takeScreen()) = colorOnScreen(screen) { it.height - 3 }

    private fun takeScreen() = checkNotNull(instrumentation.uiAutomation.takeScreenshot())

    private fun colorOnScreen(screen: Bitmap, y: (View) -> Int): Int {
        val view = surface()
        val location = IntArray(2).also(view::getLocationOnScreen)
        val top = (location[1] + y(view)).coerceIn(0, screen.height - 1)
        return screen.copy(Bitmap.Config.ARGB_8888, false).getPixel(location[0] + 2, top)
    }

    protected fun tap(y: Float = 0.5f) = gesture(listOf(y, y), stepMs = 40)

    protected fun drag(fromY: Float, toY: Float) =
        gesture(List(16) { fromY + (toY - fromY) * it / 15 }, stepMs = 16)

    /** Sends a finger through [ys], as fractions of the page's height. */
    protected fun gesture(ys: List<Float>, stepMs: Long) {
        val view = surface()
        val origin = IntArray(2).also(view::getLocationOnScreen)
        val start = SystemClock.uptimeMillis()
        fun send(action: Int, y: Float) {
            val event = MotionEvent.obtain(
                start, SystemClock.uptimeMillis(), action,
                origin[0] + view.width / 2f, origin[1] + view.height * y, 0,
            )
            instrumentation.sendPointerSync(event)
            event.recycle()
            SystemClock.sleep(stepMs)
        }
        send(MotionEvent.ACTION_DOWN, ys.first())
        ys.drop(1).dropLast(1).forEach { send(MotionEvent.ACTION_MOVE, it) }
        send(MotionEvent.ACTION_UP, ys.last())
    }

    /** Saved where CI picks it up with adb. */
    protected fun screenshot(name: String) {
        var bitmap = instrumentation.uiAutomation.takeScreenshot() ?: return
        // Nothing in the app is as black as a place where nothing was drawn.
        if (!name.startsWith("failure-") && colorAtPageEnd(bitmap) == Color.BLACK) {
            val start = SystemClock.elapsedRealtime()
            waitUntil("the page fills its place") {
                bitmap = instrumentation.uiAutomation.takeScreenshot() ?: bitmap
                colorAtPageEnd(bitmap) != Color.BLACK
            }
            Log.w("RustBrowser", "$name: a part of the page was black for ${SystemClock.elapsedRealtime() - start} ms")
        }
        val directory = File(compose.activity.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val file = File(directory, "$name.png")
        file.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        Log.i("BrowserTest", "Saved $file")
    }

    protected companion object {
        private var defaults: Settings? = null
        const val TIMEOUT_MS = 60_000L
    }
}
