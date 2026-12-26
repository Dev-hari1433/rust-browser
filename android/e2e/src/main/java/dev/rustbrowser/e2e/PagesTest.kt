package dev.rustbrowser.e2e

import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Using websites: links, forms, windows, video and moving around. */
@RunWith(AndroidJUnit4::class)
class PagesTest : FeatureTest() {
    @Test
    fun linksAndHistory() {
        site.page("/one", "Page one", "#f00", "<h1>Page one</h1><a class=big href='/two'>To page two</a>")
        site.page("/two", "Page two", "#0f0", "<h1>Page two</h1><a class=big href='/three'>To page three</a>")
        site.page("/three", "Page three", "#00f")
        open("/one", "Page one")
        app.waitForColor(RED, y = 0.8f)
        app.tapInPage("To page two")
        app.seeInPage("Page two")
        app.waitForColor(GREEN, y = 0.8f)
        app.tapInPage("To page three")
        app.seeInPage("Page three")
        app.waitForColor(BLUE, y = 0.8f)

        app.back()
        app.seeInPage("Page two")
        app.back()
        app.seeInPage("Page one")
        app.menu("Forward")
        app.seeInPage("Page two")

        // Holding a button lists where the tab has been.
        app.openMenu()
        app.see(By.desc("Forward")).hold()
        app.see("Page three")
        app.screenshot("tab-history")
        app.tap("Page three")
        app.seeInPage("Page three")

        app.goHome()
        app.see(By.res("start-page"))
    }

    @Test
    fun formsAndTheKeyboard() {
        site.page(
            "/form", "Form", "#fff",
            """<h1>Form</h1><form method=post action='/sent'><input id=word name=word aria-label='Your word'>
               <button>Send it</button></form>
               <script>word.onfocus = () => say('focused')</script>""",
        )
        site.on("/sent") { Answer(site.html("Sent", "#0f0", "<h1>Got ${it.method} ${it.body}</h1>")) }
        // Android 14 hides most of the keyboard otherwise, because the emulator has a real one.
        app.shell("settings put secure show_ime_with_hard_keyboard 1")
        open("/form", "Form")
        app.tap(By.pkg(APP).clazz("android.widget.EditText"))
        site.waitForWords("focused")
        app.waitUntil("the keyboard is open") { "mInputShown=true" in app.shell("dumpsys input_method") }
        SystemClock.sleep(1_500)
        app.typeOnTheScreen("lighthouse")
        app.seeInPage("Got POST word=lighthouse")
        // Also where the keyboard was.
        app.waitForColor(GREEN, y = 0.75f)

        // Sending an order twice must not happen by accident.
        app.menu("Reload")
        app.see(By.textContains("send your entries once more"))
        app.tap("Cancel")
        // The page is as it was, not waiting for an answer that never comes.
        app.loaded()
        assertEquals(1, site.hits("/sent"))
        app.menu("Reload")
        app.see(By.textContains("send your entries once more"))
        app.tap("OK")
        app.waitUntil("it is sent again") { site.hits("/sent") == 2 }
    }

    /** Every letter has to find its place, however fast they come. */
    @Test
    fun aRealKeyboardTypesInOrder() {
        site.page(
            "/write", "Write", "#fff",
            """<h1>Write</h1><textarea id=text autocorrect=on autocapitalize=off aria-label='Your text' style='width:90%;height:120px'></textarea>
               <script>text.onfocus = () => say('focused'); text.oninput = () => say('has:' + text.value + ';')</script>""",
        )
        open("/write", "Write")
        app.tap(By.pkg(APP).clazz("android.widget.EditText"))
        site.waitForWords("focused")
        SystemClock.sleep(1_500)
        val words = "thequickbrownfoxjumpsoverthelazydogandrunsawayintothedarkforest"
        app.shell("input text $words")
        site.waitForWords("has:$words;")
        app.shell("input text ${words.reversed()}")
        site.waitForWords("has:$words${words.reversed()};")
    }

    @Test
    fun windowsOpenAndClose() {
        site.page(
            "/opener", "Opener", "#fff",
            """<h1>Opener</h1><a class=big href='/other' target=_blank>In a new tab</a>
               <button onclick="window.open('/child')">Open a window</button>
               <script>say('without a tap: ' + open('/pushy')); onmessage = e => say('heard ' + e.data)</script>""",
        )
        site.page("/other", "Other")
        site.page("/pushy", "Pushy")
        site.page(
            "/child", "Child", "#0f0",
            "<h1>Child</h1><script>opener.postMessage('hello', '*')</script><button onclick='window.close()'>Close me</button>",
        )
        open("/opener", "Opener")
        site.waitForWords("without a tap: null")
        app.tapInPage("In a new tab")
        app.seeInPage("Other")
        tabCount(2)
        // Back at the beginning of a tab that a page opened leads to that page.
        app.back()
        app.seeInPage("Opener")
        tabCount(1)

        app.tapInPage("Open a window")
        app.seeInPage("Child")
        site.waitForWords("heard hello")
        app.tapInPage("Close me")
        app.seeInPage("Opener")
        tabCount(1)
        assertEquals("the page may not open windows by itself", 0, site.hits("/pushy"))
    }

