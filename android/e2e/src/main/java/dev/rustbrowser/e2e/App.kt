package dev.rustbrowser.e2e

import android.graphics.Bitmap
import android.graphics.Rect
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.KeyEvent
import android.view.accessibility.AccessibilityNodeInfo
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.StaleObjectException
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import androidx.test.uiautomator.Until
import java.io.File
import java.util.regex.Pattern
import kotlin.concurrent.thread

const val APP = "dev.rustbrowser"
private const val TAG = "E2E"

/** What came of loading a page. */
sealed interface Outcome {
    /** By the only definition that counts, see section 4 of docs/PRODUCTION_PLAN.md. */
    data object Loaded : Outcome

    /** The site wants proof that a person is using it. That is no success. */
    data class RobotCheck(val sign: String) : Outcome

    data class Failed(val reason: String) : Outcome
}

/** The browser as someone holding the phone sees it. */
class App {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    val device: UiDevice = UiDevice.getInstance(instrumentation)

    /** The way `logcat` wants it. */
    private var startedAt = "0.000"

    /** As if it had just been installed. */
    fun startFresh() {
        shellInTime("pm clear $APP")
        start()
    }

    fun start() {
        startedAt = "${System.currentTimeMillis() / 1000}.000"
        for (attempt in 1..3) {
            shellInTime("am force-stop $APP")
            waitUntilEnded()
            closeCrashDialog(0)
            // Not `-W`: when Android forgets the start, that never comes back.
            shellInTime("am start -n $APP/.MainActivity")
            val end = SystemClock.uptimeMillis() + 20_000
            var created = false
            // Asked once in a row only: while a process gets its name, it has none for a moment.
            while (!created && SystemClock.uptimeMillis() < end) {
                SystemClock.sleep(300)
                created = pid().isNotEmpty()
            }
            if (created) break
            // Nothing of the browser has run yet, so this is no fault of it.
            Log.e(TAG, "STUCK Android has not created the process, attempt $attempt")
        }
        waitUntil("the address bar is there", 60_000) {
            // The test in which it happened has failed, or `release-test.sh` fails for it. This
            // one is about something else.
            find(By.text("The browser closed unexpectedly"), 0)?.let {
                Log.e(TAG, "CRASHED before this test")
                find(By.text("Not now"), 1_000)?.click()
            }
            find(address, 1_000) != null
        }
    }

    /**
     * Android 14 can lose the start of an app that was ended in the same moment: the news of
     * the end arrives before the start waits for it (`ProcessList.handleProcessStart`), and
     * the icon stays on the screen. Nobody is that fast by hand.
     */
    fun waitUntilEnded() {
        waitUntil("the old process is gone") { pid().isEmpty() }
        SystemClock.sleep(1_000)
    }

    /**
     * Old Android versions put a dialog of their own over the app when a page's process
     * crashes. It is about that process only.
     */
    fun closeCrashDialog(timeout: Long) {
        if (Build.VERSION.SDK_INT < 28 && find(By.text("Close app"), timeout) != null) tap("Close app")
    }

    /**
     * Messages go away after four seconds, which a slow emulator can need to look once. Android
     * has a setting for people who need more time.
     */
    fun withLongMessages(action: () -> Unit) {
        val setting = "secure accessibility_non_interactive_ui_timeout_ms"
        shell("settings put $setting 30000")
        try {
            action()
        } finally {
            shell("settings put $setting 0")
        }
    }

    /** There is no shell that knows what `*` means, so every file has to be named. */
    fun shell(command: String): String = device.executeShellCommand(command)

    /**
     * Android 14's emulator sometimes stood still for a quarter of an hour in one of these.
     * They can be given twice, and what Android was doing then goes to the log.
     */
    private fun shellInTime(command: String) {
        repeat(3) { attempt ->
            val begin = SystemClock.uptimeMillis()
            val worker = thread(isDaemon = true) { runCatching { shell(command) } }
            worker.join(60_000)
            if (!worker.isAlive) {
                val time = SystemClock.uptimeMillis() - begin
                if (time > 20_000) Log.i(TAG, "SLOW $command took $time ms")
                return
            }
            Log.e(TAG, "STUCK $command, attempt ${attempt + 1}")
            thread(isDaemon = true) {
                runCatching {
                    for (line in shell("ps -A -o PID,PPID,STAT,WCHAN,ARGS").lineSequence()) {
                        if ("pm " in line || "am " in line || "cmd " in line || APP in line) Log.e(TAG, "STUCK $line")
                    }
                }
            }.join(20_000)
        }
        error("Android does not answer to: $command")
    }

