package dev.rustbrowser.ui

import android.os.Debug
import android.text.format.DateUtils
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Share
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PrimaryTabRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.AdblockInfo
import dev.rustbrowser.ffi.Browser
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.ConsoleLevel
import dev.rustbrowser.ffi.ConsoleMessage
import dev.rustbrowser.ffi.CrashReport
import dev.rustbrowser.ffi.FrameTimes
import dev.rustbrowser.ffi.LoggedRequest
import dev.rustbrowser.ffi.Performance
import dev.rustbrowser.ffi.RequestOutcome
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.delay

/** Asks again every second while the screen is open. */
@Composable
private fun <T> live(engine: BrowserEngine, initial: T, key: Any? = null, load: Browser.() -> T) =
    produceState(initial, engine, key) {
        while (true) {
            value = engine.query(load)
            delay(1_000)
        }
    }

@Composable
private fun Figure(@StringRes label: Int, value: String) =
    ListItem(headlineContent = { Text(stringResource(label)) }, trailingContent = { Text(value) })

private fun millis(micros: UInt) = "%.1f ms".format(micros.toInt() / 1000f)

// --- about:perf ---

private class Figures(val performance: Performance, val frames: FrameTimes, val pssMegabytes: Long)

/** To judge speed and memory on a real phone. */
@Composable
fun PerformanceScreen(engine: BrowserEngine, state: BrowserState, onBack: () -> Unit) {
    val figures by live<Figures?>(engine, null) { Figures(performance(), frameTimes(), Debug.getPss() / 1024) }
    FullScreen(stringResource(R.string.performance), onBack) {
        val now = figures ?: return@FullScreen
        val performance = now.performance
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Figure(R.string.status_fps, "${now.frames.lastSecond}")
            Figure(R.string.status_startup, performance.startupMillis?.let { "$it ms" } ?: "–")
            FrameHistogram(now.frames.micros.map { it.toInt() })
            Figure(R.string.status_median_frame, millis(performance.medianFrameMicros))
            Figure(R.string.status_p95_frame, millis(performance.p95FrameMicros))
            Figure(R.string.status_refresh, millis(performance.refreshPeriodMicros))
            Figure(R.string.status_frames, "${performance.frames}")
            Figure(R.string.status_slow_frames, "${performance.slowFrames}")
            Figure(R.string.status_memory, "${performance.residentMegabytes} MB")
            Figure(R.string.status_pss, "${now.pssMegabytes} MB")
            val hibernated = state.tabs.count { it.hibernated }
            Figure(R.string.status_live_tabs, "${state.tabs.size - hibernated}")
            Figure(R.string.status_hibernated_tabs, "$hibernated")
        }
    }
}

/** How long the page took between frames that followed each other, as a share of them. */
@Composable
private fun FrameHistogram(micros: List<Int>) {
    Section(R.string.frame_times)
    if (micros.isEmpty()) {
        Text(stringResource(R.string.no_frames), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
        return
    }
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp).testTag(FRAME_HISTOGRAM),
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        val counts = IntArray(FRAME_LIMITS_MS.size + 1)
        micros.forEach { time -> counts[FRAME_LIMITS_MS.count { time >= it * 1000 }]++ }
        counts.forEachIndexed { index, count ->
            val label = when (index) {
                0 -> "< ${FRAME_LIMITS_MS[0]} ms"
                FRAME_LIMITS_MS.size -> "> ${FRAME_LIMITS_MS.last()} ms"
                else -> "${FRAME_LIMITS_MS[index - 1]}–${FRAME_LIMITS_MS[index]} ms"
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(label, Modifier.width(76.dp), style = MaterialTheme.typography.labelMedium)
                Box(Modifier.weight(1f)) {
                    if (count > 0) {
                        Surface(
                            Modifier.fillMaxWidth(count.toFloat() / counts.max()).height(14.dp),
                            shape = RoundedCornerShape(topEnd = 4.dp, bottomEnd = 4.dp),
                            color = MaterialTheme.colorScheme.primary,
                        ) {}
                    }
                }
                Text(
                    "${(count * 100f / micros.size).toInt()}%", Modifier.width(48.dp),
                    style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.End,
                )
            }
        }
    }
}

