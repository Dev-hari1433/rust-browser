package dev.rustbrowser

import android.app.Application
import dev.rustbrowser.device.Crashes
import dev.rustbrowser.device.NetworkMonitor
import dev.rustbrowser.engine.BrowserController
import dev.rustbrowser.engine.GeckoEngine
import dev.rustbrowser.ffi.Browser
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * Owns the browser, which has to outlive every activity.
 *
 * Android creates this object in every process of the app, and the engine has several.
 * So nothing starts before the activity asks for it.
 */
class BrowserApplication : Application() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val directory by lazy { File(filesDir, "browser") }

    val crashes by lazy { Crashes(this, directory) }

    val browser: BrowserController by lazy {
        crashes.watch()
        scope.launch(Dispatchers.IO) { crashes.collect() }
        BrowserController(
            scope = scope,
            startCore = { Browser(directory.path) },
            startEngine = { listener -> GeckoEngine(this, listener) },
        ).also { browser -> NetworkMonitor(this, browser::setNetwork).start() }
    }
}
