package dev.rustbrowser.ui

import android.app.Activity
import android.content.ActivityNotFoundException
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import dev.rustbrowser.R
import dev.rustbrowser.device.ScreenLock
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Message

/** Closes private tabs when the app is left, until the owner of the phone opens them again. */
@Stable
class PrivateLock(closed: () -> Boolean, val onAsk: () -> Unit) {
    private val isClosed = closed
    val closed get() = isClosed()
}

@Composable
fun rememberPrivateLock(engine: BrowserEngine, enabled: Boolean, hasPrivateTabs: Boolean): PrivateLock {
    var closed by rememberSaveable { mutableStateOf(false) }
    val closes by rememberUpdatedState(enabled && hasPrivateTabs)
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { if (closes) closed = true }
    // Those that are opened later are nobody's secret yet.
    LaunchedEffect(hasPrivateTabs, enabled) { if (!hasPrivateTabs || !enabled) closed = false }
    val activity = LocalActivity.current
    val title = stringResource(R.string.lock_private_tabs)
    val screen = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        if (result.resultCode == Activity.RESULT_OK) closed = false
    }
    return remember(activity, title, screen) {
        PrivateLock({ closed }) {
            // Without a lock on the phone, there is no way to tell who asks.
            if (activity != null && !ScreenLock.isSet(activity)) closed = false
            if (activity == null || !closed || ScreenLock.ask(activity, title) { closed = false }) return@PrivateLock
            val intent = ScreenLock.intent(activity, title)
            if (intent != null) try {
                screen.launch(intent)
            } catch (_: ActivityNotFoundException) {
                engine.show(Message.Resource(R.string.no_screen_lock))
            }
        }
    }
}

/** Stands in front of private tabs, and takes every touch. */
@Composable
fun LockedTabs(lock: PrivateLock, onLeave: () -> Unit) = PrivateColors(true) {
    val activity = LocalActivity.current
    BackHandler { activity?.moveTaskToBack(true) }
    Surface(Modifier.fillMaxSize().pointerInput(Unit) {}) {
        Column(
            Modifier.fillMaxSize().safeDrawingPadding().padding(32.dp), Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
            Alignment.CenterHorizontally,
        ) {
            Icon(painterResource(R.drawable.ic_lock), null, Modifier.size(56.dp), tint = MaterialTheme.colorScheme.primary)
            Text(stringResource(R.string.private_tabs_locked), Modifier.padding(bottom = 12.dp), style = MaterialTheme.typography.headlineSmall)
            Button(lock.onAsk) { Text(stringResource(R.string.unlock)) }
            TextButton(onLeave) { Text(stringResource(R.string.to_normal_tabs)) }
        }
    }
}
