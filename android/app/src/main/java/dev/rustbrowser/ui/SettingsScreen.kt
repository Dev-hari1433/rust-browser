package dev.rustbrowser.ui

import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.foundation.clickable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import dev.rustbrowser.R
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.BrowserState
import dev.rustbrowser.ffi.DohMode
import dev.rustbrowser.ffi.Performance
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.SitePermission
import dev.rustbrowser.ffi.Theme
import dev.rustbrowser.ffi.ToolbarPosition
import kotlinx.coroutines.delay

private val SEARCH_ENGINES = listOf(
    "DuckDuckGo" to "https://duckduckgo.com/html/?q={query}",
    "Startpage" to "https://www.startpage.com/do/search?q={query}",
    "Mojeek" to "https://www.mojeek.com/search?q={query}",
    "Brave" to "https://search.brave.com/search?q={query}",
    "Google" to "https://www.google.com/search?q={query}",
)

/** Shows and changes `config.json`. */
@Composable
fun SettingsScreen(engine: BrowserEngine, onBack: () -> Unit, onStatus: () -> Unit) {
    val current by engine.settings.collectAsStateWithLifecycle()
    var clearing by remember { mutableStateOf(false) }
    val updating = stringResource(R.string.updating_filters)
    val updated = stringResource(R.string.filters_updated)
    // Reads the settings again, so that two quick changes cannot undo each other.
    fun change(edit: Settings.() -> Settings) = engine.change { updateSettings(settings().edit()) }

    FullScreen(stringResource(R.string.settings), onBack) {
        val settings = current ?: return@FullScreen
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Section(R.string.appearance)
            ChoiceItem(
                R.string.toolbar_position, settings.toolbarPosition,
                listOf(
                    ToolbarPosition.TOP to stringResource(R.string.top),
                    ToolbarPosition.BOTTOM to stringResource(R.string.bottom),
                ),
            ) { change { copy(toolbarPosition = it) } }
            ChoiceItem(
                R.string.theme, settings.theme,
                listOf(
                    Theme.SYSTEM to stringResource(R.string.theme_system),
                    Theme.LIGHT to stringResource(R.string.theme_light),
                    Theme.DARK to stringResource(R.string.theme_dark),
                    Theme.AMOLED to stringResource(R.string.theme_amoled),
                ),
            ) { change { copy(theme = it) } }
            TextItem(R.string.homepage, settings.homepage) { change { copy(homepage = it) } }
            val engines = SEARCH_ENGINES +
                listOf(settings.searchName to settings.searchTemplate).filter { it !in SEARCH_ENGINES }
            ChoiceItem(
                R.string.search_engine, settings.searchName to settings.searchTemplate,
                engines.map { it to it.first },
            ) { (name, template) -> change { copy(searchName = name, searchTemplate = template) } }

            Section(R.string.privacy)
            SwitchItem(stringResource(R.string.block_ads), settings.blockAds, { change { copy(blockAds = it) } })
            SheetItem(stringResource(R.string.update_filters)) {
                engine.showMessage(updating)
                engine.change {
                    updateFilters()
                    engine.showMessage(updated)
                }
            }
            SwitchItem(
                stringResource(R.string.https_only), settings.httpsOnly, { change { copy(httpsOnly = it) } },
                details = stringResource(R.string.https_only_details),
            )
            SwitchItem(
                stringResource(R.string.global_privacy_control), settings.globalPrivacyControl,
                { change { copy(globalPrivacyControl = it) } },
                details = stringResource(R.string.after_restart),
            )
            ChoiceItem(
                R.string.private_dns, settings.dohMode,
                listOf(
                    DohMode.OFF to stringResource(R.string.dns_off),
                    DohMode.OPPORTUNISTIC to stringResource(R.string.dns_opportunistic),
                    DohMode.STRICT to stringResource(R.string.dns_strict),
                ),
            ) { change { copy(dohMode = it) } }
            if (settings.dohMode != DohMode.OFF) {
                TextItem(R.string.dns_server, settings.dohEndpoint) { change { copy(dohEndpoint = it) } }
            }
            SwitchItem(stringResource(R.string.save_history), settings.saveHistory, { change { copy(saveHistory = it) } })
            SheetItem(stringResource(R.string.clear_browsing_data)) { clearing = true }

            Section(R.string.tabs)
            SwitchItem(
                stringResource(R.string.restore_session), settings.restoreSession,
                { change { copy(restoreSession = it) } },
            )
            ChoiceItem(
                R.string.live_tabs, settings.maxLiveTabs,
                (listOf(2u, 4u, 8u, 16u, 32u) + settings.maxLiveTabs).distinct().sorted().map { it to "$it" },
            ) { change { copy(maxLiveTabs = it) } }

            SitePermissions(engine)
            Section(R.string.about)
            SheetItem(stringResource(R.string.status), onStatus)
        }
    }
    if (clearing) {
        ConfirmDialog(stringResource(R.string.clear_question), R.string.clear, { clearing = false }) {
            engine.send { clearBrowsingData() }
        }
    }
}

