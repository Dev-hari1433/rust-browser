package dev.rustbrowser.ui

import android.os.Build
import androidx.annotation.StringRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.ClearOptions
import dev.rustbrowser.ffi.DohMode
import dev.rustbrowser.ffi.ToolbarShortcut
import dev.rustbrowser.ffi.SearchEngine
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.SitePermission
import dev.rustbrowser.ffi.Theme
import dev.rustbrowser.ffi.ToolbarPosition

/** The address of the start page. Rust knows it by this name. */
private const val START = "about:home"

/** Shows and changes `config.json`. */
@Composable
fun SettingsScreen(engine: BrowserEngine, onBack: () -> Unit, onShow: (Screen) -> Unit, onClearData: () -> Unit) {
    val context = LocalContext.current
    val current by engine.settings.collectOnMainThread()
    val updating = stringResource(R.string.updating_filters)
    val updated = stringResource(R.string.filters_updated)
    // Reads the settings again, so that two quick changes cannot undo each other.
    fun change(edit: Settings.() -> Settings) = engine.change { updateSettings(settings().edit()) }

    FullScreen(stringResource(R.string.settings), onBack) {
        val settings = current ?: return@FullScreen
        Column(Modifier.verticalScroll(rememberScrollState()).padding(screenEnd())) {
            Section(R.string.appearance)
            ChoiceItem(
                R.string.toolbar_position, settings.toolbarPosition,
                listOf(
                    ToolbarPosition.TOP to stringResource(R.string.top),
                    ToolbarPosition.BOTTOM to stringResource(R.string.bottom),
                ),
            ) { change { copy(toolbarPosition = it) } }
            SwitchItem(
                stringResource(R.string.hide_toolbar), settings.hideToolbar, { change { copy(hideToolbar = it) } },
                details = stringResource(R.string.hide_toolbar_details),
            )
            ChoiceItem(R.string.toolbar_shortcut, settings.toolbarShortcut, ToolbarShortcut.entries.map { it to stringResource(it.label) }) {
                change { copy(toolbarShortcut = it) }
            }
            ChoiceItem(
                R.string.theme, settings.theme,
                listOf(
                    Theme.SYSTEM to stringResource(R.string.theme_system),
                    Theme.LIGHT to stringResource(R.string.theme_light),
                    Theme.DARK to stringResource(R.string.theme_dark),
                    Theme.AMOLED to stringResource(R.string.theme_amoled),
                ),
            ) { change { copy(theme = it) } }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                SwitchItem(
                    stringResource(R.string.dynamic_colors), settings.dynamicColors, { change { copy(dynamicColors = it) } },
                    details = stringResource(R.string.dynamic_colors_details),
                )
            }
            SwitchItem(stringResource(R.string.show_statistics), settings.showStatistics, { change { copy(showStatistics = it) } })
            SwitchItem(
                stringResource(R.string.force_dark), settings.forceDark, { change { copy(forceDark = it) } },
                details = stringResource(R.string.force_dark_details),
            )
            val ownHome = settings.homepage != START
            SwitchItem(
                stringResource(R.string.own_homepage), ownHome,
                { change { copy(homepage = if (it) DEFAULT_OWN_HOMEPAGE else START) } },
                details = stringResource(R.string.own_homepage_details),
            )
            if (ownHome) TextItem(R.string.homepage, settings.homepage) { change { copy(homepage = it) } }
            SheetItem(stringResource(R.string.default_browser)) { ExternalApps.chooseDefaultBrowser(context) }

            Section(R.string.search)
            LinkItem(R.string.search_engine, settings.searchName) { onShow(Screen.SEARCH_ENGINES) }
            SwitchItem(
                stringResource(R.string.search_suggestions), settings.searchSuggestions,
                { change { copy(searchSuggestions = it) } },
                details = stringResource(R.string.search_suggestions_details),
            )

            Section(R.string.privacy)
            SwitchItem(stringResource(R.string.block_ads), settings.blockAds, { change { copy(blockAds = it) } })
            SwitchItem(
                stringResource(R.string.aggressive_blocking), settings.aggressiveBlocking,
                { change { copy(aggressiveBlocking = it) } }, enabled = settings.blockAds,
                details = stringResource(R.string.blocking_aggressive_details),
            )
            SwitchItem(
                stringResource(R.string.block_annoyances), settings.blockAnnoyances,
                { change { copy(blockAnnoyances = it) } }, enabled = settings.blockAds,
            )
            SwitchItem(
                stringResource(R.string.block_fingerprinting), settings.blockFingerprinting,
                { change { copy(blockFingerprinting = it) } },
                details = stringResource(R.string.block_fingerprinting_details),
            )
            SwitchItem(
                stringResource(R.string.strip_tracking), settings.stripTracking, { change { copy(stripTracking = it) } },
                details = stringResource(R.string.strip_tracking_details),
            )
            SheetItem(stringResource(R.string.update_filters)) {
                engine.updateBlockLists(updating, updated)
            }
            SwitchItem(
                stringResource(R.string.https_only), settings.httpsOnly, { change { copy(httpsOnly = it) } },
                details = stringResource(R.string.https_only_details),
            )
            SwitchItem(
                stringResource(R.string.global_privacy_control), settings.globalPrivacyControl,
                { change { copy(globalPrivacyControl = it) } },
                details = stringResource(R.string.global_privacy_control_details),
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
            SheetItem(stringResource(R.string.clear_browsing_data), onClearData)

            Section(R.string.media)
            SwitchItem(
                stringResource(R.string.background_playback), settings.backgroundPlayback,
                { change { copy(backgroundPlayback = it) } },
                details = stringResource(R.string.background_playback_details),
            )
            SwitchItem(stringResource(R.string.hide_shorts), settings.hideShorts, { change { copy(hideShorts = it) } })
            SwitchItem(stringResource(R.string.hide_promoted), settings.hidePromoted, { change { copy(hidePromoted = it) } })
            SwitchItem(
                stringResource(R.string.hide_members_only), settings.hideMembersOnly, { change { copy(hideMembersOnly = it) } },
            )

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
            Section(R.string.advanced)
            LinkItem(R.string.user_content, stringResource(R.string.user_content_details)) { onShow(Screen.USER_CONTENT) }
            SwitchItem(
                stringResource(R.string.developer_tools), settings.developerTools,
                { change { copy(developerTools = it, diagnosticServer = it && diagnosticServer) } },
                details = stringResource(R.string.developer_tools_details),
            )
            if (settings.developerTools) {
                LinkItem(R.string.inspector, null) { onShow(Screen.INSPECTOR) }
                val address = stored(engine, null as String?) { diagnosticsAddress() }
                SwitchItem(
                    stringResource(R.string.diagnostic_server), settings.diagnosticServer,
                    { on -> address.change { updateSettings(settings().copy(diagnosticServer = on)) } },
                    details = address.value ?: stringResource(R.string.diagnostic_server_details),
                )
            }

            Section(R.string.about)
            LinkItem(R.string.performance, "about:perf") { onShow(Screen.PERFORMANCE) }
            LinkItem(R.string.network_check, "about:net") { onShow(Screen.NETWORK) }
            LinkItem(R.string.adblock, "about:adblock") { onShow(Screen.ADBLOCK) }
            LinkItem(R.string.crash_reports, null) { onShow(Screen.CRASH_REPORTS) }
            LinkItem(R.string.version, "about:version") { onShow(Screen.ABOUT) }
        }
    }
}

