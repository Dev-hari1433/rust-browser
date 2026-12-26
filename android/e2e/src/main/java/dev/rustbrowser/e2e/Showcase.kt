package dev.rustbrowser.e2e

import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.uiautomator.By
import org.junit.Test
import org.junit.runner.RunWith
import java.util.regex.Pattern

/**
 * Takes the pictures of the README, with real sites. Not part of the release tests: start the
 * workflow "Android" with `tests` = Showcase and `print_screenshots`.
 */
@RunWith(AndroidJUnit4::class)
class Showcase : FeatureTest() {
    private fun visit(address: String, words: String) {
        app.type(address)
        app.waitUntil("$address shows \"$words\"", 90_000) { words in app.pageTexts() }
        app.find(By.desc("Reload"), 45_000)
        SystemClock.sleep(6_000)
    }

    private fun take(name: String) {
        SystemClock.sleep(2_000)
        app.screenshot("showcase-$name")
    }

    private fun addShortcut(name: String, address: String) {
        app.tap(By.res("add-shortcut"))
        app.fill(name)
        app.fill(address, 1)
        app.tap("Save")
        app.see(name)
    }

    @Test
    fun pictures() {
        visit("https://en.wikipedia.org/wiki/Lighthouse", "lighthouse")
        take("page")
        app.tap(By.desc("Menu"))
        app.see("New private tab")
        take("menu")
        app.back()
        app.menu("Reader mode")
        SystemClock.sleep(6_000)
        take("reader")

        app.menu("New tab")
        app.see(By.res("start-page"))
        visit("https://www.rust-lang.org/", "Rust")
        app.menu("New tab")
        app.see(By.res("start-page"))
        visit("https://developer.mozilla.org/en-US/docs/Web/HTML", "HTML")
        app.menu("New tab")
        app.see(By.res("start-page"))
        visit("https://www.w3schools.com/html/", "HTML")
        app.openShields()
        app.find(By.text("Blocked items"), 5_000)?.click()
        take("shields")
        app.back()

        app.tap(By.res("tabs-button"))
        app.see(By.text(Pattern.compile("Normal \\(\\d\\)")))
        take("tabs")
        app.back()

        app.openSettings()
        take("settings")
        app.back()
        app.menu("Home page")
        app.see(By.res("start-page"))
        addShortcut("Wikipedia", "https://en.wikipedia.org/")
        addShortcut("Rust", "https://www.rust-lang.org/")
        addShortcut("MDN", "https://developer.mozilla.org/")
        take("start")
    }
}