    /** What ads do once there was a tap, and what looks like it but is wanted. */
    @Test
    fun adsOpenNoWindowsAndAskNothing() {
        val elsewhere = "http://localhost:${site.port}"
        site.page(
            "/trap", "Trap", "#fff",
            """<h1>Trap</h1><p id=text style='padding:30px;background:#eee'>Only a text</p>
               <a class=big href='/next' onclick="fetch('/say?' + encodeURIComponent('link: ' + window.open('$elsewhere/ad')), { keepalive: true })">Next page</a>
               <button onclick="say('window: ' + !!window.open('$elsewhere/sign-in'))">Sign in</button>
               <p>Rust Browser self-check</p>
               <script>
                 text.onclick = () => say('text: ' + window.open('$elsewhere/ad'));
                 say('scripts: ' + window.rustBrowserSelfCheck);
                 setTimeout(() => { location = 'market://details?id=com.example.game'; say('asked') }, 500);
               </script>""",
        )
        site.page("/next", "Next")
        site.page("/ad", "Win a phone")
        site.page("/sign-in", "Sign in here")
        open("/trap", "Trap")
        site.waitForWords("scripts: true")
        site.waitForWords("asked")
        assertEquals("no question about another app", null, app.find(By.textContains("opens another app"), 4_000))
        app.waitUntil("a rule about texts hides one") { "Rust Browser self-check" !in app.pageTexts() }
        app.tapInPage("Only a text")
        site.waitForWords("text: null")
        app.tapInPage("Next page")
        app.seeInPage("Next")
        site.waitForWords("link: null")
        app.screenshot("no-ad-windows")
        tabCount(1)
        assertEquals("no ad was loaded", 0, site.hits("/ad"))
        site.forget()
        app.back()
        app.seeInPage("Sign in")
        // The page asks for the other app again, if it was loaded anew. Before the tap, that is an ad.
        runCatching { site.waitForWords("asked", 5_000) }
        assertEquals("no question after going back", null, app.find(By.textContains("opens another app"), 2_000))
        app.tapInPage("Sign in")
        app.seeInPage("Sign in here")
        tabCount(2)
    }

    @Test
    fun videoWithSoundAndFullScreen() {
        site.on("/film.mp4") { Answer(asset("film.mp4"), "video/mp4") }
        site.on("/film.webm") { Answer(asset("film.webm"), "video/webm") }
        site.page(
            "/video", "Video", "#fff",
            """<h1>Video</h1><video id=film loop playsinline style='width:100%;background:#000'>
                 <source src='/film.webm' type='video/webm'><source src='/film.mp4' type='video/mp4'></video>
               <button onclick="film.play().then(() => say('playing'), e => say('' + e))">Play it</button>
               <button onclick="film.requestFullscreen().catch(e => say('' + e))">Fill the screen</button>
               <script>
                 film.ontimeupdate = () => { if (film.currentTime > 3 && !film.told) { film.told = 1; say('three seconds, ' + film.videoWidth) } };
                 film.onerror = () => say('error ' + film.error?.message);
                 say('mp4: ' + film.canPlayType('video/mp4; codecs="avc1.42E01E, mp4a.40.2"'));
                 document.onfullscreenchange = () => say(document.fullscreenElement ? 'full' : 'normal');
               </script>""",
        )
        open("/video", "Video")
        site.waitForWords("mp4: probably")
        assertFalse("there is sound before", app.isPlayingSound())
        app.tapInPage("Play it")
        app.allowControls()
        site.waitForWords("playing")
        site.waitForWords("three seconds, 320")
        app.waitUntil("Android plays sound of the app") { app.isPlayingSound() }
        app.screenshot("video")

        app.tapInPage("Fill the screen")
        site.waitForWords("full")
        app.seeNoMore(App.address)
        SystemClock.sleep(1_500)
        app.screenshot("full-screen")
        app.closeFullScreenHint()
        app.back()
        site.waitForWords("normal")
        app.see(App.address)
    }

    @Test
    fun errorsOfTheSiteAreNamed() {
        site.on("/gone") { Answer(site.html("Gone", "#fff", "<h1>Not here any more</h1>"), "404 Not Found") }
        open("/gone", "Not here any more")
        app.see("127.0.0.1 answered with error 404")
        site.on("/empty") { Answer("", "503 Service Unavailable") }
        app.type(site.url("/empty"))
        app.see("The site has a problem")
        site.page("/empty", "Repaired")
        app.tap("Try again")
        app.seeInPage("Repaired")
    }