@Composable
private fun SitePermissions(engine: BrowserEngine) {
    var permissions by remember { mutableStateOf(emptyList<SitePermission>()) }
    LaunchedEffect(engine) { permissions = engine.query { sitePermissions() } }
    if (permissions.isEmpty()) return
    Section(R.string.site_permissions)
    permissions.forEach { permission ->
        ListItem(
            headlineContent = { Text(permission.host) },
            supportingContent = {
                val choice = stringResource(if (permission.allowed) R.string.allowed else R.string.blocked)
                Text("${stringResource(permission.permission.label)}: $choice")
            },
            trailingContent = {
                ActionButton(Icons.Default.Delete, R.string.delete, {
                    permissions = permissions - permission
                    engine.change { forgetSitePermission(permission.host, permission.permission) }
                })
            },
        )
    }
}

@Composable
private fun Section(@StringRes title: Int) {
    Text(
        stringResource(title),
        Modifier.padding(start = 16.dp, top = 20.dp, bottom = 4.dp),
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
    )
}

@Composable
private fun <T> ChoiceItem(@StringRes title: Int, value: T, options: List<Pair<T, String>>, onChange: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ListItem(
        headlineContent = { Text(stringResource(title)) },
        supportingContent = { Text(options.firstOrNull { it.first == value }?.second.orEmpty()) },
        modifier = Modifier.clickable(role = Role.DropdownList) { open = true },
    )
    if (open) {
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text(stringResource(title)) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    options.forEach { (option, label) ->
                        Row(
                            Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(option == value, role = Role.RadioButton) {
                                open = false
                                onChange(option)
                            },
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RadioButton(option == value, null)
                            Text(label, Modifier.padding(start = 12.dp))
                        }
                    }
                }
            },
            confirmButton = { TextButton({ open = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

@Composable
private fun TextItem(@StringRes title: Int, value: String, onChange: (String) -> Unit) {
    var draft by remember { mutableStateOf<String?>(null) }
    ListItem(
        headlineContent = { Text(stringResource(title)) },
        supportingContent = { Text(value) },
        modifier = Modifier.clickable { draft = value },
    )
    draft?.let { text ->
        AlertDialog(
            onDismissRequest = { draft = null },
            title = { Text(stringResource(title)) },
            text = { OutlinedTextField(text, { draft = it }, singleLine = true) },
            confirmButton = {
                TextButton({
                    draft = null
                    onChange(text.trim())
                }) { Text(stringResource(R.string.save)) }
            },
            dismissButton = { TextButton({ draft = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

// --- Status ---

/** Live figures, to judge speed and memory on a real phone. Also logged as `RustBrowser`. */
@Composable
fun StatusScreen(engine: BrowserEngine, state: BrowserState, onBack: () -> Unit) {
    var figures by remember { mutableStateOf<Performance?>(null) }
    LaunchedEffect(engine) {
        while (true) {
            figures = engine.query { performance() }
            delay(1_000)
        }
    }
    FullScreen(stringResource(R.string.status), onBack) {
        val performance = figures ?: return@FullScreen
        Column(Modifier.verticalScroll(rememberScrollState())) {
            Figure(R.string.status_startup, performance.startupMillis?.let { "$it ms" } ?: "–")
            Figure(R.string.status_frames, "${performance.frames}")
            Figure(R.string.status_slow_frames, "${performance.slowFrames}")
            Figure(R.string.status_median_frame, millis(performance.medianFrameMicros))
            Figure(R.string.status_p95_frame, millis(performance.p95FrameMicros))
            Figure(R.string.status_refresh, millis(performance.refreshPeriodMicros))
            Figure(R.string.status_memory, "${performance.residentMegabytes} MB")
            Figure(R.string.status_live_tabs, "${state.tabs.count { !it.hibernated }} / ${state.tabs.size}")
            Figure(R.string.status_blocked, "${state.blockedRequests}")
        }
    }
}

private fun millis(micros: UInt) = "%.1f ms".format(micros.toInt() / 1000f)

@Composable
private fun Figure(@StringRes label: Int, value: String) {
    ListItem(headlineContent = { Text(stringResource(label)) }, trailingContent = { Text(value) })
}
