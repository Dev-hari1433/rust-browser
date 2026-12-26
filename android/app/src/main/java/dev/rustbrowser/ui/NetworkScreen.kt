package dev.rustbrowser.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.device.PhoneFacts
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.CheckStage
import dev.rustbrowser.ffi.CheckStep
import dev.rustbrowser.ffi.TabInfo
import kotlinx.coroutines.launch

/** `about:net`: goes to a site step by step, and shows what the last page load reported. */
@Composable
fun NetworkScreen(engine: BrowserEngine, tab: TabInfo?, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var address by rememberSaveable { mutableStateOf(tab?.host.orEmpty().ifEmpty { "www.google.com" }) }
    var checked by remember { mutableStateOf("") }
    var steps by remember { mutableStateOf(emptyList<CheckStep>()) }
    var running by remember { mutableStateOf(false) }

    fun check() {
        if (running) return
        running = true
        steps = emptyList()
        checked = address.trim()
        scope.launch {
            engine.attempt { steps = checkConnection(checked) }
            running = false
        }
    }
    FullScreen(stringResource(R.string.network_check), onBack, actions = {
        ActionButton(Icons.Default.Share, R.string.share, {
            scope.launch {
                val report = engine.errorReport(PhoneFacts.collect(context))
                ExternalApps.share(context, asText(checked, steps) + report)
            }
        })
    }) {
        Column(Modifier.verticalScroll(rememberScrollState()).padding(screenEnd())) {
            Text(stringResource(R.string.network_check_details), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            Row(Modifier.padding(horizontal = 16.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
                OutlinedTextField(
                    address, { address = it }, Modifier.weight(1f).testTag(CHECK_FIELD),
                    label = { Text(stringResource(R.string.address)) },
                    singleLine = true,
                    keyboardOptions = ADDRESS_KEYBOARD.copy(imeAction = ImeAction.Go),
                    keyboardActions = KeyboardActions(onGo = { check() }),
                )
                Button(::check, enabled = !running && address.isNotBlank()) {
                    if (running) CircularProgressIndicator(Modifier.size(20.dp)) else Text(stringResource(R.string.check))
                }
            }
            steps.forEach { Step(it) }
            Section(R.string.last_load)
            Column(Modifier.fillMaxWidth().padding(16.dp)) { ReportText(engine, tab) }
        }
    }
}

@Composable
private fun Step(step: CheckStep) = ListItem(
    leadingContent = {
        if (step.ok) {
            Icon(Icons.Default.CheckCircle, stringResource(R.string.check_ok), tint = MaterialTheme.colorScheme.primary)
        } else {
            Icon(Icons.Default.Warning, stringResource(R.string.failed), tint = MaterialTheme.colorScheme.error)
        }
    },
    headlineContent = { Text(stringResource(step.stage.label)) },
    supportingContent = { Text(step.details) },
    trailingContent = { Text("${step.millis} ms") },
)

private val CheckStage.label
    get() = when (this) {
        CheckStage.DNS -> R.string.check_dns
        CheckStage.TCP -> R.string.check_tcp
        CheckStage.TLS -> R.string.check_tls
        CheckStage.HTTP -> R.string.check_http
    }

private fun asText(address: String, steps: List<CheckStep>): String {
    if (steps.isEmpty()) return ""
    val lines = steps.map { "${it.stage}: ${if (it.ok) "ok" else "failed"} after ${it.millis} ms, ${it.details}" }
    return "Rust Browser network check of $address\n" + lines.joinToString("\n") + "\n\n"
}
