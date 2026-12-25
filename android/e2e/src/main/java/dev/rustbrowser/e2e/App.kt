package dev.rustbrowser.e2e

import android.graphics.Bitmap
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.KeyEvent
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import java.io.File

const val APP = "dev.rustbrowser"
private const val TAG = "E2E"

/** What came of loading a page. */
sealed interface Outcome {
    /** By the only definition that counts, see section 4 of PRODUCTION_PLAN.md. */
    data object Loaded : Outcome

    /** The site wants proof that a person is using it. That is no success. */
    data class RobotCheck(val sign: String) : Outcome

    data class Failed(val reason: String) : Outcome
}

/** The browser as someone holding the phone sees it. */
class App {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    val device: UiDevice = UiDevice.getInstance(instrumentation)

    fun start() {
        shell("am force-stop $APP")
        closeCrashDialog(0)
        shell("am start -W -n $APP/.MainActivity")
        check(find(address, 60_000) != null) { "The app does not show its address bar" }
    }

    /**
     * Old Android versions put a dialog of their own over the app when a page's process
     * crashes. It is about that process only.
     */
    fun closeCrashDialog(timeout: Long) {
        if (Build.VERSION.SDK_INT < 28 && find(By.text("Close app"), timeout) != null) tap("Close app")
    }

    fun shell(command: String): String = device.executeShellCommand(command)

    fun pid(): String = shell("pidof $APP").trim()

    fun find(what: BySelector, timeout: Long = 10_000): UiObject2? {
        val end = SystemClock.uptimeMillis() + timeout
        while (true) {
            try {
                return device.wait(Until.findObject(what), maxOf(0, end - SystemClock.uptimeMillis()))
            } catch (error: NullPointerException) {
                // Android 8 has a fault of its own when a page changes while it is being read.
                if (SystemClock.uptimeMillis() > end) throw error
                SystemClock.sleep(200)
            }
        }
    }

    fun tap(text: String) = tap(By.text(text))

    fun tap(what: BySelector) {
        val end = SystemClock.uptimeMillis() + 15_000
        while (true) {
            // Compose may replace the object between finding and tapping it.
            try {
                (find(what) ?: error("Not on screen: $what\n${visibleTexts()}")).click()
                return
            } catch (error: StaleObjectException) {
                if (SystemClock.uptimeMillis() > end) throw error
            }
        }
    }

    /** Types into the address bar and presses Go on the keyboard. */
    fun type(text: String) {
        tap(address)
        SystemClock.sleep(500)
        val field = checkNotNull(find(address)) { "The address bar is gone" }
        field.text = text
        SystemClock.sleep(300)
        device.pressKeyCode(KeyEvent.KEYCODE_ENTER)
    }

    fun visibleTexts(): String = try {
        device.findObjects(By.pkg(APP)).mapNotNull(::textOf).distinct().joinToString(" | ").take(2000)
    } catch (error: StaleObjectException) {
        "(changing)"
    }

    /**
     * Loads `typed` and judges the result by the app's own technical details, the text
     * that this site is known to show, and the picture on the screen. A page gets 75
     * seconds to meet all of it.
     */
    fun load(typed: String, expected: Regex, host: String): Outcome {
        val begin = SystemClock.uptimeMillis()
        type(typed)
        while (true) {
            while (SystemClock.uptimeMillis() - begin < PATIENCE) {
                if (expected.containsMatchIn(pageTexts()) || find(By.text("Copy error report"), 0) != null) break
                SystemClock.sleep(500)
            }
            // Let it finish drawing.
            SystemClock.sleep(3_000)
            val texts = pageTexts()
            val picture = screenshot("load-$host")
            val report = report()
            val outcome = judge(report, texts, picture, expected, host)
            val decided = outcome !is Outcome.Failed || "LoadError: none" !in report
            if (decided || SystemClock.uptimeMillis() - begin > PATIENCE) {
                Log.i(TAG, "$typed after ${SystemClock.uptimeMillis() - begin} ms\n$report\nTEXTS ${texts.take(600)}")
                return outcome
            }
            Log.i(TAG, "$typed is not there yet: $outcome")
        }
    }

