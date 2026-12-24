package dev.rustbrowser

import android.app.Application
import android.system.Os
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import dev.rustbrowser.engine.BrowserEngine

/** Owns the engine, which has to outlive every activity. */
class BrowserApplication : Application() {
    lateinit var engine: BrowserEngine
        private set

    override fun onCreate() {
        super.onCreate()
        // Rust's default temporary directory is not writable for apps. This has to
        // happen before the native library starts any threads.
        Os.setenv("TMPDIR", cacheDir.path, true)

        engine = BrowserEngine(filesDir)
        ProcessLifecycleOwner.get().lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onStart(owner: LifecycleOwner) = engine.setVisible(true)

                override fun onStop(owner: LifecycleOwner) = engine.setVisible(false)
            },
        )
    }
}
