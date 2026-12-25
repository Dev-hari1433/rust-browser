package dev.rustbrowser

import android.app.Application
import android.content.ComponentCallbacks2
import android.system.Os
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import dev.rustbrowser.device.Crashes
import dev.rustbrowser.device.DeviceServices
import dev.rustbrowser.device.Downloads
import dev.rustbrowser.device.Uploads
import dev.rustbrowser.engine.BrowserEngine
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

/** Owns the engine and what serves it, which have to outlive every activity. */
class BrowserApplication : Application() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    lateinit var engine: BrowserEngine
        private set
    lateinit var device: DeviceServices
        private set
    lateinit var downloads: Downloads
        private set
    lateinit var crashes: Crashes
        private set

    override fun onCreate() {
        super.onCreate()
        // Rust's default temporary directory is not writable for apps. This has to
        // happen before the native library starts any threads.
        Os.setenv("TMPDIR", cacheDir.path, true)

        val directory = File(filesDir, "browser")
        crashes = Crashes(this, directory).apply { watch() }
        engine = BrowserEngine(directory)
        device = DeviceServices(this, engine).apply { start(scope) }
        downloads = Downloads(this, engine, scope).apply { start() }
        scope.launch(Dispatchers.IO) { crashes.collect() }
        scope.launch(Dispatchers.IO) { Uploads.clear(this@BrowserApplication) }
        ProcessLifecycleOwner.get().lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onStart(owner: LifecycleOwner) = engine.send { setVisible(true) }

                override fun onStop(owner: LifecycleOwner) = engine.send { setVisible(false) }
            },
        )
    }

    @Suppress("DEPRECATION") // Android 14 and later only send two of these; older ones all.
    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        when (level) {
            // Only says that the app was left, not that memory is short.
            ComponentCallbacks2.TRIM_MEMORY_UI_HIDDEN -> Unit
            ComponentCallbacks2.TRIM_MEMORY_RUNNING_CRITICAL, ComponentCallbacks2.TRIM_MEMORY_COMPLETE ->
                engine.send { trimMemory(critical = true) }
            else -> engine.send { trimMemory(critical = false) }
        }
    }
}
