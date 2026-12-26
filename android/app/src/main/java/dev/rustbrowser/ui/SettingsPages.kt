package dev.rustbrowser.ui

import android.content.res.Resources
import android.graphics.Bitmap
import android.os.Build
import androidx.annotation.StringRes
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Info
import androidx.compose.material.icons.filled.Notifications
import androidx.compose.material.icons.filled.Search
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.painterResource
import dev.rustbrowser.R
import dev.rustbrowser.device.Folders
import dev.rustbrowser.engine.BrowserEngine
import dev.rustbrowser.ffi.CookieBlocking
import dev.rustbrowser.ffi.DohMode
import dev.rustbrowser.ffi.FilterList
import dev.rustbrowser.ffi.SearchEngine
import dev.rustbrowser.ffi.Settings
import dev.rustbrowser.ffi.SitePermission
import dev.rustbrowser.ffi.Theme
import dev.rustbrowser.ffi.ToolbarPosition
import dev.rustbrowser.ffi.ToolbarShortcut
import dev.rustbrowser.ffi.TopSites

/** The address of the start page. Rust knows it by this name. */
private const val START = "about:home"

/** Offered first when the user wants an own page, and then changed to it. */
private const val DEFAULT_OWN_HOMEPAGE = "https://duckduckgo.com/"

enum class SettingsGroup(@get:StringRes val label: Int) {
    FEATURES(R.string.settings_features),
    GENERAL(R.string.settings_general),
    DISPLAY(R.string.settings_display),
    ADVANCED(R.string.settings_advanced),
}

/** The screens that the settings are spread over. One with a [parent] opens from there only. */
enum class SettingsPage(
    @get:StringRes val label: Int,
    @get:StringRes val summary: Int,
    val group: SettingsGroup,
    val parent: SettingsPage? = null,
) {
    SHIELDS(R.string.settings_shields, R.string.settings_shields_summary, SettingsGroup.FEATURES),
    FILTERS(R.string.content_filtering, R.string.content_filtering_summary, SettingsGroup.FEATURES, SHIELDS),
    SEARCH(R.string.search_engines, R.string.search_engines_summary, SettingsGroup.GENERAL),
    TABS(R.string.tabs_and_groups, R.string.tabs_and_groups_summary, SettingsGroup.GENERAL),
    HOMEPAGE(R.string.homepage, R.string.homepage_summary, SettingsGroup.GENERAL),
    NOTIFICATIONS(R.string.notifications, R.string.notifications_summary, SettingsGroup.GENERAL),
    APPEARANCE(R.string.appearance, R.string.appearance_summary, SettingsGroup.DISPLAY),
    NEW_TAB(R.string.new_tab_page, R.string.new_tab_page_summary, SettingsGroup.DISPLAY),
    MEDIA(R.string.media, R.string.media_summary, SettingsGroup.DISPLAY),
    ACCESSIBILITY(R.string.accessibility, R.string.accessibility_summary, SettingsGroup.DISPLAY),
    SITES(R.string.site_settings, R.string.site_settings_summary, SettingsGroup.ADVANCED),
    DOWNLOADS(R.string.downloads, R.string.downloads_summary, SettingsGroup.ADVANCED),
    SCRIPTS(R.string.user_content, R.string.user_content_details, SettingsGroup.ADVANCED),
    DIAGNOSTICS(R.string.diagnostics_and_about, R.string.diagnostics_and_about_summary, SettingsGroup.ADVANCED),
}

val SettingsPage.icon: Painter
    @Composable get() = when (this) {
        SettingsPage.SHIELDS -> painterResource(R.drawable.ic_shield)
        SettingsPage.FILTERS -> painterResource(R.drawable.ic_filter)
        SettingsPage.SEARCH -> rememberVectorPainter(Icons.Default.Search)
        SettingsPage.TABS -> painterResource(R.drawable.ic_tab)
        SettingsPage.HOMEPAGE -> rememberVectorPainter(Icons.Default.Home)
        SettingsPage.NOTIFICATIONS -> rememberVectorPainter(Icons.Default.Notifications)
        SettingsPage.APPEARANCE -> painterResource(R.drawable.ic_palette)
        SettingsPage.NEW_TAB -> painterResource(R.drawable.ic_image)
        SettingsPage.MEDIA -> painterResource(R.drawable.ic_video)
        SettingsPage.ACCESSIBILITY -> painterResource(R.drawable.ic_accessibility)
        SettingsPage.SITES -> painterResource(R.drawable.ic_site)
        SettingsPage.DOWNLOADS -> painterResource(R.drawable.ic_download)
        SettingsPage.SCRIPTS -> painterResource(R.drawable.ic_code)
        SettingsPage.DIAGNOSTICS -> rememberVectorPainter(Icons.Default.Info)
    }