/** Around the time of a frame at 120, 90, 60 and 30 Hz. */
private val FRAME_LIMITS_MS = listOf(9, 12, 17, 25, 34, 50)

// --- about:adblock ---

@Composable
fun AdblockScreen(engine: BrowserEngine, state: BrowserState, onBack: () -> Unit) {
    val updating = stringResource(R.string.updating_filters)
    val updated = stringResource(R.string.filters_updated)
    val info by live(engine, AdblockInfo(topHosts = emptyList(), lists = emptyList())) { adblockInfo() }
    FullScreen(stringResource(R.string.adblock), onBack) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Figure(R.string.blocked_total, "%,d".format(state.blockedTotal.toLong()))
            Figure(R.string.status_blocked, "${state.blockedRequests}")
            Button(
                { engine.updateBlockLists(updating, updated) },
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
            ) { Text(stringResource(R.string.update_filters)) }

            Section(R.string.filter_lists)
            info.lists.forEach { list ->
                val time = list.updatedAtMillis?.let { DateFormat.getDateTimeInstance().format(Date(it)) }
                ListItem(
                    headlineContent = { Text(list.name) },
                    supportingContent = {
                        val updatedAt = time?.let { stringResource(R.string.updated_at, it) } ?: stringResource(R.string.built_in_list)
                        Text(listOfNotNull(list.version, updatedAt).joinToString(" · "))
                    },
                    trailingContent = { Text(stringResource(R.string.rules, list.rules.toLong())) },
                )
            }
            Section(R.string.top_blocked)
            if (info.topHosts.isEmpty()) {
                Text(stringResource(R.string.nothing_blocked), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            }
            info.topHosts.forEach { host ->
                ListItem(headlineContent = { Text(host.host) }, trailingContent = { Text("${host.count}") })
            }
        }
    }
}

// --- about:version ---

@Composable
fun AboutScreen(engine: BrowserEngine, onBack: () -> Unit, onShow: (Screen) -> Unit) {
    val context = LocalContext.current
    val app = remember { context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty() }
    val version = stored(engine, null) { versionInfo() }
    FullScreen(stringResource(R.string.version), onBack) {
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Figure(R.string.app_name, app)
            version.value?.let { info ->
                Figure(R.string.version_core, info.core)
                Figure(R.string.version_servo, info.servo)
                Line(R.string.version_rust, info.rust)
                Line(R.string.version_target, info.target)
            }
            Line(R.string.version_android, "${android.os.Build.VERSION.RELEASE} (API ${android.os.Build.VERSION.SDK_INT})")
            Section(R.string.diagnostics)
            LinkItem(R.string.performance, "about:perf") { onShow(Screen.PERFORMANCE) }
            LinkItem(R.string.adblock, "about:adblock") { onShow(Screen.ADBLOCK) }
            LinkItem(R.string.inspector, "about:inspector") { onShow(Screen.INSPECTOR) }
            LinkItem(R.string.crash_reports, null) { onShow(Screen.CRASH_REPORTS) }
        }
    }
}

@Composable
private fun Line(@StringRes label: Int, value: String) =
    ListItem(headlineContent = { Text(stringResource(label)) }, supportingContent = { Text(value) })

// --- Inspector ---

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun InspectorScreen(engine: BrowserEngine, onBack: () -> Unit) {
    val settings by engine.settings.collectOnMainThread()
    var showConsole by remember { mutableStateOf(false) }
    var clears by remember { mutableIntStateOf(0) }
    val enabled = settings?.developerTools == true
    FullScreen(stringResource(R.string.inspector), onBack, actions = {
        if (enabled) {
            ActionButton(Icons.Default.Delete, R.string.clear_logs, {
                engine.change { clearLogs() }
                clears++
            })
        }
    }) {
        if (!enabled) {
            SwitchItem(
                stringResource(R.string.developer_tools), false,
                { engine.change { updateSettings(settings().copy(developerTools = true)) } },
                details = stringResource(R.string.developer_tools_details),
            )
            return@FullScreen
        }
        PrimaryTabRow(if (showConsole) 1 else 0) {
            Tab(!showConsole, { showConsole = false }, text = { Text(stringResource(R.string.network)) })
            Tab(showConsole, { showConsole = true }, text = { Text(stringResource(R.string.console)) })
        }
        if (showConsole) Console(engine, clears) else Network(engine, clears)
    }
}

