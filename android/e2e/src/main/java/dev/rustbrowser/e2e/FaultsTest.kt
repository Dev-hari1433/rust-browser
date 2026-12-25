package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import java.net.InetAddress
import java.net.ServerSocket
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Everything that goes wrong has to be visible, explained and survivable. */
@RunWith(AndroidJUnit4::class)
class FaultsTest : FeatureTest() {
    private fun assertShown(text: String, timeout: Long = 40_000) = assertShown(By.text(text), timeout)

    private fun assertShown(what: BySelector, timeout: Long = 40_000) {
        val found = app.find(what, timeout)
        if (found == null) app.screenshot("missing-${SystemClock.uptimeMillis()}")
        assertNotNull("Not on screen: $what\n${app.visibleTexts()}", found)
    }

    private fun assertExampleLoads() =
        assertEquals(Outcome.Loaded, app.load("example.com", Regex("Example Domain"), "example.com"))

    @Test
    fun aWrongNameIsExplainedAndCanBeCopied() {
        app.type("no-such-site.invalid")
        assertShown("This site cannot be found")
        assertShown("no-such-site.invalid")
        app.tap(By.textStartsWith("Technical details"))
        assertShown(By.textContains("LoadError: UnknownHost"))
        app.screenshot("error-page")
        app.tap(By.textStartsWith("Technical details"))
        app.tap("Copy error report")
        assertShown("Copied")
        app.waitForClipboardPreview()
        // What is on the clipboard can only be seen by pasting it.
        app.tap(App.address)
        SystemClock.sleep(500)
        app.paste()
        var pasted = ""
        app.waitUntil("the report is pasted") {
            pasted = app.find(By.res("address-bar").clazz("android.widget.EditText"), 1_000)?.text.orEmpty()
            "error report" in pasted
        }
        Log.i("E2E", "RESULT copied report:\n$pasted")
        for (part in listOf(
            "Host: no-such-site.invalid", "LoadError: UnknownHost", "Engine error: ERROR_UNKNOWN_HOST",
            "Engine details: NS_ERROR", "HTTP status: no answer", "TLS: not established", "Network: ",
            "APK SHA-256: ${apkHash()}",
        )) {
            assertTrue("$part is not in $pasted", part in pasted)
        }
    }

    private fun apkHash(): String {
        val path = app.shell("pm path $APP").trim().removePrefix("package:")
        return app.shell("sha256sum $path").substringBefore(' ')
    }

    @Test
    fun aBadCertificateIsRefused() {
        app.type("https://expired.badssl.com")
        assertShown("This connection is not safe")
        assertTrue("LoadError: BadCertificate" in app.report())
    }

    @Test
    fun aServerThatRefusesIsNamed() {
        val port = ServerSocket(0, 1, InetAddress.getByName("127.0.0.1")).use { it.localPort }
        app.type("127.0.0.1:$port")
        assertShown("The site refuses the connection")
    }

    @Test
    fun aSilentServerIsNoticedAfterFifteenSeconds() {
        // Android accepts the connection, and nobody ever answers.
        ServerSocket(0, 5, InetAddress.getByName("127.0.0.1")).use { server ->
            app.type("127.0.0.1:${server.localPort}")
            val begin = SystemClock.uptimeMillis()
            assertShown(By.res("progress"), 5_000)
            assertShown("Still waiting for 127.0.0.1")
            val waited = SystemClock.uptimeMillis() - begin
            assertTrue("It took $waited ms", waited in 12_000..20_000)
            app.screenshot("still-waiting")
            app.tap("Stop loading")
            assertShown("Stopped")
        }
        assertExampleLoads()
    }

    @Test
    fun backAndReloadWork() {
        assertExampleLoads()
        app.type("no-such-site.invalid")
        assertShown("This site cannot be found")
        app.tap(By.desc("Back"))
        val back = waitFor { "Example Domain" in app.pageTexts() }
        assertTrue("The page before is not back: ${app.pageTexts()} in ${app.visibleTexts()}", back)
        assertTrue("TLS: verified" in app.report())
        app.tap(By.desc("Reload"))
        assertTrue(waitFor { "HTTP status: 200" in app.report() })
        app.device.pressBack()
        assertShown(By.res("start-page"))
    }

    @Test
    fun aCrashedPageLeavesTheBrowserRunning() {
        assertExampleLoads()
        val pid = app.pid()
        app.type("about:crashcontent")
        app.closeCrashDialog(20_000)
        assertShown("This page stopped")
        app.screenshot("page-crashed")
        assertExampleLoads()
        assertEquals("the app itself went on", pid, app.pid())
    }

    @Test
    fun aRustPanicLeavesTheBrowserRunning() {
        assertExampleLoads()
        val pid = app.pid()
        app.type("about:crash-rust")
        assertShown(By.textContains("You can go on using it"))
        assertExampleLoads()
        assertEquals(pid, app.pid())
        app.openSettings()
        app.tapInList("Crash reports")
        assertShown(By.textContains("the user asked for a panic"))
    }

    @Test
    fun aLostEngineIsReplacedByRestarting() {
        assertExampleLoads()
        val pid = app.pid()
        app.type("about:crash-engine")
        assertShown("The browser stopped")
        // Leaving and coming back must not lead into a dead end either.
        app.device.pressHome()
        app.shell("am start -W -n $APP/.MainActivity")
        assertShown("The browser stopped")
        app.screenshot("browser-stopped")
        app.tap("Restart the browser")
        // The tabs are still there.
        assertTrue("The page is not back: ${app.visibleTexts()}", waitFor { "Example Domain" in app.pageTexts() })
        assertTrue(app.pid().isNotEmpty())
        assertNotEquals("a new process", pid, app.pid())
        assertExampleLoads()
    }

    private fun waitFor(condition: () -> Boolean): Boolean {
        val end = SystemClock.uptimeMillis() + 30_000
        while (SystemClock.uptimeMillis() < end) {
            if (condition()) return true
            SystemClock.sleep(500)
        }
        app.screenshot("timeout-${SystemClock.uptimeMillis()}")
        return false
    }
}