/** One line of a settings screen. The search finds it by its [title] and [details]. */
class SettingRow(
    val title: String,
    val details: String? = null,
    val isHeading: Boolean = false,
    val content: @Composable () -> Unit,
)

/** What the rows need besides the settings themselves. */
@Stable
class SettingsTools(
    val engine: BrowserEngine,
    val resources: Resources,
    val engines: List<SearchEngine>,
    val lists: List<FilterList>,
    val permissions: Stored<List<SitePermission>>,
    val notifications: List<ChannelState>,
    val picture: Bitmap?,
    val onPickPicture: () -> Unit,
    val onRemovePicture: () -> Unit,
    val onPickFolder: () -> Unit,
    val onShow: (Screen) -> Unit,
    val onOpen: (SettingsPage) -> Unit,
    val onClearData: () -> Unit,
    val onLockPrivateTabs: (Boolean) -> Unit,
    val onListsUpdated: () -> Unit,
) {
    // Reads the settings again, so that two quick changes cannot undo each other.
    fun change(edit: Settings.() -> Settings) = engine.change { updateSettings(settings().edit()) }
}

/** What Android lets the app show, for one kind of notification. */
data class ChannelState(val id: String, @get:StringRes val label: Int, val shown: Boolean)

/** Collects the rows of a screen, so that they can be searched without being shown. */
class SettingRows(private val settings: Settings, private val tools: SettingsTools) {
    val rows = mutableListOf<SettingRow>()

    private fun text(@StringRes id: Int) = tools.resources.getString(id)

    fun heading(@StringRes title: Int) {
        rows += SettingRow(text(title), isHeading = true) { Section(title) }
    }

    fun custom(@StringRes title: Int, @StringRes details: Int? = null, content: @Composable () -> Unit) {
        rows += SettingRow(text(title), details?.let(::text), content = content)
    }

    fun switch(
        @StringRes title: Int,
        value: Boolean,
        @StringRes details: Int? = null,
        enabled: Boolean = true,
        onChange: ((Boolean) -> Unit)? = null,
        edit: Settings.(Boolean) -> Settings = { this },
    ) {
        val (name, more) = text(title) to details?.let(::text)
        rows += SettingRow(name, more) {
            SwitchItem(name, value, onChange ?: { on -> tools.change { edit(on) } }, enabled, more)
        }
    }

    fun <T> choice(
        @StringRes title: Int,
        value: T,
        options: List<Option<T>>,
        enabled: Boolean = true,
        edit: Settings.(T) -> Settings,
    ) {
        val name = text(title)
        // Someone who looks for "Black" wants the row about the theme.
        rows += SettingRow(name, options.joinToString { it.label }) {
            ChoiceItem(name, value, options, enabled) { tools.change { edit(it) } }
        }
    }

    fun <T> option(value: T, @StringRes label: Int, @StringRes details: Int? = null) = Option(value, text(label), details?.let(::text))

    fun link(@StringRes title: Int, details: String? = null, onClick: () -> Unit) {
        rows += SettingRow(text(title), details) { LinkItem(title, details, onClick) }
    }

    fun field(@StringRes title: Int, value: String, edit: Settings.(String) -> Settings) {
        rows += SettingRow(text(title), value) { TextItem(title, value) { tools.change { edit(it) } } }
    }

    fun plural(@androidx.annotation.PluralsRes id: Int, count: Int) = tools.resources.getQuantityString(id, count, count)

