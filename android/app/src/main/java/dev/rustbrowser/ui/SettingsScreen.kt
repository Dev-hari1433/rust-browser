package dev.rustbrowser.ui

import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.annotation.StringRes
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.edit
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import dev.rustbrowser.R
import dev.rustbrowser.device.ExternalApps
import dev.rustbrowser.device.NotificationChannels
import dev.rustbrowser.device.ScreenLock
import dev.rustbrowser.device.Wallpaper
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.engine.Message
import dev.rustbrowser.ffi.ClearOptions
import dev.rustbrowser.ffi.FilterList
import dev.rustbrowser.ffi.SearchEngine
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.SitePermission
import java.text.DateFormat
import java.util.Date
import kotlin.math.roundToInt

/** Shows and changes `config.json`: the groups of settings, one of their screens, or what a search found. */
@Composable
fun SettingsScreen(engine: BrowserEngine, wallpaper: Wallpaper, onBack: () -> Unit, onShow: (Screen) -> Unit, onClearData: () -> Unit) {
    val current by engine.settings.collectOnMainThread()
    /** The way from the groups to the screen that is shown. */
    var path by rememberSaveable { mutableStateOf(ArrayList<SettingsPage>()) }
    /** The row that was searched for. */
    var wanted by rememberSaveable { mutableStateOf<String?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    val settings = current ?: return FullScreen(stringResource(R.string.settings), onBack) {}
    val page = path.lastOrNull()
    fun open(next: SettingsPage, row: String? = null) {
        wanted = row
        if (next == SettingsPage.SCRIPTS) onShow(Screen.USER_CONTENT) else path = ArrayList(path - next + next)
    }
    val tools = settingsTools(engine, settings, wallpaper, onShow, ::open, onClearData)
    val back = {
        wanted = null
        path = ArrayList(path.dropLast(1))
    }
    BackHandler(enabled = page == null && query.isNotEmpty()) { query = "" }
    BackHandler(enabled = page != null, onBack = back)
    // Every screen begins at its top, and the groups are where they were.
    val places = rememberSaveableStateHolder()
    LaunchedEffect(path) { (SettingsPage.entries - path.toSet()).forEach(places::removeState) }
    places.SaveableStateProvider(page ?: "groups") {
        if (page == null) {
            FullScreen(stringResource(R.string.settings), onBack) {
                SearchField(query, R.string.search_settings, Modifier.testTag(SETTINGS_SEARCH)) { query = it }
                if (query.isBlank()) Groups(onOpen = { open(it) }) else Results(query, settings, tools) { at, row -> open(at, row) }
            }
        } else {
            FullScreen(stringResource(page.label), back) { Rows(remember(page, settings, tools) { SettingRows(settings, tools).of(page).rows }, wanted) }
        }
    }
}

@Composable
private fun settingsTools(
    engine: BrowserEngine,
    settings: Settings,
    wallpaper: Wallpaper,
    onShow: (Screen) -> Unit,
    onOpen: (SettingsPage) -> Unit,
    onClearData: () -> Unit,
): SettingsTools {
    val context = LocalContext.current
    val resources = LocalResources.current
    val picture by wallpaper.picture.collectOnMainThread()
    val (pick, remove) = rememberPicturePicker(engine, wallpaper)
    val pickFolder = rememberFolderPicker(engine) { folder -> engine.change { updateSettings(settings().copy(downloadFolder = folder)) } }
    val engines = stored(engine, emptyList<SearchEngine>()) { searchEngines() }
    val permissions = stored(engine, emptyList<SitePermission>()) { sitePermissions() }
    var updates by remember { mutableIntStateOf(0) }
    val lists by produceState(emptyList<FilterList>(), updates, settings.disabledLists, settings.customLists) {
        value = engine.ask(value) { adblockInfo().lists }
    }
    // Android's own settings may have been open in the meantime.
    var returns by remember { mutableIntStateOf(0) }
    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { returns++ }
    val channels = remember(returns) { NotificationChannels.states(context) }
    return remember(engines.value, permissions.value, lists, channels, picture, resources) {
        SettingsTools(
            engine, resources, engines.value, lists, permissions, channels, picture,
            onPickPicture = pick, onRemovePicture = remove, onPickFolder = pickFolder,
            onShow = onShow, onOpen = onOpen, onClearData = onClearData,
            onLockPrivateTabs = { on ->
                // Nobody could open it again.
                if (on && !ScreenLock.isSet(context)) {
                    engine.show(Message.Resource(R.string.no_screen_lock))
                } else {
                    engine.change { updateSettings(settings().copy(lockPrivateTabs = on)) }
                }
            },
            onListsUpdated = { updates++ },
        )
    }
}

@Composable
private fun Groups(onOpen: (SettingsPage) -> Unit) {
    val context = LocalContext.current
    LazyColumn(Modifier.fillMaxSize(), contentPadding = screenEnd()) {
        for (group in SettingsGroup.entries) {
            item(group) { Section(group.label) }
            items(SettingsPage.entries.filter { it.group == group && it.parent == null }, key = { it }) { page ->
                ListItem(
                    leadingContent = { PageIcon(page) },
                    headlineContent = { Text(stringResource(page.label)) },
                    supportingContent = { Text(stringResource(page.summary), maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    modifier = Modifier.clickable(role = Role.Button) { onOpen(page) },
                )
            }
        }
        item("default") {
            HorizontalDivider(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), color = MaterialTheme.colorScheme.outlineVariant)
            SheetItem(stringResource(R.string.default_browser)) { ExternalApps.chooseDefaultBrowser(context) }
        }
    }
}

/** All in the same color, so that the words are what tells them apart. */
@Composable
private fun PageIcon(page: SettingsPage) = Box(
    Modifier.size(40.dp).clip(CircleShape).background(MaterialTheme.colorScheme.surfaceContainerHigh),
    contentAlignment = Alignment.Center,
) { Icon(page.icon, null, Modifier.size(22.dp), tint = MaterialTheme.colorScheme.primary) }

/** Every row of every screen that has all the words in it, or in the name of its screen. */
@Composable
private fun Results(query: String, settings: Settings, tools: SettingsTools, onOpen: (SettingsPage, String?) -> Unit) {
    val index = remember(settings, tools) {
        SettingsPage.entries.flatMap { page ->
            SettingRows(settings, tools).of(page).rows.filterNot { it.isHeading }.map { page to it }
        }
    }
    val names = SettingsPage.entries.associateWith { stringResource(it.label) }
    val found = remember(index, query) {
        val whole = query.trim().lowercase()
        val words = whole.split(' ').filter(String::isNotEmpty)
        index.filter { (page, row) ->
            val text = "${row.title} ${row.details.orEmpty()} ${names.getValue(page)}".lowercase()
            words.all { it in text }
        }.sortedBy { (_, row) ->
            val title = row.title.lowercase()
            if (title == whole) 0 else if (title.startsWith(whole)) 1 else if (words.all { it in title }) 2 else 3
        }
    }
    if (found.isEmpty()) return EmptyNotice(stringResource(R.string.no_settings_found))
    LazyColumn(Modifier.fillMaxSize(), contentPadding = screenEnd()) {
        items(found) { (page, row) ->
            ListItem(
                leadingContent = { PageIcon(page) },
                headlineContent = { Text(row.title) },
                supportingContent = { Text(names.getValue(page)) },
                modifier = Modifier.testTag(SETTINGS_RESULT).clickable(role = Role.Button) { onOpen(page, row.title) },
            )
        }
    }
}

/** Begins at the row that was searched for, which stands out for a moment. */
@Composable
private fun Rows(rows: List<SettingRow>, wanted: String?) {
    val start = rows.indexOfFirst { it.title == wanted && !it.isHeading }
    val list = rememberLazyListState((start - 1).coerceAtLeast(0))
    LazyColumn(Modifier.fillMaxSize(), list, contentPadding = screenEnd()) {
        items(rows.size, key = { index -> rows.take(index).count { it.title == rows[index].title } to rows[index].title }) { index ->
            val mark = remember { Animatable(if (index == start) 0.32f else 0f) }
            LaunchedEffect(mark) { if (mark.value > 0) mark.animateTo(0f, tween(MARK_MS, delayMillis = MARK_MS / 3)) }
            val color = MaterialTheme.colorScheme.primary
            Box(Modifier.fillMaxWidth().drawBehind { if (mark.value > 0) drawRect(color, alpha = mark.value) }) { rows[index].content() }
        }
    }
}

private const val MARK_MS = 1_200

// --- Rows with more to them than a title ---

@Composable
fun UpdateItem(engine: BrowserEngine, onDone: () -> Unit) {
    val updating = stringResource(R.string.updating_filters)
    val updated = stringResource(R.string.filters_updated)
    ListItem(
        headlineContent = { Text(stringResource(R.string.update_filters)) },
        supportingContent = { Text(stringResource(R.string.update_filters_details)) },
        modifier = Modifier.clickable(role = Role.Button) { engine.updateBlockLists(updating, updated, onDone) },
        colors = clearColors(),
    )
}

/** Downloads the lists, and says how that went. */
fun BrowserEngine.updateBlockLists(updating: String, updated: String, onDone: () -> Unit = {}) {
    showMessage(updating)
    change {
        updateFilters()
        showMessage(updated)
        onDone()
    }
}

@Composable
private fun FilterList.state(): String {
    val time = updatedAtMillis?.let { DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(it)) }
    val age = time?.let { stringResource(R.string.updated_at, it) } ?: stringResource(R.string.built_in_list)
    return if (rules == 0uL) stringResource(R.string.list_not_loaded) else "${stringResource(R.string.rules, rules.toLong())}, $age"
}

@Composable
fun FilterListItem(title: String, details: String, list: FilterList?, id: String, settings: Settings, tools: SettingsTools) {
    val on = id !in settings.disabledLists
    SwitchItem(
        title, on, { tools.change { copy(disabledLists = if (it) disabledLists - id else disabledLists + id) } },
        enabled = settings.blockAds, details = if (on && list != null) "$details\n${list.state()}" else details,
    )
}

@Composable
fun CustomListItem(url: String, list: FilterList?, settings: Settings, tools: SettingsTools) = ListItem(
    headlineContent = { Text(url, maxLines = 2, overflow = TextOverflow.Ellipsis) },
    supportingContent = { Text(list?.takeIf { settings.blockAds }?.state() ?: stringResource(R.string.list_not_loaded)) },
    trailingContent = { ActionButton(Icons.Default.Delete, R.string.delete, { tools.change { copy(customLists = customLists - url) } }) },
    colors = clearColors(),
)

@Composable
fun AddListItem(tools: SettingsTools) {
    var url by remember { mutableStateOf<String?>(null) }
    var problem by remember { mutableStateOf<String?>(null) }
    val adding = stored(tools.engine, Unit) {}
    val updating = stringResource(R.string.updating_filters)
    val updated = stringResource(R.string.filters_updated)
    ListItem(
        leadingContent = { Icon(Icons.Default.Add, null) },
        headlineContent = { Text(stringResource(R.string.add_custom_list)) },
        supportingContent = { Text(stringResource(R.string.add_custom_list_details)) },
        modifier = Modifier.clickable(role = Role.Button) {
            problem = null
            url = "https://"
        },
        colors = clearColors(),
    )
    url?.let { typed ->
        AlertDialog(
            onDismissRequest = { url = null },
            title = { Text(stringResource(R.string.add_custom_list)) },
            text = { AddressTextField(typed, problem) { url = it } },
            confirmButton = {
                TextButton(
                    {
                        val address = typed.trim()
                        adding.change(
                            onFailure = { problem = it.replaceFirstChar(Char::uppercase) },
                            onDone = {
                                url = null
                                tools.engine.updateBlockLists(updating, updated, tools.onListsUpdated)
                            },
                        ) { updateSettings(settings().run { copy(customLists = customLists - address + address) }) }
                    },
                    enabled = typed.substringAfter("://").isNotBlank(),
                ) { Text(stringResource(R.string.save)) }
            },
            dismissButton = { TextButton({ url = null }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

/** Android decides about all notifications of an app before it looks at their kinds. */
@Composable
fun AndroidNotifications(channels: List<ChannelState>) {
    val context = LocalContext.current
    val allowed = remember(channels) { NotificationChannels.areAllowed(context) }
    LinkItem(
        R.string.android_notifications, stringResource(if (allowed) R.string.notifications_allowed else R.string.notifications_blocked),
    ) { NotificationChannels.openSettings(context, null) }
}

@Composable
fun ChannelItem(channel: ChannelState) {
    val context = LocalContext.current
    LinkItem(channel.label, stringResource(if (channel.shown) R.string.channel_on else R.string.off)) {
        NotificationChannels.openSettings(context, channel.id)
    }
}

@Composable
fun PermissionItem(permission: SitePermission, permissions: Stored<List<SitePermission>>) = ListItem(
    headlineContent = { Text(permission.host) },
    supportingContent = {
        val choice = stringResource(if (permission.allowed) R.string.allowed else R.string.blocked)
        Text("${stringResource(permission.permission.label)}: $choice")
    },
    trailingContent = {
        ActionButton(Icons.Default.Delete, R.string.delete, {
            permissions.change { forgetSitePermission(permission.host, permission.permission) }
        })
    },
    colors = clearColors(),
)

@Composable
fun DiagnosticServerItem(engine: BrowserEngine, settings: Settings) {
    val address = stored(engine, null as String?) { diagnosticsAddress() }
    SwitchItem(
        stringResource(R.string.diagnostic_server), settings.diagnosticServer,
        { on -> address.change { updateSettings(settings().copy(diagnosticServer = on)) } },
        details = address.value ?: stringResource(R.string.diagnostic_server_details),
    )
}

@Composable
fun Note(@StringRes text: Int) = Text(
    stringResource(text), Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
    style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant,
)

/** Shows the size with a text of its own while the finger moves, and changes the sites afterwards. */
@Composable
fun ZoomSlider(percent: Int, onChange: (Int) -> Unit) {
    var value by remember(percent) { mutableFloatStateOf(percent.toFloat()) }
    val shown = (value / ZOOM_STEP).roundToInt() * ZOOM_STEP
    val title = stringResource(R.string.default_zoom)
    Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(title, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
            Text("$shown%", style = MaterialTheme.typography.titleMedium.counting, color = MaterialTheme.colorScheme.primary)
        }
        Text(
            stringResource(R.string.default_zoom_details), style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        Slider(
            value, { value = it }, Modifier.semantics { contentDescription = title },
            valueRange = 50f..200f, steps = 150 / ZOOM_STEP - 1, onValueChangeFinished = { onChange(shown) },
        )
        Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceContainer) {
            Text(
                stringResource(R.string.zoom_example), Modifier.fillMaxWidth().padding(14.dp),
                fontSize = 16.sp * (shown / 100f), lineHeight = 22.sp * (shown / 100f),
            )
        }
    }
}

private const val ZOOM_STEP = 10

@Composable
fun LinkItem(@StringRes title: Int, details: String?, onClick: () -> Unit) {
    ListItem(
        headlineContent = { Text(stringResource(title)) },
        supportingContent = details?.let { { Text(it) } },
        modifier = Modifier.clickable(role = Role.Button, onClick = onClick),
        colors = clearColors(),
    )
}

/** What lies below shines through. */
@Composable
private fun clearColors() = ListItemDefaults.colors(containerColor = Color.Transparent)

// --- Search engines ---

@Composable
fun SearchEnginesScreen(engine: BrowserEngine, onBack: () -> Unit) {
    val settings by engine.settings.collectOnMainThread()
    val engines = stored(engine, emptyList<SearchEngine>()) { searchEngines() }
    var adding by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<SearchEngine?>(null) }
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
                                ActionButton(Icons.Default.Edit, R.string.edit, { editing = known })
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
        SearchEngineDialog(null, onDismiss = { adding = false }) { name, template, onFailure ->
            engines.change(onFailure, onDone = { adding = false }) { addSearchEngine(name, template) }
        }
    }
    editing?.let { known ->
        SearchEngineDialog(known, onDismiss = { editing = null }) { name, template, onFailure ->
            engines.change(onFailure, onDone = { editing = null }) { updateSearchEngine(known.name, name, template) }
        }
    }
}

@Composable
private fun SearchEngineDialog(
    known: SearchEngine?,
    onDismiss: () -> Unit,
    onSave: (String, String, onFailure: (String) -> Unit) -> Unit,
) {
    var name by remember { mutableStateOf(known?.name.orEmpty()) }
    var template by remember { mutableStateOf(known?.template.orEmpty().replace("{query}", "%s")) }
    var problem by remember { mutableStateOf<String?>(null) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(if (known == null) R.string.add_search_engine else R.string.edit_search_engine)) },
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
    val choices = LocalContext.current.applicationContext.getSharedPreferences("clear-data", Context.MODE_PRIVATE)
    var options by remember {
        mutableStateOf(
            choices.run {
                ClearOptions(
                    history = getBoolean("history", true), siteData = getBoolean("sites", true), cache = getBoolean("cache", true),
                    downloads = getBoolean("downloads", false), savedPages = getBoolean("saved", false),
                )
            },
        )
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
                    choices.edit {
                        putBoolean("history", options.history).putBoolean("sites", options.siteData).putBoolean("cache", options.cache)
                            .putBoolean("downloads", options.downloads).putBoolean("saved", options.savedPages)
                    }
                    engine.send { clearData(options) }
                },
                enabled = options.run { history || siteData || cache || downloads || savedPages },
            ) { Text(stringResource(R.string.clear)) }
        },
        dismissButton = { TextButton(onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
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

/** One of the answers to choose from. */
class Option<T>(val value: T, val label: String, val details: String?)

@Composable
fun <T> ChoiceItem(title: String, value: T, options: List<Option<T>>, enabled: Boolean, onChange: (T) -> Unit) {
    var open by remember { mutableStateOf(false) }
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(options.firstOrNull { it.value == value }?.label.orEmpty()) },
        modifier = Modifier.clickable(enabled, role = Role.DropdownList) { open = true },
        colors = clearColors(),
    )
    if (open) {
        AlertDialog(
            onDismissRequest = { open = false },
            title = { Text(title) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    options.forEach { option ->
                        val chosen = option.value == value
                        Row(
                            Modifier.fillMaxWidth().heightIn(min = 48.dp).selectable(chosen, role = Role.RadioButton) {
                                open = false
                                onChange(option.value)
                            }.padding(vertical = 4.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            RadioButton(chosen, null)
                            Column(Modifier.padding(start = 12.dp)) {
                                Text(option.label, color = MaterialTheme.colorScheme.onSurface, style = MaterialTheme.typography.bodyLarge)
                                option.details?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
                            }
                        }
                    }
                }
            },
            confirmButton = { TextButton({ open = false }) { Text(stringResource(R.string.cancel)) } },
        )
    }
}

@Composable
fun TextItem(@StringRes title: Int, value: String, onChange: (String) -> Unit) {
    var draft by remember { mutableStateOf<String?>(null) }
    ListItem(
        headlineContent = { Text(stringResource(title)) },
        supportingContent = { Text(value) },
        modifier = Modifier.clickable { draft = value },
        colors = clearColors(),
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
