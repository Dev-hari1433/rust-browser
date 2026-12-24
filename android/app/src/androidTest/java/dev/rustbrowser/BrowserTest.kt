package dev.rustbrowser

import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Color
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.view.MotionEvent
import android.view.PixelCopy
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performTextReplacement
import androidx.lifecycle.Lifecycle
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import dev.rustbrowser.engine.BrowserSurfaceView
import dev.rustbrowser.ffi.LoadState
import dev.rustbrowser.ui.ADDRESS_BAR
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.math.abs
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith

/** Drives the real app, from the address bar down to the pixels Servo draws. */
@RunWith(AndroidJUnit4::class)
class BrowserTest {
    @get:Rule
    val compose = createAndroidComposeRule<MainActivity>()

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val engine get() = (compose.activity.application as BrowserApplication).engine
    private val tab get() = engine.state.value.activeTab

    private val site = TestSite(
        mapOf(
            "/red" to page("red", "background:#f00"),
            "/green" to page("green", "background:#0f0"),
            "/tall" to page(
                "tall",
                "margin:0",
                "<div style='height:100vh;background:#0f0'></div><div style='height:900vh;background:#00f'></div>",
            ),
            "/link" to page(
                "link",
                "margin:0",
                "<a href='/green' style='display:block;height:100vh;background:#ff0'></a>",
            ),
            "/form" to page(
                "form",
                "margin:0",
                "<input id=i style='width:100%;height:50vh' oninput=\"document.title='typed '+this.value\">",
            ),
            "/scripts" to page("scripts", "font-size:28px", SCRIPTS),
        ),
    )

    @After
    fun tearDown() = site.close()

    @Test
    fun opensAnAddressAndNavigates() {
        open(site.url("/red"))
        waitForPage("red")
        waitForColor(Color.RED)
        waitUntil("the keyboard is closed") {
            surface().height > compose.activity.window.decorView.height * 2 / 3
        }
        assertTrue("the toolbar is visible", colorAbovePage() != Color.BLACK)
        screenshot("red")

        open(site.url("/green"))
        waitForPage("green")
        waitForColor(Color.GREEN)
        button(R.string.forward).assertIsNotEnabled()

        button(R.string.back).assertIsEnabled().performClick()
        waitForPage("red")
        waitForColor(Color.RED)

        button(R.string.forward).assertIsEnabled().performClick()
        waitForPage("green")
        waitForColor(Color.GREEN)

        val before = site.hits("/green")
        button(R.string.reload).performClick()
        waitUntil("the page was requested again") { site.hits("/green") > before }
        waitForPage("green")
    }

    @Test
    fun touchesReachThePage() {
        open(site.url("/tall"))
        waitForPage("tall")
        waitForColor(Color.GREEN)
        drag(fromY = 0.8f, toY = 0.1f)
        drag(fromY = 0.8f, toY = 0.1f)
        waitForColor(Color.BLUE)

        open(site.url("/link"))
        waitForPage("link")
        waitForColor(Color.YELLOW)
        tap()
        waitForPage("green")
        waitForColor(Color.GREEN)
    }

    @Test
    fun theKeyboardTypesIntoThePage() {
        open(site.url("/form"))
        waitForPage("form")
        waitForColor(Color.WHITE)
        tap(y = 0.25f)
        waitUntil("the page asks for the keyboard") { surface().hasFocus() && surface().onCheckIsTextEditor() }
        // The same calls an on-screen keyboard makes while it corrects a word.
        instrumentation.runOnMainSync {
            val keyboard = checkNotNull(surface().onCreateInputConnection(EditorInfo()))
            keyboard.setComposingText("helo", 1)
            keyboard.setComposingText("hello", 1)
            keyboard.commitText("hello", 1)
            keyboard.commitText("!?", 1)
            keyboard.deleteSurroundingText(1, 0)
        }
        waitUntil("the field holds the text") { tab?.title == "typed hello!" }
    }

    @Test
    fun drawsTheWorldsScripts() {
        open(site.url("/scripts"))
        waitUntil("the page measured its text") { tab?.title.orEmpty().startsWith("missing:") }
        assertEquals("missing:", tab?.title)
        waitUntil("the emoji is on screen") {
            val pixels = capture() ?: return@waitUntil false
            (0 until pixels.width * pixels.height step 7).any {
                val color = pixels.getPixel(it % pixels.width, it / pixels.width)
                Color.red(color) > 200 && Color.green(color) > 150 && Color.blue(color) < 100
            }
        }
        screenshot("scripts")
    }

    @Test
    fun survivesTheBackground() {
        open(site.url("/red"))
        waitForPage("red")
        waitForColor(Color.RED)
        repeat(3) {
            compose.activityRule.scenario.moveToState(Lifecycle.State.CREATED)
            compose.activityRule.scenario.moveToState(Lifecycle.State.RESUMED)
        }
        waitForColor(Color.RED)
        compose.activityRule.scenario.recreate()
        waitForColor(Color.RED)
        open(site.url("/green"))
        waitForPage("green")
        waitForColor(Color.GREEN)
    }

