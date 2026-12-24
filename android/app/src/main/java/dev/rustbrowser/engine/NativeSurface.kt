package dev.rustbrowser.engine

import android.view.Surface

/** The one call UniFFI cannot express, because it passes a Java object. */
internal object NativeSurface {
    init {
        System.loadLibrary("browser_ffi")
    }

    /**
     * Makes the engine draw into [surface]. It takes a reference of its own, so
     * [surface] may be destroyed at any time without waiting for the engine.
     */
    @JvmStatic
    external fun attach(token: Long, surface: Surface, width: Int, height: Int, density: Float): Boolean
}
