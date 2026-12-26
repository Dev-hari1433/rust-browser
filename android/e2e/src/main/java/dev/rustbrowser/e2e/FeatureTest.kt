package dev.rustbrowser.e2e

import android.os.SystemClock
import android.util.Log
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import org.junit.After
import org.junit.Before
import org.junit.Rule
import org.junit.rules.TestWatcher
import org.junit.runner.Description

/** A test that starts with a newly installed browser and a website on the device. */
abstract class FeatureTest {
    protected val app = App()
    protected val site = TestSite()

    /** What was on the screen when a test failed says more than the message. */
    @get:Rule
    val watcher = object : TestWatcher() {
        override fun failed(error: Throwable, description: Description) {
            runCatching { app.screenshot("failed-${description.testClass.simpleName}-${description.methodName}") }
            Log.e("E2E", "FAILED ${description.methodName}: ${error.message}\nPAGE ${app.pageTexts().take(600)}")
            Log.e("E2E", "REQUESTS ${site.requests.map { "${it.method} ${it.target}" }}")
            Log.e("E2E", "SIZES ${site.sizes}")
            for (line in runCatching { app.surfaces() }.getOrDefault("").lineSequence()) Log.e("E2E", "SURFACE $line")
            for (line in runCatching { app.log() }.getOrDefault("").lineSequence()) Log.e("E2E", "LOG $line")
        }

        override fun succeeded(description: Description) {
            Log.i("E2E", "PASSED ${description.testClass.simpleName}.${description.methodName}")
        }
    }

    @Before
    fun startApp() {
        app.device.setOrientationNatural()
        app.startFresh()
    }

    @After
    fun closeSite() = site.close()

    /** Opens a page of the test site and waits until its heading is in it. */
    protected fun open(path: String, heading: String) {
        app.type(site.url(path))
        app.seeInPage(heading)
        // Touches that come before it is drawn are lost.
        app.find(By.desc("Reload"), 10_000)
        SystemClock.sleep(500)
    }

    protected fun tabCount(count: Int) = app.see(By.desc("Show $count tabs"))

    protected fun asset(name: String): ByteArray =
        InstrumentationRegistry.getInstrumentation().context.assets.open(name).use { it.readBytes() }
}