    @Test
    fun opensLinksFromOtherAppsInANewTab() {
        open(site.url("/red"))
        waitForPage("red")
        val tabs = engine.state.value.tabCount
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(site.url("/green")), compose.activity, MainActivity::class.java)
        instrumentation.runOnMainSync { compose.activity.startActivity(intent) }
        waitForPage("green")
        assertEquals(tabs + 1u, engine.state.value.tabCount)
        // Going back from a tab without history returns to the page before it.
        instrumentation.runOnMainSync { compose.activity.onBackPressedDispatcher.onBackPressed() }
        waitForPage("red")
    }

    /** Needs the internet: covers DNS, TLS and a real page. */
    @Test
    fun loadsARealSiteOverHttps() {
        open("example.com")
        waitUntil("example.com loaded") {
            tab?.state == LoadState.COMPLETE && tab?.title == "Example Domain"
        }
        assertTrue("uses HTTPS: ${tab?.url}", tab?.url.orEmpty().startsWith("https://example.com"))
        SystemClock.sleep(1_000) // Only for the screenshot.
        screenshot("example")

        open("https://servo.org/")
        waitUntil("servo.org loaded") {
            tab?.state == LoadState.COMPLETE && tab?.url == "https://servo.org/"
        }
        SystemClock.sleep(3_000)
        screenshot("servo")
    }

    // --- Helpers ---

    private fun page(title: String, style: String, body: String = "") =
        "<!doctype html><meta name=viewport content='width=device-width'>" +
            "<title>$title</title><body style='$style'>$body"

    private fun button(label: Int) =
        compose.onNodeWithContentDescription(compose.activity.getString(label))

    private fun open(address: String) {
        compose.onNodeWithTag(ADDRESS_BAR).performClick()
        compose.onNodeWithTag(ADDRESS_BAR).performTextReplacement(address)
        compose.onNodeWithTag(ADDRESS_BAR).performImeAction()
    }

    private fun waitForPage(title: String) = waitUntil("page '$title' loaded") {
        tab?.title == title && tab?.state == LoadState.COMPLETE
    }

    private fun waitForColor(color: Int) = waitUntil("the page shows ${Integer.toHexString(color)}") {
        val pixels = capture() ?: return@waitUntil false
        isClose(pixels.getPixel(pixels.width / 2, pixels.height * 3 / 4), color)
    }

    private fun waitUntil(what: String, condition: () -> Boolean) {
        val deadline = SystemClock.elapsedRealtime() + TIMEOUT_MS
        while (!condition()) {
            if (SystemClock.elapsedRealtime() > deadline) {
                screenshot("failure")
                throw AssertionError("Timed out until $what; tab: $tab; failure: ${engine.failure.value}")
            }
            compose.waitForIdle()
            SystemClock.sleep(50)
        }
        compose.waitForIdle()
    }

    private fun isClose(a: Int, b: Int) =
        abs(Color.red(a) - Color.red(b)) < 8 &&
            abs(Color.green(a) - Color.green(b)) < 8 &&
            abs(Color.blue(a) - Color.blue(b)) < 8

    private fun surface(): BrowserSurfaceView {
        fun find(view: View): BrowserSurfaceView? = when (view) {
            is BrowserSurfaceView -> view
            is ViewGroup -> (0 until view.childCount).firstNotNullOfOrNull { find(view.getChildAt(it)) }
            else -> null
        }
        return checkNotNull(find(compose.activity.window.decorView)) { "There is no page view" }
    }

    /** What the compositor shows for the page, or null if there is no surface now. */
    private fun capture(): Bitmap? {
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
    private fun colorAbovePage(): Int {
        val location = IntArray(2).also(surface()::getLocationOnScreen)
        val screen = checkNotNull(instrumentation.uiAutomation.takeScreenshot())
        return screen.copy(Bitmap.Config.ARGB_8888, false).getPixel(location[0] + 2, location[1] - 2)
    }

    private fun tap(y: Float = 0.5f) = gesture(listOf(y, y), stepMs = 40)

    private fun drag(fromY: Float, toY: Float) =
        gesture(List(16) { fromY + (toY - fromY) * it / 15 }, stepMs = 16)

    /** Sends a finger through [ys], as fractions of the page's height. */
    private fun gesture(ys: List<Float>, stepMs: Long) {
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
    private fun screenshot(name: String) {
        val bitmap = instrumentation.uiAutomation.takeScreenshot() ?: return
        val directory = File(compose.activity.getExternalFilesDir(null), "screenshots").apply { mkdirs() }
        val file = File(directory, "$name.png")
        file.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        Log.i("BrowserTest", "Saved $file")
    }

    private companion object {
        const val TIMEOUT_MS = 60_000L

        /** Names the letters that are as wide as a character no font has: an empty box. */
        const val SCRIPTS = """
            <p>हिन्दी తెలుగు தமிழ் ಕನ್ನಡ മലയാളം বাংলা ગુજરાતી ਪੰਜਾਬੀ</p>
            <p>العربية עברית ไทย 中文 日本語 한국어 😀</p>
            <script>
            const width = text => {
              const span = document.body.appendChild(document.createElement('span'));
              span.textContent = text.repeat(20);
              const result = span.getBoundingClientRect().width;
              span.remove();
              return result;
            };
            const box = width('\u0378');
            const letters = [...'हతதಕമবગਪعעท中日한😀'];
            document.title = 'missing:' + letters.filter(letter => width(letter) === box).join('');
            </script>"""
    }
}
