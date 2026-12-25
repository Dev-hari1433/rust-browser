package dev.rustbrowser

import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Looper
import android.os.SystemClock
import android.view.inputmethod.EditorInfo
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.performClick
import androidx.lifecycle.Lifecycle
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.rustbrowser.ffi.LoadState
import kotlin.concurrent.thread
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Drives the real app, from the address bar down to the pixels Servo draws. */
@RunWith(AndroidJUnit4::class)
class BrowserTest : AppTest() {
    override val site = TestSite(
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

    @Test
    fun opensAnAddressAndNavigates() {
        open(site.url("/red"))
        waitForPage("red")
        waitForColor(Color.RED)
        waitUntil("the keyboard is closed") {
            surface().height > compose.activity.window.decorView.height * 2 / 3
        }
        // The part that the keyboard covered has to be drawn, too.
        waitUntil("the page fills its place") { isClose(colorAtPageEnd(), Color.RED) }
        assertTrue("the toolbar is visible", colorAbovePage() != Color.BLACK)
        screenshot("red")

        open(site.url("/green"))
        waitForPage("green")
        waitForColor(Color.GREEN)
        waitUntil("there is a way back") { tab?.canGoBack == true }
        button(R.string.forward).assertIsNotEnabled()
        button(R.string.back).assertIsEnabled().performClick()
        waitForPage("red")
        waitForColor(Color.RED)

        waitUntil("there is a way forward") { tab?.canGoForward == true }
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
        val tabs = engine.state.value.tabs.size
        val intent = Intent(Intent.ACTION_VIEW, Uri.parse(site.url("/green")), compose.activity, MainActivity::class.java)
        instrumentation.runOnMainSync { compose.activity.startActivity(intent) }
        waitForPage("green")
        assertEquals(tabs + 1, engine.state.value.tabs.size)
        // Going back from a tab without history returns to the page before it.
        instrumentation.runOnMainSync { compose.activity.onBackPressedDispatcher.onBackPressed() }
        waitForPage("red")
    }

    /** Changing the screen from another thread can break it while it is being drawn. */
    @Test
    fun answersReachTheScreenOnTheMainThread() {
        val main = Looper.getMainLooper().thread
        runBlocking(Dispatchers.Unconfined) {
            engine.query { settings() }
            assertEquals(main, Thread.currentThread())
        }
        val receiver = CompletableDeferred<Thread>()
        val receiving = CoroutineScope(Dispatchers.Unconfined).launch {
            engine.messages.collect { receiver.complete(Thread.currentThread()) }
        }
        instrumentation.waitForIdleSync()
        thread { engine.showMessage("Hello from the background") }
        assertEquals(main, runBlocking { withTimeout(TIMEOUT_MS) { receiver.await() } })
        receiving.cancel()
    }

    /** Needs the internet: covers DNS, TLS and a real page. */
    @Test
    fun loadsARealSiteOverHttps() {
        open("example.com")
        waitUntil("example.com loaded") {
            tab?.state == LoadState.COMPLETE && tab?.title == "Example Domain"
        }
        assertTrue("uses HTTPS: ${tab?.url}", tab?.url.orEmpty().startsWith("https://example.com"))
        waitForText()
        screenshot("example")

        open("https://servo.org/")
        waitUntil("servo.org loaded") {
            tab?.state == LoadState.COMPLETE && tab?.url == "https://servo.org/"
        }
        SystemClock.sleep(3_000)
        screenshot("servo")
    }

    private companion object {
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