@Composable
private fun Network(engine: BrowserEngine, clears: Int) {
    val requests by live(engine, emptyList<LoggedRequest>(), clears) { requestLog(MAX_REQUESTS) }
    if (requests.isEmpty()) return EmptyNotice(stringResource(R.string.no_requests))
    LazyColumn {
        items(requests, key = { it.id.toLong() }) { request ->
            val bad = request.outcome == RequestOutcome.BLOCKED || request.outcome == RequestOutcome.PRIVATE_NETWORK
            ListItem(
                headlineContent = {
                    Text(
                        stringResource(request.outcome.label),
                        color = if (bad) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
                    )
                },
                supportingContent = {
                    Text(
                        "${request.method} ${request.url}", fontFamily = FontFamily.Monospace,
                        style = MaterialTheme.typography.bodySmall, maxLines = 3, overflow = TextOverflow.Ellipsis,
                    )
                },
                trailingContent = { Text(DateFormat.getTimeInstance().format(Date(request.atMillis))) },
            )
        }
    }
}

private val RequestOutcome.label
    get() = when (this) {
        RequestOutcome.ALLOWED -> R.string.outcome_allowed
        RequestOutcome.BLOCKED -> R.string.outcome_blocked
        RequestOutcome.UPGRADED -> R.string.outcome_upgraded
        RequestOutcome.PRIVATE_NETWORK -> R.string.outcome_private_network
        RequestOutcome.CLEANED -> R.string.outcome_cleaned
    }

@Composable
private fun Console(engine: BrowserEngine, clears: Int) {
    val messages by live(engine, emptyList<ConsoleMessage>(), clears) { consoleLog() }
    if (messages.isEmpty()) return EmptyNotice(stringResource(R.string.no_console))
    LazyColumn {
        items(messages, key = { it.id.toLong() }) { message ->
            val color = when (message.level) {
                ConsoleLevel.ERROR -> MaterialTheme.colorScheme.error
                ConsoleLevel.WARNING -> MaterialTheme.colorScheme.tertiary
                ConsoleLevel.INFO, ConsoleLevel.DEBUG -> MaterialTheme.colorScheme.onSurface
            }
            SelectionContainer {
                Text(
                    "${message.level.name.lowercase()}: ${message.text}",
                    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp),
                    color = color, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }
}

private const val MAX_REQUESTS = 200u

// --- Crash reports ---

/** Everything here stays on the phone, unless it is shared from here. */
@Composable
fun CrashReportsScreen(engine: BrowserEngine, onBack: () -> Unit) {
    val context = LocalContext.current
    val reports = stored(engine, emptyList<CrashReport>()) { crashReports() }
    FullScreen(stringResource(R.string.crash_reports), onBack, actions = {
        if (reports.value.isNotEmpty()) {
            ActionButton(Icons.Default.Share, R.string.share, {
                ExternalApps.share(context, reports.value.joinToString("\n\n", transform = ::asText))
            })
            ActionButton(Icons.Default.Delete, R.string.delete_all, { reports.change { deleteCrashReports() } })
        }
    }) {
        if (reports.value.isEmpty()) return@FullScreen EmptyNotice(stringResource(R.string.no_crash_reports))
        LazyColumn {
            item {
                Text(stringResource(R.string.crash_reports_details), Modifier.padding(horizontal = 16.dp, vertical = 8.dp))
            }
            items(reports.value) { report ->
                ListItem(
                    headlineContent = { Text(report.summary.ifBlank { report.source }) },
                    overlineContent = { Text("${report.source} · ${DateUtils.getRelativeTimeSpanString(report.atMillis)}") },
                    supportingContent = {
                        SelectionContainer {
                            Text(
                                report.details, fontFamily = FontFamily.Monospace,
                                style = MaterialTheme.typography.bodySmall, maxLines = 12, overflow = TextOverflow.Ellipsis,
                            )
                        }
                    },
                )
            }
        }
    }
}

private fun asText(report: CrashReport) =
    "${Date(report.atMillis)} ${report.source} ${report.version}\n${report.summary}\n${report.details}"