    fun of(page: SettingsPage): SettingRows = apply {
        when (page) {
            SettingsPage.SHIELDS -> shields()
            SettingsPage.FILTERS -> filters()
            SettingsPage.SEARCH -> search()
            SettingsPage.TABS -> tabs()
            SettingsPage.HOMEPAGE -> homepage()
            SettingsPage.NOTIFICATIONS -> notifications()
            SettingsPage.APPEARANCE -> appearance()
            SettingsPage.NEW_TAB -> newTab()
            SettingsPage.MEDIA -> media()
            SettingsPage.ACCESSIBILITY -> accessibility()
            SettingsPage.SITES -> sites()
            SettingsPage.DOWNLOADS -> downloads()
            SettingsPage.SCRIPTS -> scripts()
            SettingsPage.DIAGNOSTICS -> diagnostics()
        }
    }

    private enum class Level { OFF, STANDARD, STRICT }

    private fun level(on: Boolean, strict: Boolean) = if (!on) Level.OFF else if (strict) Level.STRICT else Level.STANDARD

    private fun shields() {
        heading(R.string.shields)
        choice(
            R.string.trackers_and_ads, level(settings.blockAds, settings.aggressiveBlocking),
            listOf(
                option(Level.STRICT, R.string.blocking_aggressive, R.string.blocking_aggressive_details),
                option(Level.STANDARD, R.string.blocking_standard, R.string.blocking_standard_details),
                option(Level.OFF, R.string.blocking_off, R.string.blocking_off_details),
            ),
        ) { copy(blockAds = it != Level.OFF, aggressiveBlocking = it == Level.STRICT) }
        choice(
            R.string.https_upgrade, level(settings.httpsOnly, settings.httpsStrict),
            listOf(
                option(Level.STRICT, R.string.https_strict, R.string.https_strict_details),
                option(Level.STANDARD, R.string.blocking_standard, R.string.https_standard_details),
                option(Level.OFF, R.string.off, R.string.https_off_details),
            ),
        ) { copy(httpsOnly = it != Level.OFF, httpsStrict = it == Level.STRICT) }
        switch(R.string.block_scripts, settings.blockScripts, R.string.block_scripts_details) { copy(blockScripts = it) }
        switch(R.string.block_fingerprinting, settings.blockFingerprinting, R.string.block_fingerprinting_details) {
            copy(blockFingerprinting = it)
        }
        cookies()
        switch(R.string.forget_sites, settings.forgetSites, R.string.forget_sites_details) { copy(forgetSites = it) }
        switch(R.string.strip_tracking, settings.stripTracking, R.string.strip_tracking_details) { copy(stripTracking = it) }
        link(R.string.content_filtering, text(R.string.content_filtering_summary)) { tools.onOpen(SettingsPage.FILTERS) }

        heading(R.string.privacy)
        choice(
            R.string.private_dns, settings.dohMode,
            listOf(
                option(DohMode.OFF, R.string.dns_off),
                option(DohMode.OPPORTUNISTIC, R.string.dns_opportunistic),
                option(DohMode.STRICT, R.string.dns_strict),
            ),
        ) { copy(dohMode = it) }
        if (settings.dohMode != DohMode.OFF) field(R.string.dns_server, settings.dohEndpoint) { copy(dohEndpoint = it) }
        switch(R.string.global_privacy_control, settings.globalPrivacyControl, R.string.global_privacy_control_details) {
            copy(globalPrivacyControl = it)
        }
        switch(R.string.private_screenshots, settings.privateScreenshotsBlocked, R.string.private_screenshots_details) {
            copy(privateScreenshotsBlocked = it)
        }
        switch(
            R.string.lock_private_tabs, settings.lockPrivateTabs, R.string.lock_private_tabs_details,
            onChange = tools.onLockPrivateTabs,
        )
        switch(R.string.save_history, settings.saveHistory) { copy(saveHistory = it) }
        switch(R.string.close_tabs_on_exit, settings.closeTabsOnExit, R.string.close_tabs_on_exit_details) {
            copy(closeTabsOnExit = it)
        }
        link(R.string.clear_browsing_data, text(R.string.clear_browsing_data_details), tools.onClearData)
    }