/** Downloads the lists, and says how that went. */
fun BrowserEngine.updateBlockLists(updating: String, updated: String) {
    showMessage(updating)
    change {
        updateFilters()
        showMessage(updated)
    }
}

/** Offered first when the user wants an own page, and then changed to it. */
private const val DEFAULT_OWN_HOMEPAGE = "https://duckduckgo.com/"

@Composable
fun LinkItem(@StringRes title: Int, details: String?, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(stringResource(title)) },
        supportingContent = details?.let { { Text(it) } },
        modifier = Modifier.clickable(role = Role.Button, onClick = onClick),
    )
}

// --- Search engines ---

@Composable
fun SearchEnginesScreen(engine: BrowserEngine, onBack: () -> Unit) {
    val settings by engine.settings.collectOnMainThread()
    val engines = stored(engine, emptyList<SearchEngine>()) { searchEngines() }
    var adding by remember { mutableStateOf(false) }
    FullScreen(stringResource(R.string.search_engine), onBack, actions = {
        ActionButton(Icons.Default.Add, R.string.add_search_engine, { adding = true })
    }) {
        LazyColumn(contentPadding = screenEnd()) {
            items(engines.value, key = { it.name }) { known ->
                val isDefault = known.name == settings?.searchName
                ListItem(
                    headlineContent = { Text(known.name) },
                    supportingContent = if (known.builtIn) null else ({ Text(known.template.replace("{query}", "%s")) }),
                    leadingContent = { LetterIcon(known.name, 32.dp) },
                    trailingContent = {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            if (!known.builtIn) {
                                ActionButton(Icons.Default.Delete, R.string.delete, {
                                    engines.change { removeSearchEngine(known.name) }
                                })
                            }
                            RadioButton(isDefault, null)
                        }
                    },
                    modifier = Modifier.selectable(isDefault, role = Role.RadioButton) {
                        engines.change {
                            updateSettings(settings().copy(searchName = known.name, searchTemplate = known.template))
                        }
                    },
                )
            }
        }
    }
    if (adding) {
        SearchEngineDialog(onDismiss = { adding = false }) { name, template, onFailure ->
            engines.change(onFailure, onDone = { adding = false }) { addSearchEngine(name, template) }
        }
    }
}

