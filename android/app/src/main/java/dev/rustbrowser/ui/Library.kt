package dev.rustbrowser.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.Browser
import dev.rustbrowser.ffi.BrowserException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** Something Rust stores, together with a way to change it that shows the result. */
@Stable
class Stored<T>(initial: T, private val engine: BrowserEngine, private val scope: CoroutineScope) {
    var value by mutableStateOf(initial)
        internal set
    internal var changes by mutableIntStateOf(0)

    /** Shows a message if it fails, unless [onFailure] does something better. */
    fun change(onFailure: (String) -> Unit = engine::showMessage, onDone: () -> Unit = {}, action: Browser.() -> Unit) {
        scope.launch {
            try {
                engine.query(action)
                onDone()
            } catch (error: BrowserException) {
                onFailure(error.message.orEmpty())
            }
            changes++
        }
    }
}

/** Loads something on a background thread, and again after every change. */
@Composable
fun <T> stored(engine: BrowserEngine, initial: T, load: Browser.() -> T): Stored<T> {
    val scope = rememberCoroutineScope()
    val stored = remember(engine) { Stored(initial, engine, scope) }
    LaunchedEffect(stored, stored.changes) { stored.value = engine.query(load) }
    return stored
}