    private fun cookies() = choice(
        R.string.block_cookies, settings.blockCookies,
        listOf(
            option(CookieBlocking.ALL, R.string.cookies_all, R.string.cookies_all_details),
            option(CookieBlocking.CROSS_SITE, R.string.cookies_cross_site, R.string.cookies_cross_site_details),
            option(CookieBlocking.OFF, R.string.off, R.string.cookies_off_details),
        ),
    ) { copy(blockCookies = it) }

    private fun filters() {
        custom(R.string.update_filters, R.string.update_filters_details) { UpdateItem(tools.engine, tools.onListsUpdated) }
        switch(R.string.block_annoyances, settings.blockAnnoyances, R.string.block_annoyances_details, settings.blockAds) {
            copy(blockAnnoyances = it)
        }
        heading(R.string.filter_lists)
        for (list in KnownList.entries) {
            val state = tools.lists.firstOrNull { it.name == list.id }
            rows += SettingRow(list.title, text(list.details)) { FilterListItem(list.title, text(list.details), state, list.id, settings, tools) }
        }
        heading(R.string.custom_lists)
        for (url in settings.customLists) {
            val state = tools.lists.firstOrNull { it.customUrl == url }
            rows += SettingRow(url) { CustomListItem(url, state, settings, tools) }
        }
        custom(R.string.add_custom_list, R.string.add_custom_list_details) { AddListItem(tools) }
    }

    private fun search() {
        link(R.string.search_engine, settings.searchName) { tools.onShow(Screen.SEARCH_ENGINES) }
        val same = Option<String?>(null, text(R.string.same_search_engine), null)
        choice(
            R.string.private_search_engine, settings.privateSearchName,
            listOf(same) + tools.engines.map { Option<String?>(it.name, it.name, null) },
        ) { copy(privateSearchName = it) }
        switch(R.string.search_suggestions, settings.searchSuggestions, R.string.search_suggestions_details) {
            copy(searchSuggestions = it)
        }
        link(R.string.custom_search_engines, text(R.string.custom_search_engines_details)) { tools.onShow(Screen.SEARCH_ENGINES) }
    }

    private fun tabs() {
        switch(R.string.tab_groups_enabled, settings.tabGroups, R.string.tab_groups_details) { copy(tabGroups = it) }
        switch(
            R.string.links_stay_in_group, settings.linksStayInGroup, R.string.links_stay_in_group_details, settings.tabGroups,
        ) { copy(linksStayInGroup = it) }
        choice(
            R.string.archive_tabs, settings.archiveDays,
            (listOf(0u, 7u, 14u, 30u) + settings.archiveDays).distinct()
                .map { Option(it, if (it == 0u) text(R.string.never) else plural(R.plurals.after_days, it.toInt()), null) },
        ) { copy(archiveDays = it) }
        switch(R.string.offer_undo, settings.offerUndo, R.string.offer_undo_details) { copy(offerUndo = it) }
        choice(
            R.string.tab_view, settings.tabsAsList,
            listOf(option(false, R.string.tabs_grid), option(true, R.string.tabs_list)),
        ) { copy(tabsAsList = it) }
        switch(R.string.restore_session, settings.restoreSession) { copy(restoreSession = it) }
        choice(
            R.string.live_tabs, settings.maxLiveTabs,
            (listOf(2u, 4u, 8u, 16u, 32u) + settings.maxLiveTabs).distinct().sorted().map { Option(it, "$it", null) },
        ) { copy(maxLiveTabs = it) }
    }

    private fun homepage() {
        switch(R.string.home_button, settings.homeButton, R.string.home_button_details) { copy(homeButton = it) }
        val own = settings.homepage != START
        switch(R.string.own_homepage, own, R.string.own_homepage_details) { copy(homepage = if (it) DEFAULT_OWN_HOMEPAGE else START) }
        if (own) field(R.string.homepage_address, settings.homepage) { copy(homepage = it) }
    }

    private fun notifications() {
        custom(R.string.android_notifications, R.string.notifications_summary) { AndroidNotifications(tools.notifications) }
        for (channel in tools.notifications) {
            custom(channel.label) { ChannelItem(channel) }
        }
    }

