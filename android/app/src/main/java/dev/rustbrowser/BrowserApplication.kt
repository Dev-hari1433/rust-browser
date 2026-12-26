package dev.rustbrowser

import android.app.Application
import android.content.ComponentCallbacks2
import android.os.Build
import android.os.Process
import android.os.SystemClock
import dev.rustbrowser.device.Crashes
import dev.rustbrowser.device.Downloads
import dev.rustbrowser.device.Favicons
import dev.rustbrowser.device.MediaControls
import dev.rustbrowser.device.NetworkMonitor
import dev.rustbrowser.device.Uploads
import dev.rustbrowser.device.Wallpaper
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.GeckoEngine
import dev.rustbrowser.ffi.Browser
import dev.rustbrowser.ffi.BrowserOptions
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/**
 * Owns the browser and what serves it, which have to outlive every activity.
 *
 * Android creates this object in every process of the app, and the engine has several.
 * So nothing starts in those.
 */
class BrowserApplication : Application() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val directory by lazy { File(filesDir, "browser") }

    val crashes by lazy { Crashes(this, directory) }

    private val browser = lazy {
        crashes.watch()
        scope.launch(Dispatchers.IO) { crashes.collect() }
        scope.launch(Dispatchers.IO) { Uploads.clear(this@BrowserApplication) }
        BrowserEngine(
            scope = scope,
            startCore = { listener, engine -> Browser(options(), listener, engine) },
            startEngine = { host -> GeckoEngine(this, host) },
            icons = Favicons(File(cacheDir, "icons"), scope),
        ).also { engine -> NetworkMonitor(this) { network -> engine.send { setNetwork(network) } }.start() }
    }
    val engine: BrowserEngine by browser

    val downloads by lazy { Downloads(this, engine, scope).apply { start() } }

    /** Behind the start page. */
    val wallpaper by lazy { Wallpaper(this) }

    val media by lazy { MediaControls(this, engine, scope).apply { start() } }

    /**
     * The engine starts while Android still prepares the activity. Its threads load the libraries,
     * so this does not hold up the first picture.
     */
    override fun onCreate() {
        super.onCreate()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P && getProcessName() == packageName) engine
    }

    private fun options() = BrowserOptions(
        dataDir = directory.path,
        millisSinceLaunch = (SystemClock.elapsedRealtime() - Process.getStartElapsedRealtime()).toUInt(),
        engineVersion = "GeckoView ${BuildConfig.GECKOVIEW_VERSION}",
    )

    @Suppress("DEPRECATION") // Android 14 and later only send two of these; older ones all.
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        if (!browser.isInitialized()) return
        when (level) {
            // Only says that the app was left, not that memory is short.
            ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN -> Unit
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL, ComponentCallbacks2.TRIM_MEMORY_COMPLETE ->
                engine.send { trimMemory(critical = true) }
            else -> engine.send { trimMemory(critical = false) }
        }
    }
}