    fun pid(): String = shell("pidof $APP").trim()

    fun find(what: BySelector, timeout: Long = 10_000): UiObject2? {
        val end = SystemClock.uptimeMillis() + timeout
        while (true) {
            try {
                return device.wait(Until.findObject(what), maxOf(0, end - SystemClock.uptimeMillis()))
            } catch (error: NullPointerException) {
                // Android 8 has a fault of its own when a page changes while it is being read.
                if (SystemClock.uptimeMillis() > end + 5_000) throw error
                SystemClock.sleep(200)
            }
        }
    }

    fun see(text: String, timeout: Long = 40_000) = see(By.text(text), timeout)

    /** Fails if it does not come up in time. */
    fun see(what: BySelector, timeout: Long = 40_000): UiObject2 =
        find(what, timeout) ?: error("Not on screen: $what\nBut: ${visibleTexts()}")

    /** Fails if it stays. */
    fun seeNoMore(what: BySelector, timeout: Long = 20_000) =
        waitUntil("$what is gone", timeout) { find(what, 0) == null }

    fun waitUntil(what: String, timeout: Long = 40_000, condition: () -> Boolean) {
        val end = SystemClock.uptimeMillis() + timeout
        while (!condition()) {
            check(SystemClock.uptimeMillis() < end) { "Waited in vain until $what\nOn screen: ${visibleTexts()}" }
            SystemClock.sleep(300)
        }
    }

    /** Scrolls down in a list or sheet until it is there. */
    fun reach(what: BySelector): UiObject2 {
        find(what, 3_000)
        repeat(20) {
            val found = find(what, 0)
            // Not at the very edge, where a tap could miss it.
            if (found != null && middleOf(found) < device.displayHeight * 0.93) return found
            swipeUp()
        }
        error("Not in the list: $what\nBut: ${visibleTexts()}")
    }

    private fun middleOf(item: UiObject2): Int = try {
        item.visibleCenter.y
    } catch (error: StaleObjectException) {
        Int.MAX_VALUE
    }

    /** Pulls the page down, which also brings the bars back. */
    fun swipeDown() {
        val middle = device.displayWidth / 2
        device.swipe(middle, device.displayHeight * 35 / 100, middle, device.displayHeight * 7 / 10, 25)
        SystemClock.sleep(500)
    }

    fun swipeUp() {
        val middle = device.displayWidth / 2
        device.swipe(middle, device.displayHeight * 7 / 10, middle, device.displayHeight * 35 / 100, 25)
        SystemClock.sleep(500)
    }

    fun tapInList(text: String) {
        reach(By.text(text))
        tap(text)
    }

    /** Opens the menu and picks something in it, in its row of icons or below. */
    fun menu(item: String) {
        openMenu()
        if (item in STRIP) tap(By.desc(item)) else tapInList(item)
    }

    fun openMenu() {
        tap(By.desc("Menu"))
        // A busy phone can lose a touch, and people tap again.
        if (find(By.text("New private tab"), 15_000) == null) {
            Log.w(TAG, "LOST the touch of the menu")
            tap(By.desc("Menu"))
            see("New private tab")
        }
    }

    /** The page has everything, and nothing loads any more. */
    fun loaded(timeout: Long = 40_000) {
        see(address, timeout)
        seeNoMore(By.res("progress"), timeout)
    }

    fun goHome() = tap(By.desc("Home page"))

    fun openTabs() = tap(By.res("tabs-button"))

    /** Opens what the shield in the address bar is for, and turns its large switch. */
    fun turnShield() {
        openShields()
        tap(By.desc("Block ads and trackers on this site"))
    }

