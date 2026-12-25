package dev.rustbrowser.engine

import android.content.Context
import android.net.Uri
import android.view.View
import androidx.annotation.MainThread
import dev.rustbrowser.ffi.EngineEvent

/**
 * What the app needs from a browser engine. Its implementation is the only place that
 * knows which engine that is. Everything happens on the main thread.
 */
@MainThread
interface EnginePort {
    /** Loads an address, whatever happened to the page before. */
    fun load(url: String)

    fun stop()

    fun goBack()

    /** Forgets the page and where it came from. */
    fun reset()

    fun exitFullScreen()

    /** Whether the user can see the app. Pages rest while they cannot. */
    fun setVisible(visible: Boolean)

    fun createView(context: Context): View

    fun releaseView(view: View)
}

@MainThread
interface EngineListener {
    fun onEvent(event: EngineEvent)

    fun onFullScreen(fullScreen: Boolean)

    fun onFilePicker(request: FileRequest)

    /** A page led to an address that only another app could open. */
    fun onForeignLink(scheme: String)

    /** The engine is gone and only comes back in a new process. */
    fun onEngineLost(reason: String)
}

/** A page wants files from the user. Has to be answered once, with no files to decline. */
class FileRequest(
    val mimeTypes: List<String>,
    val multiple: Boolean,
    private val onAnswer: (List<Uri>) -> Unit,
) {
    private var answered = false

    fun answer(files: List<Uri>) {
        if (answered) return
        answered = true
        onAnswer(files)
    }
}