    @Test
    fun aPageCanAskToStay() {
        site.page(
            "/draft", "Draft", "#fff",
            """<h1>Draft</h1><button onclick="say('typed')">Write</button>
               <script>onbeforeunload = e => e.preventDefault()</script>""",
        )
        site.page("/next", "Next page")
        open("/draft", "Draft")
        app.tapInPage("Write")
        site.waitForWords("typed")
        app.type(site.url("/next"))
        app.see("Leave this page?")
        app.tap("Stay")
        app.seeInPage("Draft")
        app.loaded()
        app.see(By.desc(site.url("/draft")))
        assertEquals(0, site.hits("/next"))
        app.type(site.url("/next"))
        app.see("Leave this page?")
        app.tap("Leave")
        app.seeInPage("Next page")
    }

    @Test
    fun turningThePhoneAndLeavingKeepsThePage() {
        site.page(
            "/count", "Counter", "#fff",
            """<h1>Counter</h1><button onclick="say('taps: ' + ++taps)">Tap here</button>
               <script>taps = 0; onresize = () => say(innerWidth > innerHeight ? 'wide' : 'tall')</script>""",
        )
        open("/count", "Counter")
        app.tapInPage("Tap here")
        site.waitForWords("taps: 1")
        app.device.setOrientationLeft()
        site.waitForWords("wide")
        SystemClock.sleep(1_500)
        app.screenshot("landscape")
        app.tapInPage("Tap here")
        site.waitForWords("taps: 2")
        app.device.setOrientationNatural()

        app.device.pressHome()
        SystemClock.sleep(3_000)
        app.shell("am start -n $APP/.MainActivity")
        app.tapInPage("Tap here")
        site.waitForWords("taps: 3")
        assertEquals("never loaded again", 1, site.hits("/count"))
    }

    @Test
    fun otherAppsOpenLinks() {
        site.page("/from-outside", "From outside")
        site.page("/shared", "Shared")
        app.shell("am start -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -d ${site.url("/from-outside")} $APP")
        app.seeInPage("From outside")
        app.shell("am start -a android.intent.action.SEND -t text/plain --es android.intent.extra.TEXT ${site.url("/shared")} -n $APP/.MainActivity")
        app.seeInPage("Shared")
        assertTrue(site.hits("/from-outside") == 1)
    }

    /** Long pages scroll under a finger, and the page stays usable for screen readers. */
    @Test
    fun scrolling() {
        // The end is above the place of the bars, because Gecko keeps what is there from screen
        // readers, and so from this test. For people with one, the bars stay.
        site.page(
            "/long", "Long page", "linear-gradient(#f00 0 50%, #00f 50%)",
            "<h1>Long page</h1><div style='height:4000px'></div><a class=big href='/end'>The end</a><div style='height:200px'></div>",
        )
        site.page("/end", "Arrived")
        open("/long", "Long page")
        app.waitForColor(RED)
        app.waitUntil("the lower half is there") {
            app.swipeUp()
            app.isNear(app.color(), BLUE)
        }
        repeat(8) { app.swipeUp() }
        app.tapInPage("The end")
        app.seeInPage("Arrived")
    }

    /** The page gets the whole screen while someone reads, and everything is back with one pull. */
    @Test
    fun theBarsMakeRoom() {
        site.page(
            "/long", "Long page", "#0f0",
            """<h1>Long page</h1><div style='height:6000px'></div><h1>The end</h1>
               <script>say('loaded'); addEventListener('scroll', () => { if (scrollY > 100 && !window.told) { window.told = true; say('scrolled') } })</script>""",
        )
        open("/long", "Long page")
        val (bar, menu) = listOf(App.address, By.desc("Menu")).map { app.see(it).visibleBounds }
        app.swipeUp()
        site.waitForWords("scrolled")
        app.seeNoMore(App.address)
        app.seeNoMore(By.desc("Menu"))
        // The page is where they were, and nothing is left of them.
        val height = app.screenshot("bars-hidden").height.toFloat()
        app.waitForColor(GREEN, 0.5f, bar.exactCenterY() / height)
        app.waitForColor(GREEN, 0.5f, menu.exactCenterY() / height)
        app.swipeDown()
        assertEquals("the bar is where it was", bar.centerY(), app.see(App.address).visibleBounds.centerY())
        app.see(By.desc("Menu"))

        // Pulling down at the top loads the page again, and nowhere else.
        assertEquals(1, site.hits("/long"))
        repeat(3) { app.swipeDown() }
        app.waitUntil("the page is asked for again") { site.hits("/long") >= 2 }
        app.loaded()
        app.seeInPage("Long page")

        // Those who do not like it turn it off.
        app.openSettings()
        app.setting("Hide the bars while scrolling")
        app.leaveSettings()
        app.swipeUp()
        app.see(App.address, 3_000)
        app.see(By.desc("Menu"), 3_000)
        app.screenshot("bars-fixed")
    }

    companion object {
        const val RED = 0xffff0000.toInt()
        const val GREEN = 0xff00ff00.toInt()
        const val BLUE = 0xff0000ff.toInt()
        const val WHITE = 0xffffffff.toInt()
    }
}