    fun openShields() {
        tap(By.res("shield-indicator"))
        see(By.desc("Block ads and trackers on this site"))
    }

    fun openSettings() {
        menu("Settings")
        see(SETTINGS_SEARCH)
    }

    /** Lets the search of the settings lead to where a setting is. */
    fun findSetting(name: String) {
        waitUntil("the settings can be searched") {
            find(SETTINGS_SEARCH, 1_000) != null || run {
                back()
                false
            }
        }
        fill(name)
        var opened = false
        waitUntil("\"$name\" is found") {
            try {
                // The field has the same text.
                val found = device.findObjects(By.text(name)).firstOrNull { it.className != "android.widget.EditText" }
                found?.click()
                opened = opened || found != null
            } catch (error: StaleObjectException) {
                Log.i(TAG, "The list of settings just changed")
            }
            opened && find(SETTINGS_SEARCH, 1_000) == null
        }
        SystemClock.sleep(500)
    }

    /** Finds a setting and taps it. */
    fun setting(name: String) {
        findSetting(name)
        tapInList(name)
    }

    /** Back to the page, from wherever in the settings. */
    fun leaveSettings() {
        // Written before the screen goes.
        SystemClock.sleep(1_000)
        waitUntil("the settings are closed") {
            find(address, 1_000) != null || run {
                back()
                false
            }
        }
    }

    fun back() {
        device.pressBack()
        SystemClock.sleep(500)
    }

    /** The one text field on screen that is `index`th from the top. */
    fun fill(text: String, index: Int = 0) {
        val fields = By.pkg(APP).clazz("android.widget.EditText")
        see(fields)
        var field: UiObject2? = null
        waitUntil("there are ${index + 1} text fields") {
            try {
                field = device.findObjects(fields).getOrNull(index)
                field?.text = text
                field != null
            } catch (error: StaleObjectException) {
                false
            }
        }
        SystemClock.sleep(300)
    }

    /** The color in the middle of the page, or somewhere else on the screen. */
    fun color(x: Float = 0.5f, y: Float = 0.6f): Int {
        val picture = takeScreenshot()
            .copy(Bitmap.Config.ARGB_8888, false)
        return picture.getPixel((picture.width * x).toInt(), (picture.height * y).toInt())
    }

    fun waitForColor(color: Int, x: Float = 0.5f, y: Float = 0.6f) {
        var last = 0
        waitUntil("the screen shows ${Integer.toHexString(color)}") {
            last = color(x, y)
            isNear(last, color)
        }
    }

    fun isNear(a: Int, b: Int) = listOf(0, 8, 16).all { Math.abs((a shr it and 0xff) - (b shr it and 0xff)) < 24 }

    /** The place of a text in the page. */
    private fun placeInPage(text: String): Rect? = try {
        instrumentation.uiAutomation.run { serviceInfo = serviceInfo }
        device.findObject(PAGE)?.findObjects(By.pkg(APP))
            ?.lastOrNull { textOf(it)?.trim() == text }
            ?.visibleBounds?.takeUnless { it.isEmpty }
    } catch (error: StaleObjectException) {
        null
    } catch (error: NullPointerException) {
        null
    }

    fun seeInPage(text: String): Rect {
        var place: Rect? = null
        waitUntil("the page shows \"$text\", not ${pageTexts().take(300)}") {
            place = placeInPage(text)
            place != null
        }
        return checkNotNull(place)
    }

    /** Touches it like a finger does. */
    fun tapInPage(text: String) {
        // The page may still move while it loads.
        seeInPage(text)
        SystemClock.sleep(700)
        val place = seeInPage(text)
        device.click(place.centerX(), place.centerY())
    }

    fun holdInPage(text: String) {
        seeInPage(text)
        SystemClock.sleep(700)
        val place = seeInPage(text)
        device.swipe(place.centerX(), place.centerY(), place.centerX(), place.centerY(), 500)
    }

    /** Answers Android's own question, if this version asks one. */
    fun allowInAndroid(timeout: Long = 20_000) = answerAndroid(ALLOW, timeout)