@Composable
private fun SearchEngineDialog(onDismiss: () -> Unit, onSave: (String, String, onFailure: (String) -> Unit) -> Unit) {
    var name by remember { mutableStateOf("") }
    var template by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.add_search_engine)) },
        text = {
            Column {
                NameField(name) { name = it }
                AddressTextField(template, problem, R.string.search_template) { template = it }
                Text(stringResource(R.string.search_template_help), style = MaterialTheme.typography.bodySmall)
            }
        },
        confirmButton = {
            TextButton(
                { onSave(name.trim(), template.trim()) { problem = it.replaceFirstChar(Char::uppercase) } },
                enabled = name.isNotBlank() && template.isNotBlank(),
            ) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

// --- Deleting data ---

/** The engine says when everything is gone. */
@Composable
fun ClearDataDialog(engine: BrowserEngine, onDismiss: () -> Unit) {
    var options by remember {
        mutableStateOf(ClearOptions(history = true, siteData = true, cache = true, downloads = false, savedPages = false))
    }

    @Composable
    fun Choice(@StringRes label: Int, checked: Boolean, change: ClearOptions.(Boolean) -> ClearOptions) = Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp)
            .toggleable(checked, role = Role.Checkbox) { options = options.change(it) },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked, null)
        Text(stringResource(label), Modifier.padding(start = 12.dp))
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.clear_browsing_data)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Choice(R.string.clear_history_choice, options.history) { copy(history = it) }
                Choice(R.string.clear_sites_choice, options.siteData) { copy(siteData = it) }
                Choice(R.string.clear_cache_choice, options.cache) { copy(cache = it) }
                Choice(R.string.clear_downloads_choice, options.downloads) { copy(downloads = it) }
                Choice(R.string.clear_saved_choice, options.savedPages) { copy(savedPages = it) }
            }
        },
        confirmButton = {
            TextButton(
                {
                    onDismiss()
                    engine.send { clearData(options) }
                },
                enabled = options.run { history || siteData || cache || downloads || savedPages },
            ) { Text(stringResource(R.string.clear)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun SitePermissions(engine: BrowserEngine) {
    var permissions by remember { mutableStateOf(emptyList<SitePermission>()) }
    LaunchedEffect(engine) { permissions = engine.ask(emptyList()) { sitePermissions() } }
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
fun Section(@StringRes title: Int) {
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