    private fun appearance() {
        choice(
            R.string.theme, settings.theme,
            listOf(
                option(Theme.SYSTEM, R.string.theme_system), option(Theme.LIGHT, R.string.theme_light),
                option(Theme.DARK, R.string.theme_dark), option(Theme.AMOLED, R.string.theme_amoled),
            ),
        ) { copy(theme = it) }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            switch(R.string.dynamic_colors, settings.dynamicColors, R.string.dynamic_colors_details) { copy(dynamicColors = it) }
        }
        choice(
            R.string.toolbar_position, settings.toolbarPosition,
            listOf(option(ToolbarPosition.TOP, R.string.top), option(ToolbarPosition.BOTTOM, R.string.bottom)),
        ) { copy(toolbarPosition = it) }
        switch(R.string.bottom_toolbar, settings.bottomToolbar, R.string.bottom_toolbar_details) { copy(bottomToolbar = it) }
        switch(R.string.pin_navigation, settings.pinNavigation, R.string.pin_navigation_details, settings.bottomToolbar) {
            copy(pinNavigation = it)
        }
        choice(R.string.toolbar_shortcut, settings.toolbarShortcut, ToolbarShortcut.entries.map { option(it, it.label) }) {
            copy(toolbarShortcut = it)
        }
        switch(R.string.hide_toolbar, settings.hideToolbar, R.string.hide_toolbar_details) { copy(hideToolbar = it) }
        link(R.string.customize_menu, text(R.string.customize_menu_details)) { tools.onShow(Screen.MENU_ENTRIES) }
        switch(R.string.force_dark, settings.forceDark, R.string.force_dark_details) { copy(forceDark = it) }
    }

    private fun newTab() {
        custom(R.string.background_images, R.string.background_images_details) {
            Section(R.string.background_images)
            BackgroundChoice(settings, tools.picture, tools::change, tools.onPickPicture, tools.onRemovePicture)
        }
        switch(R.string.show_statistics, settings.showStatistics, R.string.show_statistics_details) { copy(showStatistics = it) }
        choice(R.string.top_sites, settings.topSites, TopSites.entries.map { option(it, it.label) }) { copy(topSites = it) }
        choice(
            R.string.fresh_start, settings.freshStartMinutes,
            (listOf(0u, 5u, 60u, 240u, 720u) + settings.freshStartMinutes).distinct().map { Option(it, idleTime(it.toInt()), null) },
        ) { copy(freshStartMinutes = it) }
    }

    private fun idleTime(minutes: Int) = when {
        minutes == 0 -> text(R.string.never)
        minutes % 60 == 0 -> plural(R.plurals.after_hours, minutes / 60)
        else -> plural(R.plurals.after_minutes, minutes)
    }

    private fun media() {
        switch(R.string.background_playback, settings.backgroundPlayback, R.string.background_playback_details) {
            copy(backgroundPlayback = it)
        }
        switch(R.string.picture_in_picture, settings.pictureInPicture, R.string.picture_in_picture_details) {
            copy(pictureInPicture = it)
        }
        switch(R.string.protected_media, settings.protectedMedia, R.string.protected_media_details) { copy(protectedMedia = it) }
        heading(R.string.youtube)
        switch(R.string.hide_shorts, settings.hideShorts) { copy(hideShorts = it) }
        switch(R.string.hide_promoted, settings.hidePromoted) { copy(hidePromoted = it) }
        switch(R.string.hide_members_only, settings.hideMembersOnly) { copy(hideMembersOnly = it) }
    }

    private fun accessibility() {
        custom(R.string.default_zoom, R.string.default_zoom_details) {
            ZoomSlider(settings.defaultZoom.toInt()) { tools.change { copy(defaultZoom = it.toUInt()) } }
        }
        switch(R.string.force_zoom, settings.forceZoom, R.string.force_zoom_details) { copy(forceZoom = it) }
        switch(R.string.offer_reader, settings.offerReader, R.string.offer_reader_details) { copy(offerReader = it) }
        switch(R.string.pull_to_refresh, settings.pullToRefresh, R.string.pull_to_refresh_details) { copy(pullToRefresh = it) }
    }

    private fun sites() {
        heading(R.string.sites_may)
        switch(R.string.location, !settings.blockLocation, R.string.location_details) { copy(blockLocation = !it) }
        switch(R.string.camera, !settings.blockCamera, R.string.camera_details) { copy(blockCamera = !it) }
        switch(R.string.microphone, !settings.blockMicrophone, R.string.microphone_details) { copy(blockMicrophone = !it) }
        switch(R.string.site_notifications_setting, !settings.blockNotifications, R.string.site_notifications_details) {
            copy(blockNotifications = !it)
        }
        switch(R.string.javascript, !settings.blockScripts, R.string.javascript_details) { copy(blockScripts = !it) }
        switch(R.string.popups, !settings.blockPopups, R.string.popups_details) { copy(blockPopups = !it) }
        switch(R.string.external_apps, settings.openExternalApps, R.string.external_apps_details) { copy(openExternalApps = it) }
        cookies()
        heading(R.string.site_permissions)
        val permissions = tools.permissions.value
        if (permissions.isEmpty()) custom(R.string.no_site_permissions) { Note(R.string.no_site_permissions) }
        for (permission in permissions) {
            rows += SettingRow(permission.host, text(permission.permission.label)) { PermissionItem(permission, tools.permissions) }
        }
    }

    private fun downloads() {
        val folder = settings.downloadFolder
        link(R.string.download_folder, folder?.let(Folders::nameOf) ?: text(R.string.usual_folder), tools.onPickFolder)
        if (folder != null) link(R.string.use_usual_folder) { tools.change { copy(downloadFolder = null) } }
        switch(R.string.ask_where_to_save, settings.askWhereToSave, R.string.ask_where_to_save_details) { copy(askWhereToSave = it) }
        choice(
            R.string.parallel_downloads, settings.parallelDownloads, (1u..6u).map { Option(it, "$it", null) },
        ) { copy(parallelDownloads = it) }
        custom(R.string.background_downloads) { Note(R.string.background_downloads) }
    }

    private fun scripts() = link(R.string.user_content, text(R.string.user_content_details)) { tools.onShow(Screen.USER_CONTENT) }

    private fun diagnostics() {
        heading(R.string.diagnostics)
        link(R.string.network_check, "about:net") { tools.onShow(Screen.NETWORK) }
        link(R.string.performance, "about:perf") { tools.onShow(Screen.PERFORMANCE) }
        link(R.string.adblock, "about:adblock") { tools.onShow(Screen.ADBLOCK) }
        link(R.string.crash_reports, text(R.string.crash_reports_summary)) { tools.onShow(Screen.CRASH_REPORTS) }
        switch(R.string.developer_tools, settings.developerTools, R.string.developer_tools_details) {
            copy(developerTools = it, diagnosticServer = it && diagnosticServer)
        }
        if (settings.developerTools) {
            link(R.string.inspector, "about:inspector") { tools.onShow(Screen.INSPECTOR) }
            custom(R.string.diagnostic_server, R.string.diagnostic_server_details) { DiagnosticServerItem(tools.engine, settings) }
        }
        heading(R.string.about)
        link(R.string.version, "about:version") { tools.onShow(Screen.ABOUT) }
    }
}

/** The lists that come with the app, by the names that everybody knows them by. */
enum class KnownList(val id: String, val title: String, @get:StringRes val details: Int) {
    EASYLIST("easylist", "EasyList", R.string.list_easylist),
    EASYPRIVACY("easyprivacy", "EasyPrivacy", R.string.list_easyprivacy),
    UBLOCK("ubo-filters", "uBlock filters", R.string.list_ublock),
    QUICK_FIXES("ubo-quick-fixes", "uBlock Quick Fixes", R.string.list_quick_fixes),
    PRIVACY("ubo-privacy", "uBlock Privacy", R.string.list_privacy),
    UNBREAK("ubo-unbreak", "uBlock Unbreak", R.string.list_unbreak),
    ADGUARD("adguard-mobile", "AdGuard Mobile Ads", R.string.list_adguard),
    POPUPS("adguard-popups", "AdGuard Popups", R.string.list_popups),
    APP_BANNERS("adguard-app-banners", "AdGuard Mobile App Banners", R.string.list_app_banners),
    ANNOYANCES("ubo-annoyances", "uBlock Annoyances", R.string.list_annoyances),
}
