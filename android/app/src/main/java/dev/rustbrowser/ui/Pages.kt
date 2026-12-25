package dev.rustbrowser.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.ElevatedCard
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.RestartActivity
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.LoadError
import dev.rustbrowser.ffi.TabInfo

/** Covers the page that is not there and explains why. */
@Composable
fun ErrorPage(
    tab: TabInfo,
    error: LoadError,
    engine: BrowserEngine,
    onCopy: () -> Unit,
) = Surface(Modifier.fillMaxSize()) {
    var details by rememberSaveable { mutableStateOf(false) }
    val text = textOf(error)
    Column(
        Modifier.verticalScroll(rememberScrollState()).padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text(stringResource(text.title), style = MaterialTheme.typography.headlineSmall)
        if (tab.host.isNotEmpty()) Text(tab.host, style = MaterialTheme.typography.titleMedium)
        Text(stringResource(text.hint))
        if (tab.canGoInsecure) {
            OutlinedButton({ engine.send { goInsecure() } }, Modifier.fillMaxWidth()) {
                Text(stringResource(R.string.go_insecure))
            }
        }
        Button({ engine.send { reload() } }, Modifier.fillMaxWidth()) { Text(stringResource(R.string.try_again)) }
        OutlinedButton(onCopy, Modifier.fillMaxWidth()) { Text(stringResource(R.string.copy_error_report)) }
        TextButton({ details = !details }, Modifier.fillMaxWidth()) {
            Text(stringResource(R.string.technical_details) + if (details) "  ▴" else "  ▾")
        }
        if (details) ReportText(engine, tab)
    }
}

/** Shown above a page that has been blank for too long. The load goes on. */
@Composable
fun SlowNotice(tab: TabInfo, onStop: () -> Unit, onDetails: () -> Unit, modifier: Modifier) =
    ElevatedCard(modifier.fillMaxWidth().padding(16.dp)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text(stringResource(R.string.still_waiting, tab.host), style = MaterialTheme.typography.titleMedium)
            Text(stringResource(R.string.still_waiting_hint))
            Row(Modifier.align(Alignment.End)) {
                TextButton(onDetails) { Text(stringResource(R.string.details)) }
                TextButton(onStop) { Text(stringResource(R.string.stop)) }
            }
        }
    }

/** The site shows a page of its own, but calls it an error. */
@Composable
fun HttpNotice(tab: TabInfo, status: Int, onDetails: () -> Unit) =
    Surface(color = MaterialTheme.colorScheme.secondaryContainer) {
        Row(Modifier.fillMaxWidth().padding(start = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(R.string.site_answered_error, tab.host, status),
                Modifier.weight(1f),
                style = MaterialTheme.typography.bodyMedium,
            )
            TextButton(onDetails) { Text(stringResource(R.string.details)) }
        }
    }

/** The browser itself cannot go on in this process. */
@Composable
fun FailureScreen(reason: String, onCopy: () -> Unit) = Surface(Modifier.fillMaxSize()) {
    val context = LocalContext.current
    Column(
        Modifier.safeDrawingPadding().verticalScroll(rememberScrollState()).padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
    ) {
        Text(stringResource(R.string.browser_stopped), style = MaterialTheme.typography.headlineSmall)
        Text(stringResource(R.string.browser_stopped_hint))
        Text(reason, textAlign = TextAlign.Start, style = MaterialTheme.typography.bodySmall)
        Button({ RestartActivity.restart(context) }, Modifier.fillMaxWidth()) { Text(stringResource(R.string.restart)) }
        OutlinedButton(onCopy, Modifier.fillMaxWidth()) { Text(stringResource(R.string.copy_error_report)) }
    }
}
