package dev.rustbrowser.ui

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.text.format.DateUtils
import android.util.Log
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import dev.rustbrowser.BrowserApplication
import dev.rustbrowser.R
import dev.rustbrowser.device.PhoneFacts
import dev.rustbrowser.engine.BrowserController
import dev.rustbrowser.engine.Message
import dev.rustbrowser.ffi.CrashReport
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Copies the error report about the current page and says so. */
suspend fun copyErrorReport(context: Context, browser: BrowserController) =
    copy(context, browser, browser.errorReport(PhoneFacts.collect(context)))

fun copy(context: Context, browser: BrowserController, text: String) {
    if (text.isEmpty()) return
    try {
        context.getSystemService(ClipboardManager::class.java)
            .setPrimaryClip(ClipData.newPlainText("Rust Browser", text))
        browser.show(Message.Resource(R.string.copied))
    } catch (error: RuntimeException) {
        // Some phones protect the clipboard in ways of their own.
        Log.w("RustBrowser", "Could not copy", error)
        browser.show(Message.Resource(R.string.contained_fault))
    }
}

/** The error report as it is now. `key` says when to write it again. */
@Composable
fun ReportText(browser: BrowserController, key: Any?) {
    val context = LocalContext.current
    val report by produceState("", key) { value = browser.errorReport(PhoneFacts.collect(context)) }
    Mono(report, Modifier.testTag("report"))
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
fun DetailsDialog(browser: BrowserController, key: Any?, onClose: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.technical_details)) },
        text = {
            Column(Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState())) {
                ReportText(browser, key)
            }
        },
        confirmButton = {
            TextButton({ scope.launch { copyErrorReport(context, browser) } }) {
                Text(stringResource(R.string.copy_error_report))
            }
        },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.close)) } },
    )
}

@Composable
fun CrashReportsDialog(browser: BrowserController, onClose: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var reports by remember { mutableStateOf<List<CrashReport>?>(null) }
    LaunchedEffect(Unit) {
        // A page may have crashed since the start of the app.
        withContext(Dispatchers.IO) { (context.applicationContext as BrowserApplication).crashes.collect() }
        reports = browser.crashReports()
    }
    val texts = reports.orEmpty().map { textOf(context, it) }
    AlertDialog(
        onDismissRequest = onClose,
        title = { Text(stringResource(R.string.crash_reports)) },
        text = {
            Column(
                Modifier.heightIn(max = 420.dp).verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (reports?.isEmpty() == true) Text(stringResource(R.string.no_crash_reports))
                texts.forEach { Mono(it) }
            }
        },
        confirmButton = {
            if (texts.isNotEmpty()) {
                TextButton({ copy(context, browser, texts.joinToString("\n\n")) }) { Text(stringResource(R.string.copy_all)) }
                TextButton({
                    scope.launch {
                        browser.clearCrashReports()
                        reports = browser.crashReports()
                    }
                }) { Text(stringResource(R.string.delete_all)) }
            }
        },
        dismissButton = { TextButton(onClose) { Text(stringResource(R.string.close)) } },
    )
}

private fun textOf(context: Context, report: CrashReport): String {
    val time = DateUtils.formatDateTime(
        context, report.at, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_SHOW_YEAR,
    )
    return listOf("$time, ${report.source}, version ${report.version}", report.summary, report.details)
        .filter(String::isNotBlank).joinToString("\n")
}