    /** Android 13 asks once whether notifications may be shown, such as the controls of what plays. A busy phone needs a while for that. */
    fun allowControls() {
        if (Build.VERSION.SDK_INT >= 33) allowInAndroid(30_000)
    }

    fun refuseInAndroid(timeout: Long = 20_000) = answerAndroid(REFUSE, timeout)

    private fun answerAndroid(answer: BySelector, timeout: Long) {
        if (find(answer, timeout) == null) return
        // It ignores touches while it opens.
        waitUntil("Android has its answer") {
            SystemClock.sleep(1_000)
            try {
                find(answer, 0)?.click()
            } catch (error: StaleObjectException) {
                Log.i(TAG, "The question just went away")
            }
            find(answer, 1_000) == null
        }
    }

    /** Android explains once how to leave the full screen, and Back is for that at first. */
    fun closeFullScreenHint() {
        SystemClock.sleep(2_000)
        waitUntil("the app is in front") {
            val hint = By.text(Pattern.compile("(?i)got it"))
            if (find(hint, 0) != null) tap(hint)
            shell("dumpsys window").lineSequence().any { "mCurrentFocus=" in it && "$APP.MainActivity" in it }
        }
    }

    /** The row moves with the keyboard and the suggestions, and a busy phone can lose a tap meanwhile. */
    fun pasteAndGo() {
        val button = By.text("Paste and go")
        tap(button)
        waitUntil("the copied address is opened") {
            device.wait(Until.gone(button), 5_000) || run {
                Log.i(TAG, "The tap on \"Paste and go\" was lost")
                tap(button)
                false
            }
        }
    }

    /** Pastes into the field with the cursor, like Ctrl+V on a keyboard. */
    fun paste() {
        device.pressKeyCode(KeyEvent.KEYCODE_V, KeyEvent.META_CTRL_ON)
    }

    /** What the app and the engine wrote to Android's log lately. */
    fun log(): String = shell("logcat -d -v time -T $startedAt *:I").lineSequence()
        .filter { line -> LOG_TAGS.any { it in line } && LOG_NOISE.none { it in line } }
        .toList().takeLast(80).joinToString("\n")

    /** What Android has on the screen for the app, and how large. */
    fun surfaces(): String = (shell("dumpsys SurfaceFlinger").lineSequence().filter { line ->
        ("SurfaceView[" in line || "displayFrame" in line || "crop=" in line) && line.length < 400
    }.take(90) + shell("dumpsys activity top").lineSequence().filter { "GeckoView" in it || "SurfaceView" in it })
        .joinToString("\n") { it.trim() }

    /** The app on top, by its package name. */
    fun appOnTop(): String = device.currentPackageName.orEmpty()

    fun isPlayingSound(): Boolean {
        val uid = Regex("userId=(\\d+)|uid:(\\d+)").find(shell("cmd package list packages -U $APP"))
            ?.groupValues?.drop(1)?.first(String::isNotEmpty) ?: error("The app has no user id")
        return shell("dumpsys audio").lineSequence().any { line ->
            // Android 8 words the rest of the line differently.
            "u/pid:$uid/" in line && "state:started" in line
        }
    }

    /** Whether Android would show and use the controls of what the app plays. */
    fun mediaState(): String? = shell("dumpsys media_session").lineSequence()
        .dropWhile { "package=$APP" !in it }.take(20)
        .firstNotNullOfOrNull { Regex("state=PlaybackState \\{state=(\\w+)").find(it)?.groupValues?.get(1) }

    fun tap(text: String) = tap(By.text(text))

    fun tap(what: BySelector) {
        val end = SystemClock.uptimeMillis() + 15_000
        while (true) {
            // Compose may replace the object between finding and tapping it.
            try {
                val found = find(what) ?: error("Not on screen: $what\n${visibleTexts()}")
                // While the keyboard comes or a sheet opens, it is somewhere else a moment later.
                val place = found.visibleBounds
                SystemClock.sleep(150)
                if (find(what, 0)?.visibleBounds != place && SystemClock.uptimeMillis() < end) continue
                found.click()
                return
            } catch (error: StaleObjectException) {
                if (SystemClock.uptimeMillis() > end) throw error
            }
        }
    }