    private fun judge(report: String, texts: String, picture: Bitmap, expected: Regex, host: String): Outcome {
        fun line(name: String) = report.lineSequence().firstOrNull { it.startsWith("$name: ") }?.substringAfter(": ")
        val sign = ROBOT_CHECK.find(texts)?.value
        return when {
            line("LoadError") != "none" -> Outcome.Failed("LoadError ${line("LoadError")}")
            sign != null -> Outcome.RobotCheck(sign)
            line("Host")?.contains(host) != true -> Outcome.Failed("The host is ${line("Host")}")
            line("State") !in listOf("shown", "loading") -> Outcome.Failed("The state is ${line("State")}")
            line("HTTP status") != "200" -> Outcome.Failed("The HTTP status is ${line("HTTP status")}")
            line("TLS") != "verified" && line("State") == "shown" -> Outcome.Failed("TLS is ${line("TLS")}")
            line("First paint") == "never" -> Outcome.Failed("Nothing was painted")
            !expected.containsMatchIn(texts) -> Outcome.Failed("Not on the page: $expected. Texts: ${texts.take(500)}")
            isMostlyEmpty(picture) -> Outcome.Failed("Most of the page is empty")
            else -> Outcome.Loaded
        }
    }

    /** The texts inside the page, as a screen reader gets them from the engine. */
    fun pageTexts(): String = try {
        // Setting this empties a cache, which otherwise misses changes behind an overlay.
        instrumentation.uiAutomation.run { serviceInfo = serviceInfo }
        val page = device.findObject(By.pkg(APP).clazz("android.webkit.WebView"))
        page?.let { root ->
            (listOf(root) + root.findObjects(By.pkg(APP)))
                .mapNotNull(::textOf)
                .joinToString("\n")
        }.orEmpty()
    } catch (error: StaleObjectException) {
        ""
    } catch (error: NullPointerException) {
        // The fault of Android 8, see `find`.
        ""
    }

    private fun textOf(node: UiObject2): String? = try {
        node.text?.ifEmpty { null } ?: node.contentDescription
    } catch (error: NullPointerException) {
        // UiAutomator asks twice, and the text can be gone the second time.
        null
    }

    /** Opens the technical details, reads them and closes them again. */
    fun report(): String {
        tap(By.desc("Menu"))
        tap("Technical details of this page")
        val end = SystemClock.uptimeMillis() + 15_000
        var text = ""
        while (SystemClock.uptimeMillis() < end && "Time:" !in text) {
            text = try {
                find(By.textContains("Rust Browser error report"))?.text.orEmpty()
            } catch (error: StaleObjectException) {
                ""
            }
        }
        tap("Close")
        check("Time:" in text) { "The technical details stay empty: $text" }
        return text
    }

    fun screenshot(name: String): Bitmap {
        val directory = checkNotNull(instrumentation.targetContext.getExternalFilesDir("screenshots"))
        // A busy emulator sometimes needs a second request.
        var shot = instrumentation.uiAutomation.takeScreenshot()
        if (shot == null) {
            SystemClock.sleep(2_000)
            shot = instrumentation.uiAutomation.takeScreenshot()
        }
        val picture = checkNotNull(shot) { "There is no screenshot" }
            .copy(Bitmap.Config.ARGB_8888, false)
        File(directory, "$name.png").outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return picture
    }

    /**
     * Looks at the middle of the screen, away from the bars of the app and of Android:
     * content has to reach into most of eight strips.
     */
    private fun isMostlyEmpty(picture: Bitmap): Boolean {
        val top = picture.height / 5
        val strip = picture.height * 7 / 10 / 8
        val filled = (0 until 8).count { number ->
            val colours = HashSet<Int>()
            for (y in top + number * strip until top + (number + 1) * strip step 5) {
                for (x in 0 until picture.width step 5) colours += picture.getPixel(x, y)
            }
            colours.size >= 8
        }
        return filled < 5
    }

    fun setAirplaneMode(on: Boolean) {
        if (Build.VERSION.SDK_INT >= 30) {
            shell("cmd connectivity airplane-mode ${if (on) "enable" else "disable"}")
        } else {
            // Only root may do this there, see release-test.sh.
            shell("settings put global airplane_mode_on ${if (on) 1 else 0}")
            shell("am broadcast -a android.intent.action.AIRPLANE_MODE --ez state $on")
        }
        val end = SystemClock.uptimeMillis() + 60_000
        while (SystemClock.uptimeMillis() < end) {
            val connected = "Active default network: none" !in shell("dumpsys connectivity")
            if (connected != on) {
                // Android needs a moment to tell the apps.
                SystemClock.sleep(3_000)
                return
            }
            SystemClock.sleep(1_000)
        }
        error(
            "Airplane mode does not change the connection:\n" +
                shell("dumpsys connectivity").lineSequence().take(25).joinToString("\n"),
        )
    }

    companion object {
        private const val PATIENCE = 75_000L

        val address: BySelector = By.res("address")

        val ROBOT_CHECK = Regex(
            "unusual traffic|not a robot|you're human|you’re human|are human|confirm you’re not a bot|" +
                "confirm you're not a bot|Captcha|select all squares|made by a human|Just a moment",
            RegexOption.IGNORE_CASE,
        )
    }
}
