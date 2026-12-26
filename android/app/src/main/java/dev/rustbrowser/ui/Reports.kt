package dev.rustbrowser.ui

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.Clipboard
import dev.rustbrowser.device.PhoneFacts
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Message
import kotlinx.coroutines.launch

/** Copies the error report about the current page and says so. */
suspend fun copyErrorReport(context: Context, engine: BrowserEngine) =
    copy(context, engine, engine.errorReport(PhoneFacts.collect(context)))

fun copy(context: Context, engine: BrowserEngine, text: String) {
    if (text.isEmpty()) return
    val copied = Clipboard.copy(context, text)
    engine.show(Message.Resource(if (copied) R.string.copied else R.string.contained_fault))
}

/** The error report as it is now. `key` says when to write it again. */
@Composable
fun ReportText(engine: BrowserEngine, key: Any?) {
    val context = LocalContext.current
    val report by produceState("", key) { value = engine.errorReport(PhoneFacts.collect(context)) }
    Mono(report, Modifier.testTag(REPORT))
}

@Composable
private fun Mono(text: String, modifier: Modifier = Modifier) {
    Surface(color = MaterialTheme.colorScheme.surfaceContainerHigh, shape = MaterialTheme.shapes.medium) {
        SelectionContainer {
            Text(
                text,
                modifier.fillMaxWidth().padding(12.dp),
                style = MaterialTheme.typography.bodySmall,
                fontFamily = FontFamily.Monospace,
            )
        }
    }
}

/** For any page, also one that seems fine: a page can be blank without an error. */
@Composable
fun DetailsDialog(engine: BrowserEngine, key: Any?, onClose: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.technical_details)) },
        text = {
            Column(Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState())) {
                ReportText(engine, key)
            }
        },
        confirmButton = {
            TextButton({ scope.launch { copyErrorReport(context, engine) } }) {
                Text(stringResource(R.string.copy_error_report))
            }
        },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.close)) } },
    )
}

/** Rust may be what failed, so this report has to do without it if necessary. */
suspend fun copyFailure(context: Context, engine: BrowserEngine, reason: String) {
    val facts = PhoneFacts.collect(context)
    val report = engine.errorReport(facts).ifEmpty { facts.toString() }
    copy(context, engine, "The browser stopped: $reason\n$report")
}