    /** Types into the address bar and presses Go on the keyboard. */
    fun type(text: String) {
        waitUntil("the address is typed") {
            try {
                if (find(ADDRESS_FIELD, 0) == null) {
                    // A slow phone can lose a touch, or the page before asks for something.
                    refuseRequests()
                    find(address, 2_000)?.click()
                    find(ADDRESS_FIELD, 3_000)
                }
                find(ADDRESS_FIELD, 0)?.takeIf { textOf(it) != text }?.text = text
                find(ADDRESS_FIELD, 0)?.let(::textOf) == text
            } catch (error: StaleObjectException) {
                // Compose replaced the field meanwhile.
                false
            }
        }
        go()
        seeNoMore(ADDRESS_FIELD)
    }

    /** What the Go button of the keyboard does. The keyboard can keep a pressed Enter for itself. */
    private fun go() {
        if (Build.VERSION.SDK_INT < 30) {
            device.pressKeyCode(KeyEvent.KEYCODE_ENTER)
            return
        }
        waitUntil("the address bar has the cursor") {
            instrumentation.uiAutomation.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
                ?.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.id) == true
        }
    }

    /** Taps the keys of the keyboard on the screen, and the one that sends the form at the end. */
    fun typeOnTheScreen(word: String) {
        for (length in 1..word.length) {
            val letter = word[length - 1]
            tapKey(By.pkg(KEYBOARD).desc(Pattern.compile("(?i)$letter")), placeOf(letter))
            if (waitForWord(word.take(length), 4_000)) continue
            // A busy phone can lose a touch, and people tap again. Anything else is a fault.
            check(length == 1 || waitForWord(word.take(length - 1), 0)) {
                "The field does not show \"${word.take(length)}\"\nOn screen: ${visibleTexts()}"
            }
            Log.w(TAG, "LOST the touch of \"$letter\"")
            tapKey(By.pkg(KEYBOARD).desc(Pattern.compile("(?i)$letter")), placeOf(letter))
            check(waitForWord(word.take(length), 10_000)) {
                "The field does not show \"${word.take(length)}\"\nOn screen: ${visibleTexts()}"
            }
        }
        screenshot("keyboard")
        tapKey(By.res(Pattern.compile(".*:id/key_pos_ime_action")), 0.92f to 0.908f)
    }

    private fun waitForWord(word: String, timeout: Long): Boolean {
        val end = SystemClock.uptimeMillis() + timeout
        while (true) {
            val text = try {
                find(By.pkg(APP).clazz("android.widget.EditText"), 0)?.let(::textOf)
            } catch (error: StaleObjectException) {
                null
            }
            if (text.orEmpty().equals(word, ignoreCase = true)) return true
            if (SystemClock.uptimeMillis() > end) return false
            SystemClock.sleep(200)
        }
    }

    private fun tapKey(key: BySelector, place: Pair<Float, Float>) {
        val found = try {
            find(key, 0)?.visibleCenter
        } catch (error: StaleObjectException) {
            null
        }
        // The size with all bars, which `device.displayHeight` leaves out on old versions.
        val screen = takeScreenshot()
        val x = found?.x ?: (screen.width * place.first).toInt()
        val y = found?.y ?: (screen.height * place.second).toInt()
        Log.i(TAG, "Key at $x, $y, ${if (found == null) "by its usual place" else "found"}")
        device.click(x, y)
        SystemClock.sleep(150)
    }

    /** Where Google's keyboard has a letter on the screen of a Pixel 5, for versions that do not tell. */
    private fun placeOf(letter: Char): Pair<Float, Float> {
        val row = KEYS.indexOfFirst { letter in it }
        val inset = floatArrayOf(0.05f, 0.1f, 0.2f)[row]
        return inset + 0.1f * KEYS[row].indexOf(letter) to floatArrayOf(0.732f, 0.79f, 0.849f)[row]
    }

    /** Android shows what was copied over the address bar for a few seconds. */
    fun waitForClipboardPreview() {
        if (Build.VERSION.SDK_INT >= 33) SystemClock.sleep(8_000)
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
    fun load(typed: String, expected: Regex, host: String, picture: String = "load-$host"): Outcome {
        val begin = SystemClock.uptimeMillis()
        type(typed)
        while (true) {
            while (SystemClock.uptimeMillis() - begin < PATIENCE) {
                refuseRequests()
                if (expected.containsMatchIn(pageTexts()) || find(By.text("Copy error report"), 0) != null) break
                SystemClock.sleep(500)
            }
            // Let it finish drawing.
            SystemClock.sleep(3_000)
            refuseRequests()
            val texts = pageTexts()
            val shot = screenshot(picture)
            val report = report()
            val outcome = judge(report, texts, shot, expected, host)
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
        val page = device.findObject(PAGE)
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

    /** Some sites ask for the location while they load. */
    private fun refuseRequests() {
        if (find(By.textStartsWith("This site wants to use"), 0) != null) {
            find(By.text("Block"), 1_000)?.click()
        }
    }

    /** Opens the technical details, reads them and closes them again. */
    fun report(): String {
        // The question can come at any moment, and lies over the menu.
        waitUntil("the menu opens") {
            refuseRequests()
            try {
                find(By.desc("Menu"), 1_000)?.click()
            } catch (error: StaleObjectException) {
                Log.i(TAG, "The menu button was just replaced")
            }
            find(By.text("New private tab"), 5_000) != null
        }
        tapInList("Technical details of this page")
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
        // Until then, the dialog gets what is typed. Pages can have a "Close" as well.
        seeNoMore(By.textContains("Rust Browser error report"))
        SystemClock.sleep(500)
        check("Time:" in text) { "The technical details stay empty: $text" }
        return text
    }

    /** A busy emulator sometimes needs more than one request. */
    private fun takeScreenshot(): Bitmap {
        repeat(6) {
            instrumentation.uiAutomation.takeScreenshot()?.let { return it }
            SystemClock.sleep(2_000)
        }
        error("There is no screenshot")
    }

    fun screenshot(name: String): Bitmap {
        val directory = checkNotNull(instrumentation.targetContext.getExternalFilesDir("screenshots"))
        val picture = takeScreenshot()
            .copy(Bitmap.Config.ARGB_8888, false)
        File(directory, "$name.png").outputStream().use { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return picture
    }

    /**
     * Looks at the middle of the screen, away from the bars of the app and of Android:
     * content has to reach into most of eight strips.
     */
    fun isMostlyEmpty(picture: Bitmap): Boolean {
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
        private val ALLOW = By.res(Pattern.compile(".*:id/permission_allow.*button"))
        private val REFUSE = By.res(Pattern.compile(".*:id/permission_deny.*button"))

        private const val PATIENCE = 75_000L

        private val LOG_TAGS = listOf("Gecko", "RustBrowser", "AndroidRuntime", "JavaScript")
        private val LOG_NOISE = listOf("GeckoLibLoad", "No listener for", "avc:", "zerdatime", "Start proc", "preparing to run")

        private val ADDRESS_FIELD: BySelector = By.res("address-bar").clazz("android.widget.EditText")
        val address: BySelector = By.res("address-bar")
        private val SETTINGS_SEARCH: BySelector = By.res("settings-search")

        /** What the menu shows as icons, whose names only screen readers say. */
        private val STRIP = setOf(
            "Forward", "Add bookmark", "Edit bookmark", "Save page offline", "About this site", "Reload", "Stop loading",
        )
        private val PAGE: BySelector = By.pkg(APP).clazz("android.webkit.WebView")

        private const val KEYBOARD = "com.google.android.inputmethod.latin"
        private val KEYS = listOf("qwertyuiop", "asdfghjkl", "zxcvbnm")

        val ROBOT_CHECK = Regex(
            "unusual traffic|not a robot|you're human|you’re human|are human|confirm you’re not a bot|" +
                "confirm you're not a bot|Captcha|select all squares|made by a human|Just a moment",
            RegexOption.IGNORE_CASE,
        )
    }
}

/**
 * Holds a finger on it. `longClick` lifts it after 600 ms, and a phone that is just drawing for 200 ms
 * then sees finger down and up at once: a tap.
 */
fun UiObject2.hold() = click(1_500)
