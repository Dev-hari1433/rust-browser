//! What Kotlin and Rust tell each other, apart from the engine: see `port`.

use browser_core as core;
use browser_engine as engine;
use browser_net as net;
use browser_storage as storage;

pub use browser_core::{
    AppFacts, EngineEvent as PageEvent, LoadError, NetworkFacts as NetworkState,
};

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum BrowserError {
    #[error("the browser could not be started: {0}")]
    Start(String),
    /// The message is meant for the user.
    #[error("{0}")]
    Invalid(String),
    #[error("could not read or write the data: {0}")]
    Storage(String),
    #[error("{0}")]
    Network(String),
}

impl BrowserError {
    pub(crate) fn start(error: impl ToString) -> Self {
        Self::Start(error.to_string())
    }
}

impl From<core::ConfigError> for BrowserError {
    fn from(error: core::ConfigError) -> Self {
        match error {
            core::ConfigError::Invalid { reason, .. } => Self::Invalid(reason),
            other => Self::Storage(other.to_string()),
        }
    }
}

impl From<storage::StorageError> for BrowserError {
    fn from(error: storage::StorageError) -> Self {
        Self::Storage(error.to_string())
    }
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct BrowserOptions {
    /// Private directory for the configuration, session and site data.
    pub data_dir: String,
    /// How long ago Android started the app, to measure the whole start.
    pub millis_since_launch: u32,
    /// Such as `GeckoView 162.0`.
    pub engine_version: String,
}

/// Mirrors an enum of another crate, which UniFFI cannot export.
macro_rules! mirror {
    ($(#[$meta:meta])* $name:ident <=> $other:path { $($variant:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
        pub enum $name { $($variant),+ }

        impl From<$other> for $name {
            fn from(value: $other) -> Self {
                use $other as Other;
                match value { $(Other::$variant => Self::$variant),+ }
            }
        }

        impl From<$name> for $other {
            fn from(value: $name) -> Self {
                match value { $($name::$variant => Self::$variant),+ }
            }
        }
    };
}

mirror!(Security <=> core::Security {
    None, Insecure, Secure, CertificateError, CertificateBypassed
});
mirror!(DohMode <=> core::DohMode { Off, Opportunistic, Strict });
mirror!(ToolbarPosition <=> core::ToolbarPosition { Top, Bottom });
mirror!(Theme <=> core::Theme { System, Light, Dark, Amoled });
mirror!(Blocking <=> core::Blocking { Off, Standard, Aggressive });
mirror!(ToolbarShortcut <=> core::ToolbarShortcut { Off, NewTab, Share, Bookmark, Voice });
mirror!(CookieBlocking <=> core::CookieBlocking { Off, CrossSite, All });
mirror!(TopSites <=> core::TopSites { Off, Favorites, Frequent });
mirror!(Permission <=> engine::Permission {
    Geolocation, Camera, Microphone, CameraAndMicrophone, Notifications
});
mirror!(DateKind <=> engine::DateKind { Date, Time, DateTime, Month, Week });
mirror!(DownloadState <=> core::DownloadState {
    Queued, Running, Paused, Failed, Finished, Saved
});
mirror!(SuggestionKind <=> storage::SuggestionKind { Bookmark, History });
mirror!(UserContentKind <=> storage::UserContentKind { Script, Style });
mirror!(ConsoleLevel <=> engine::ConsoleLevel { Debug, Info, Warning, Error });
mirror!(RequestOutcome <=> net::RequestOutcome {
    Allowed, Blocked, Upgraded, PrivateNetwork, Cleaned
});

impl Permission {
    const ALL: [Self; 5] = [
        Self::Geolocation,
        Self::Camera,
        Self::Microphone,
        Self::CameraAndMicrophone,
        Self::Notifications,
    ];

    /// How the choice is stored; must never change.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Geolocation => "geolocation",
            Self::Camera => "camera",
            Self::Microphone => "microphone",
            Self::CameraAndMicrophone => "camera+microphone",
            Self::Notifications => "notifications",
        }
    }

    pub(crate) fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|permission| permission.key() == key)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum LoadState {
    Blank,
    Loading,
    Interactive,
    Complete,
    Crashed,
}

impl From<core::TabState> for LoadState {
    fn from(state: core::TabState) -> Self {
        match state {
            // Closed tabs are removed before anything can look at them.
            core::TabState::Blank | core::TabState::Closed => Self::Blank,
            core::TabState::Loading => Self::Loading,
            core::TabState::Interactive => Self::Interactive,
            core::TabState::Complete => Self::Complete,
            core::TabState::Crashed => Self::Crashed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TabInfo {
    pub id: u64,
    /// `None` for a new tab.
    pub url: Option<String>,
    pub title: Option<String>,
    /// For the address bar and for errors.
    pub host: String,
    /// The part of the host in the address that says whose site it is.
    pub domain: String,
    pub state: LoadState,
    /// Whether to show the progress bar and offer Stop instead of Reload.
    pub loading: bool,
    /// The page has shown nothing for a long time.
    pub slow: bool,
    /// Why there is no page.
    pub error: Option<LoadError>,
    /// The page is shown, but the server called it an error.
    pub http_error: Option<u16>,
    /// The error might not be there without encryption, which the user can choose.
    pub can_go_insecure: bool,
    /// From 0 to 100.
    pub progress: u8,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub private: bool,
    pub desktop_mode: bool,
    pub zoom_percent: u32,
    /// Whether ads and trackers are blocked on this site.
    pub shield_enabled: bool,
    pub shields: ShieldChoices,
    pub blocked_on_page: u32,
    pub security: Security,
    pub reader_active: bool,
    pub bookmarked: bool,
    /// Show the start page instead of the page.
    pub home: bool,
    /// This is a saved copy. Reloading gets the page itself.
    pub offline: bool,
    /// Whether going back closes the tab, because another one opened it.
    pub closes_on_back: bool,
}

/// What is blocked on a site: its own choices, and for the rest the general ones.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ShieldChoices {
    /// If not, only `https_upgrade` still applies.
    pub up: bool,
    pub blocking: Blocking,
    pub https_upgrade: bool,
    pub block_scripts: bool,
    pub block_fingerprinting: bool,
    pub block_notices: bool,
}

impl ShieldChoices {
    pub(crate) fn new(site: storage::SiteSettings, config: &core::BrowserConfig) -> Self {
        let blocking = site.blocking.map(|blocking| match blocking {
            storage::SiteBlocking::Off => core::Blocking::Off,
            storage::SiteBlocking::Standard => core::Blocking::Standard,
            storage::SiteBlocking::Aggressive => core::Blocking::Aggressive,
        });
        Self {
            up: !site.shield_exempt,
            blocking: blocking.unwrap_or(config.blocking()).into(),
            https_upgrade: site.https_upgrade.unwrap_or(config.https_only),
            block_scripts: if config.block_scripts {
                !site.allow_scripts
            } else {
                site.block_scripts
            },
            block_fingerprinting: config.block_fingerprinting && !site.allow_fingerprinting,
            block_notices: site.block_notices.unwrap_or(config.block_annoyances),
        }
    }

    /// Keeps only what differs from the general choices, so that a site follows them in
    /// everything else.
    pub(crate) fn apply_to(self, site: &mut storage::SiteSettings, config: &core::BrowserConfig) {
        let blocking = match self.blocking {
            Blocking::Off => storage::SiteBlocking::Off,
            Blocking::Standard => storage::SiteBlocking::Standard,
            Blocking::Aggressive => storage::SiteBlocking::Aggressive,
        };
        site.shield_exempt = !self.up;
        site.blocking = (self.blocking != config.blocking().into()).then_some(blocking);
        site.https_upgrade =
            (self.https_upgrade != config.https_only).then_some(self.https_upgrade);
        if config.block_scripts {
            site.allow_scripts = !self.block_scripts;
        } else {
            site.block_scripts = self.block_scripts;
        }
        if config.block_fingerprinting {
            site.allow_fingerprinting = !self.block_fingerprinting;
        }
        site.block_notices =
            (self.block_notices != config.block_annoyances).then_some(self.block_notices);
    }
}

/// A tab as the tab switcher shows it.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TabSummary {
    pub id: u64,
    /// The `TabGroup` it is in.
    pub group: Option<u64>,
    pub title: Option<String>,
    pub url: Option<String>,
    pub private: bool,
    pub hibernated: bool,
    /// Shows the start page.
    pub home: bool,
    /// Goes up with every new thumbnail; 0 means there is none.
    pub thumbnail_version: u32,
}

impl From<&core::Tab> for TabSummary {
    fn from(tab: &core::Tab) -> Self {
        Self {
            id: tab.id().0,
            group: tab.group().map(|group| group.0),
            title: tab.title().map(str::to_owned),
            url: tab.url().map(ToString::to_string),
            private: tab.is_private(),
            hibernated: tab.is_hibernated(),
            home: tab.shows_home(),
            thumbnail_version: tab.details().thumbnail_version,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TabGroup {
    pub id: u64,
    /// May be empty.
    pub name: String,
    /// From 0 to 7.
    pub color: u8,
    pub private: bool,
}

impl From<&core::TabGroup> for TabGroup {
    fn from(group: &core::TabGroup) -> Self {
        Self {
            id: group.id.0,
            name: group.name.clone(),
            color: group.color,
            private: group.private,
        }
    }
}

/// A tab that can be opened again.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ClosedTab {
    pub id: u64,
    pub title: Option<String>,
    pub url: String,
    /// The browser put it away because nobody had used it for a long time.
    pub archived: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct FindState {
    /// Counts from 1; 0 if nothing was found.
    pub current: u32,
    pub total: u32,
}

/// Everything the UI draws. Always complete, so a missed update is harmless.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct BrowserState {
    pub active_tab: Option<TabInfo>,
    pub tabs: Vec<TabSummary>,
    /// Those with open tabs.
    pub groups: Vec<TabGroup>,
    pub can_undo_close: bool,
    /// Requests stopped since launch.
    pub blocked_requests: u64,
    /// Ads and trackers stopped since the installation, except in private tabs.
    pub blocked_total: u64,
    /// A rough guess at what they would have taken to load.
    pub saved_bytes: u64,
    /// The same for the time.
    pub saved_millis: u64,
    /// Set while a search in the page is under way and has a result.
    pub find: Option<FindState>,
}

/// Something the user has to answer, with `Browser.answer_prompt`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Prompt {
    pub id: u64,
    /// The site that asks.
    pub host: Option<String>,
    pub private: bool,
    pub kind: PromptKind,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PromptKind {
    Alert {
        message: String,
    },
    Confirm {
        message: String,
    },
    Input {
        message: String,
        default_text: String,
    },
    Select {
        options: Vec<SelectOption>,
        selected: Vec<u32>,
        multiple: bool,
    },
    File {
        /// Such as `image/*` or `.pdf`. Empty if every file is welcome.
        types: Vec<String>,
        multiple: bool,
        /// The page wants a photo or recording that is made now.
        capture: bool,
    },
    /// The answer is a text in the format of an HTML input of this kind, or empty.
    Date {
        kind: DateKind,
        default_text: String,
    },
    /// The answer is a text like `#rrggbb`.
    Color {
        default_text: String,
    },
    /// The page has changes that would be lost. `Accept` leaves it.
    LeavePage,
    Permission {
        permission: Permission,
    },
    /// The app does what the user picks with its other functions, and always answers with
    /// `Dismiss`.
    ContextMenu {
        link: Option<String>,
        image: Option<String>,
    },
    SignIn {
        server: String,
        /// The last answer was wrong.
        again: bool,
    },
    /// A link for another app. `Accept` means that the app opens it itself.
    ExternalLink {
        url: String,
        scheme: String,
        /// What to show the user: a phone number, for example.
        target: String,
        /// Page to open if no app can handle the link.
        fallback: Option<String>,
    },
    /// Where to put a download, if the user wants to be asked. The answer is `Save`.
    SaveFile {
        file_name: String,
        total: Option<u64>,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SelectOption {
    pub id: u32,
    pub label: String,
    pub group: Option<String>,
    pub disabled: bool,
}

impl From<engine::Prompt> for PromptKind {
    fn from(prompt: engine::Prompt) -> Self {
        use engine::Prompt;
        match prompt {
            Prompt::Alert { message } => Self::Alert { message },
            Prompt::Confirm { message } => Self::Confirm { message },
            Prompt::Input { message, default } => Self::Input { message, default_text: default },
            Prompt::Select { options, selected, multiple } => Self::Select {
                options: options
                    .into_iter()
                    .map(|option| SelectOption {
                        id: option.id,
                        label: option.label,
                        group: option.group,
                        disabled: option.disabled,
                    })
                    .collect(),
                selected,
                multiple,
            },
            Prompt::File { types, multiple, capture } => Self::File { types, multiple, capture },
            Prompt::Date { kind, default } => {
                Self::Date { kind: kind.into(), default_text: default }
            }
            Prompt::Color { default } => Self::Color { default_text: default },
            Prompt::LeavePage => Self::LeavePage,
            Prompt::Permission(permission) => Self::Permission { permission: permission.into() },
            Prompt::ContextMenu { link, image } => {
                Self::ContextMenu { link: link.map(String::from), image: image.map(String::from) }
            }
            Prompt::SignIn { host, again } => Self::SignIn { server: host, again },
        }
    }
}

/// An answer that does not fit the prompt counts as `Dismiss`.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum PromptAnswer {
    Dismiss,
    Accept,
    Text {
        text: String,
    },
    Options {
        ids: Vec<u32>,
    },
    /// Android's addresses of the files.
    Files {
        uris: Vec<String>,
    },
    Permission {
        allow: bool,
        remember: bool,
    },
    SignIn {
        user: String,
        password: String,
    },
    Save {
        file_name: String,
        /// Android's address of the folder. `None` for the one in the settings.
        folder: Option<String>,
    },
}

impl From<PromptAnswer> for engine::PromptAnswer {
    fn from(answer: PromptAnswer) -> Self {
        match answer {
            PromptAnswer::Dismiss => Self::Dismiss,
            PromptAnswer::Accept => Self::Accept,
            PromptAnswer::Text { text } => Self::Text(text),
            PromptAnswer::Options { ids } => Self::Options(ids),
            PromptAnswer::Files { uris } => Self::Files(uris),
            PromptAnswer::Permission { allow, .. } => Self::Allow(allow),
            PromptAnswer::SignIn { user, password } => Self::SignIn { user, password },
            // Only the browser itself asks for this.
            PromptAnswer::Save { .. } => Self::Dismiss,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Settings {
    pub homepage: String,
    pub search_name: String,
    /// URL with `{query}` where the search terms go.
    pub search_template: String,
    /// Asks the search engine for suggestions while the user types.
    pub search_suggestions: bool,
    pub https_only: bool,
    pub global_privacy_control: bool,
    pub block_ads: bool,
    /// Strict blocking, which can break pages. Only together with `block_ads`.
    pub aggressive_blocking: bool,
    /// Gives pages less exact answers about this device.
    pub block_fingerprinting: bool,
    /// Cookie notices too. Only together with `block_ads`.
    pub block_annoyances: bool,
    /// Removes click identifiers from the addresses of pages.
    pub strip_tracking: bool,
    pub restore_session: bool,
    pub save_history: bool,
    pub doh_mode: DohMode,
    pub doh_endpoint: String,
    pub toolbar_position: ToolbarPosition,
    pub theme: Theme,
    pub force_dark: bool,
    /// Colours from the wallpaper of the phone, on Android 12 and later.
    pub dynamic_colors: bool,
    /// The toolbar slides away while the page scrolls down.
    pub hide_toolbar: bool,
    /// What was blocked, on the start page.
    pub show_statistics: bool,
    /// Videos keep playing when the app is in the background.
    pub background_playback: bool,
    /// These three only change YouTube.
    pub hide_shorts: bool,
    pub hide_promoted: bool,
    pub hide_members_only: bool,
    pub max_live_tabs: u32,
    /// Records requests and console messages, in memory only.
    pub developer_tools: bool,
    /// Answers at `Browser.diagnostics_address`.
    pub diagnostic_server: bool,
    /// One of `Browser.search_engines` for private tabs. `None` for the same as elsewhere.
    pub private_search_name: Option<String>,
    /// Asks before a page is loaded without encryption. Only together with `https_only`.
    pub https_strict: bool,
    /// Pages run no scripts, except where the user allows them.
    pub block_scripts: bool,
    pub block_cookies: CookieBlocking,
    /// Deletes what a site stored when its last tab is closed.
    pub forget_sites: bool,
    /// Names of filter lists that are not used.
    pub disabled_lists: Vec<String>,
    /// Addresses of filter lists that the user added.
    pub custom_lists: Vec<String>,
    pub block_popups: bool,
    /// Offers to open links in other apps.
    pub open_external_apps: bool,
    /// Never ask for these on behalf of a site.
    pub block_location: bool,
    pub block_camera: bool,
    pub block_microphone: bool,
    pub block_notifications: bool,
    pub private_screenshots_blocked: bool,
    /// Asks for the screen lock before private tabs are shown again.
    pub lock_private_tabs: bool,
    pub close_tabs_on_exit: bool,
    /// The row of buttons at the bottom.
    pub bottom_toolbar: bool,
    /// Back and Forward in that row.
    pub pin_navigation: bool,
    pub home_button: bool,
    pub toolbar_shortcut: ToolbarShortcut,
    /// Names of entries, in the order the user gave them.
    pub menu_order: Vec<String>,
    pub menu_hidden: Vec<String>,
    /// The name of a picture, `random`, `own` or `none`.
    pub wallpaper: String,
    pub top_sites: TopSites,
    /// Hosts that are not shown among the frequent sites.
    pub hidden_top_sites: Vec<String>,
    /// Shows the start page after so many minutes away; 0 for never.
    pub fresh_start_minutes: u32,
    pub tab_groups: bool,
    pub links_stay_in_group: bool,
    /// Puts tabs away after so many days; 0 for never.
    pub archive_days: u32,
    pub offer_undo: bool,
    pub tabs_as_list: bool,
    pub picture_in_picture: bool,
    /// Plays what is encrypted, with a component from Google.
    pub protected_media: bool,
    /// For sites without a zoom level of their own.
    pub default_zoom: u32,
    /// Allows zooming even where the page forbids it.
    pub force_zoom: bool,
    pub offer_reader: bool,
    pub pull_to_refresh: bool,
    /// Android's address of the folder for downloads. `None` for the usual one.
    pub download_folder: Option<String>,
    pub ask_where_to_save: bool,
    /// From 1 to 6.
    pub parallel_downloads: u32,
}

impl From<&core::BrowserConfig> for Settings {
    fn from(config: &core::BrowserConfig) -> Self {
        Self {
            homepage: config.homepage.clone(),
            search_name: config.search_engine.name.clone(),
            search_template: config.search_engine.template.clone(),
            search_suggestions: config.search_suggestions,
            https_only: config.https_only,
            global_privacy_control: config.global_privacy_control,
            block_ads: config.block_ads,
            aggressive_blocking: config.aggressive_blocking,
            block_fingerprinting: config.block_fingerprinting,
            block_annoyances: config.block_annoyances,
            strip_tracking: config.strip_tracking,
            restore_session: config.restore_session,
            save_history: config.save_history,
            doh_mode: config.doh_mode.into(),
            doh_endpoint: config.doh_endpoint.clone(),
            toolbar_position: config.toolbar_position.into(),
            theme: config.theme.into(),
            force_dark: config.force_dark,
            dynamic_colors: config.dynamic_colors,
            hide_toolbar: config.hide_toolbar,
            show_statistics: config.show_statistics,
            background_playback: config.background_playback,
            hide_shorts: config.hide_shorts,
            hide_promoted: config.hide_promoted,
            hide_members_only: config.hide_members_only,
            max_live_tabs: config.max_live_tabs,
            developer_tools: config.developer_tools,
            diagnostic_server: config.diagnostic_server,
            private_search_name: config
                .private_search_engine
                .as_ref()
                .map(|engine| engine.name.clone()),
            https_strict: config.https_strict,
            block_scripts: config.block_scripts,
            block_cookies: config.block_cookies.into(),
            forget_sites: config.forget_sites,
            disabled_lists: config.disabled_lists.clone(),
            custom_lists: config.custom_lists.clone(),
            block_popups: config.block_popups,
            open_external_apps: config.open_external_apps,
            block_location: config.block_location,
            block_camera: config.block_camera,
            block_microphone: config.block_microphone,
            block_notifications: config.block_notifications,
            private_screenshots_blocked: config.private_screenshots_blocked,
            lock_private_tabs: config.lock_private_tabs,
            close_tabs_on_exit: config.close_tabs_on_exit,
            bottom_toolbar: config.bottom_toolbar,
            pin_navigation: config.pin_navigation,
            home_button: config.home_button,
            toolbar_shortcut: config.toolbar_shortcut.into(),
            menu_order: config.menu_order.clone(),
            menu_hidden: config.menu_hidden.clone(),
            wallpaper: config.wallpaper.clone(),
            top_sites: config.top_sites.into(),
            hidden_top_sites: config.hidden_top_sites.clone(),
            fresh_start_minutes: config.fresh_start_minutes,
            tab_groups: config.tab_groups,
            links_stay_in_group: config.links_stay_in_group,
            archive_days: config.archive_days,
            offer_undo: config.offer_undo,
            tabs_as_list: config.tabs_as_list,
            picture_in_picture: config.picture_in_picture,
            protected_media: config.protected_media,
            default_zoom: config.default_zoom,
            force_zoom: config.force_zoom,
            offer_reader: config.offer_reader,
            pull_to_refresh: config.pull_to_refresh,
            download_folder: config.download_folder.clone(),
            ask_where_to_save: config.ask_where_to_save,
            parallel_downloads: config.parallel_downloads,
        }
    }
}

impl Settings {
    /// Keeps what the settings do not show.
    pub(crate) fn apply_to(self, config: &core::BrowserConfig) -> core::BrowserConfig {
        core::BrowserConfig {
            homepage: self.homepage,
            search_engine: core::SearchEngine {
                name: self.search_name,
                template: self.search_template,
            },
            search_suggestions: self.search_suggestions,
            https_only: self.https_only,
            global_privacy_control: self.global_privacy_control,
            block_ads: self.block_ads,
            aggressive_blocking: self.aggressive_blocking,
            block_fingerprinting: self.block_fingerprinting,
            block_annoyances: self.block_annoyances,
            strip_tracking: self.strip_tracking,
            restore_session: self.restore_session,
            save_history: self.save_history,
            doh_mode: self.doh_mode.into(),
            doh_endpoint: self.doh_endpoint,
            toolbar_position: self.toolbar_position.into(),
            theme: self.theme.into(),
            force_dark: self.force_dark,
            dynamic_colors: self.dynamic_colors,
            hide_toolbar: self.hide_toolbar,
            show_statistics: self.show_statistics,
            background_playback: self.background_playback,
            hide_shorts: self.hide_shorts,
            hide_promoted: self.hide_promoted,
            hide_members_only: self.hide_members_only,
            max_live_tabs: self.max_live_tabs,
            developer_tools: self.developer_tools,
            diagnostic_server: self.diagnostic_server,
            private_search_engine: self
                .private_search_name
                .and_then(|name| config.known_search_engine(&name)),
            https_strict: self.https_strict,
            block_scripts: self.block_scripts,
            block_cookies: self.block_cookies.into(),
            forget_sites: self.forget_sites,
            disabled_lists: self.disabled_lists,
            custom_lists: self.custom_lists,
            block_popups: self.block_popups,
            open_external_apps: self.open_external_apps,
            block_location: self.block_location,
            block_camera: self.block_camera,
            block_microphone: self.block_microphone,
            block_notifications: self.block_notifications,
            private_screenshots_blocked: self.private_screenshots_blocked,
            lock_private_tabs: self.lock_private_tabs,
            close_tabs_on_exit: self.close_tabs_on_exit,
            bottom_toolbar: self.bottom_toolbar,
            pin_navigation: self.pin_navigation,
            home_button: self.home_button,
            toolbar_shortcut: self.toolbar_shortcut.into(),
            menu_order: self.menu_order,
            menu_hidden: self.menu_hidden,
            wallpaper: self.wallpaper,
            top_sites: self.top_sites.into(),
            hidden_top_sites: self.hidden_top_sites,
            fresh_start_minutes: self.fresh_start_minutes,
            tab_groups: self.tab_groups,
            links_stay_in_group: self.links_stay_in_group,
            archive_days: self.archive_days,
            offer_undo: self.offer_undo,
            tabs_as_list: self.tabs_as_list,
            picture_in_picture: self.picture_in_picture,
            protected_media: self.protected_media,
            default_zoom: self.default_zoom,
            force_zoom: self.force_zoom,
            offer_reader: self.offer_reader,
            pull_to_refresh: self.pull_to_refresh,
            download_folder: self.download_folder,
            ask_where_to_save: self.ask_where_to_save,
            parallel_downloads: self.parallel_downloads,
            ..config.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct DownloadInfo {
    pub id: u64,
    pub file_name: String,
    pub mime: Option<String>,
    pub host: String,
    pub received: u64,
    pub total: Option<u64>,
    pub state: DownloadState,
    pub error: Option<String>,
    /// Where the data is until it is saved.
    pub path: String,
    /// Android's address of the saved file.
    pub public_uri: Option<String>,
    /// Android's address of the folder it goes to. `None` for the one in the settings.
    pub folder: Option<String>,
    pub private: bool,
    pub created_at_millis: i64,
}

impl DownloadInfo {
    pub(crate) fn new(download: &core::Download, created_at_millis: i64) -> Self {
        Self {
            id: download.id.0.unsigned_abs(),
            file_name: download.file_name.clone(),
            mime: download.mime.clone(),
            host: download.url.host_str().unwrap_or_default().to_owned(),
            received: download.received,
            total: download.total,
            state: download.state.into(),
            error: download.error.clone(),
            path: download.part_path.to_string_lossy().into_owned(),
            public_uri: download.public_uri.clone(),
            folder: download.folder.clone(),
            private: download.private,
            created_at_millis,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Suggestion {
    pub title: Option<String>,
    pub url: String,
    pub kind: SuggestionKind,
}

impl From<storage::Suggestion> for Suggestion {
    fn from(suggestion: storage::Suggestion) -> Self {
        Self { title: suggestion.title, url: suggestion.url, kind: suggestion.kind.into() }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Bookmark {
    pub id: i64,
    /// The folder it is in; `None` at the top level.
    pub parent: Option<i64>,
    pub title: String,
    /// `None` for a folder.
    pub url: Option<String>,
    pub tags: Vec<String>,
}

impl From<storage::Bookmark> for Bookmark {
    fn from(bookmark: storage::Bookmark) -> Self {
        Self {
            id: bookmark.id,
            parent: bookmark.parent,
            title: bookmark.title,
            url: bookmark.url,
            tags: bookmark.tags,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct HistoryItem {
    pub id: i64,
    pub url: String,
    pub title: Option<String>,
    pub visited_at_millis: i64,
}

impl From<storage::HistoryItem> for HistoryItem {
    fn from(item: storage::HistoryItem) -> Self {
        Self { id: item.id, url: item.url, title: item.title, visited_at_millis: item.visited_at }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SitePermission {
    pub host: String,
    pub permission: Permission,
    pub allowed: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CertificateInfo {
    pub subject: String,
    pub issuer: String,
    pub valid_from_millis: i64,
    pub valid_until_millis: i64,
    pub dns_names: Vec<String>,
    pub sha256: String,
    pub trusted: bool,
    /// Why it is not trusted, as a sentence for the user.
    pub problem: Option<String>,
}

impl From<browser_net::CertificateInfo> for CertificateInfo {
    fn from(info: browser_net::CertificateInfo) -> Self {
        Self {
            subject: info.subject,
            issuer: info.issuer,
            valid_from_millis: info.valid_from_millis,
            valid_until_millis: info.valid_until_millis,
            dns_names: info.dns_names,
            sha256: info.sha256,
            trusted: info.trusted,
            problem: info.problem,
        }
    }
}

mirror!(CheckStage <=> net::CheckStage { Dns, Tcp, Tls, Http });

/// One step on the way to a site.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CheckStep {
    pub stage: CheckStage,
    pub ok: bool,
    pub millis: u32,
    /// What was found, or what went wrong.
    pub details: String,
}

impl From<browser_net::CheckStep> for CheckStep {
    fn from(step: browser_net::CheckStep) -> Self {
        Self { stage: step.stage.into(), ok: step.ok, millis: step.millis, details: step.details }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Performance {
    /// From the start of the app until the first page showed something.
    pub startup_millis: Option<u32>,
    /// Memory in use by the whole app.
    pub resident_megabytes: u32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SearchEngine {
    pub name: String,
    pub template: String,
    /// Whether it came with the browser and cannot be removed.
    pub built_in: bool,
}

/// A site on the start page.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Shortcut {
    pub id: i64,
    pub title: String,
    pub url: String,
}

impl From<storage::Shortcut> for Shortcut {
    fn from(shortcut: storage::Shortcut) -> Self {
        Self { id: shortcut.id, title: shortcut.title, url: shortcut.url }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SavedPage {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub bytes: u64,
    pub saved_at_millis: i64,
}

impl From<storage::SavedPage> for SavedPage {
    fn from(page: storage::SavedPage) -> Self {
        Self {
            id: page.id,
            url: page.url,
            title: page.title,
            bytes: page.size,
            saved_at_millis: page.saved_at,
        }
    }
}

/// A script or style that the user adds to websites.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct UserContent {
    /// 0 to add a new one.
    pub id: i64,
    pub kind: UserContentKind,
    /// Scripts have their own name, which replaces this.
    pub name: String,
    /// The site a style is for, or `*`. Not used for scripts.
    pub site: String,
    pub source: String,
    pub enabled: bool,
}

impl From<storage::UserContent> for UserContent {
    fn from(content: storage::UserContent) -> Self {
        let storage::UserContent { id, kind, name, site, source, enabled } = content;
        Self { id, kind: kind.into(), name, site, source, enabled }
    }
}

impl From<UserContent> for storage::UserContent {
    fn from(content: UserContent) -> Self {
        let UserContent { id, kind, name, site, source, enabled } = content;
        Self { id, kind: kind.into(), name, site, source, enabled }
    }
}

/// What to delete.
#[derive(Clone, Copy, Debug, Default, PartialEq, uniffi::Record)]
pub struct ClearOptions {
    pub history: bool,
    /// Cookies and everything else that sites store.
    pub site_data: bool,
    pub cache: bool,
    /// Only the list. Saved files stay.
    pub downloads: bool,
    pub saved_pages: bool,
}

/// A place in the history of a tab.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TabHistoryEntry {
    pub title: Option<String>,
    pub url: String,
    /// How far away it is, for `Browser.go_by`. 0 for the current page.
    pub steps: i32,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BlockedHost {
    pub host: String,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FilterList {
    pub name: String,
    /// Where it comes from, if the user added it.
    pub custom_url: Option<String>,
    pub enabled: bool,
    pub version: Option<String>,
    pub updated_at_millis: Option<i64>,
    pub rules: u64,
}

impl From<net::ListInfo> for FilterList {
    fn from(list: net::ListInfo) -> Self {
        let millis = |seconds: u64| i64::try_from(seconds.saturating_mul(1000)).unwrap_or(i64::MAX);
        Self {
            name: list.name.to_owned(),
            custom_url: list.custom_url,
            enabled: list.enabled,
            version: list.version,
            updated_at_millis: list.updated_at.map(millis),
            rules: list.rules,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct AdblockInfo {
    /// Most often first. Since launch, without private tabs.
    pub top_hosts: Vec<BlockedHost>,
    pub lists: Vec<FilterList>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct VersionInfo {
    pub core: String,
    pub engine: String,
    pub rust: String,
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LoggedRequest {
    pub id: u64,
    pub url: String,
    pub method: String,
    pub outcome: RequestOutcome,
    pub at_millis: i64,
}

impl From<net::LoggedRequest> for LoggedRequest {
    fn from(request: net::LoggedRequest) -> Self {
        Self {
            id: request.id,
            url: request.url,
            method: request.method,
            outcome: request.outcome.into(),
            at_millis: request.at_millis,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ConsoleMessage {
    pub id: u64,
    pub level: ConsoleLevel,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct CrashReport {
    pub at_millis: i64,
    pub source: String,
    pub version: String,
    pub summary: String,
    pub details: String,
}

impl From<core::CrashReport> for CrashReport {
    fn from(report: core::CrashReport) -> Self {
        Self {
            at_millis: report.at,
            source: report.source,
            version: report.version,
            summary: report.summary,
            details: report.details,
        }
    }
}

/// Pages that the app draws itself, for addresses such as `about:perf`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum InternalPage {
    Performance,
    Adblock,
    Version,
    Settings,
    Inspector,
    Network,
}

impl InternalPage {
    pub(crate) fn from_address(url: &core::Url) -> Option<Self> {
        match (url.scheme(), url.path()) {
            ("about", "perf" | "performance") => Some(Self::Performance),
            ("about", "adblock") => Some(Self::Adblock),
            ("about", "version" | "about") => Some(Self::Version),
            ("about", "settings" | "preferences") => Some(Self::Settings),
            ("about", "net" | "network") => Some(Self::Network),
            ("about", "inspector" | "console") => Some(Self::Inspector),
            _ => None,
        }
    }
}

/// Implemented in Kotlin. Called on a background thread; must not block.
#[uniffi::export(with_foreign)]
pub trait BrowserListener: Send + Sync {
    fn on_state_changed(&self, state: BrowserState);
    fn on_downloads_changed(&self, downloads: Vec<DownloadInfo>);
    fn on_settings_changed(&self, settings: Settings);
    /// Something the user should know, or asked for but could not be done.
    fn on_message(&self, message: String);
    /// Nothing will load until the app is restarted.
    fn on_engine_failed(&self, reason: String);
    fn on_prompt(&self, prompt: Prompt);
    /// The page no longer needs the answer.
    fn on_prompt_dismissed(&self, id: u64);
    /// The user asked for one of the pages that the app draws itself.
    fn on_internal_page(&self, page: InternalPage);
}

#[uniffi::remote(Enum)]
pub enum LoadError {
    Offline,
    UnknownHost,
    ConnectionRefused,
    ConnectionLost,
    Timeout,
    BadCertificate,
    Tls,
    Http,
    RedirectLoop,
    PortBlocked,
    LocalNetworkDenied,
    BadContent,
    BadAddress,
    Proxy,
    Unsafe,
    Blocked,
    Insecure,
    Stopped,
    PageCrashed,
    PageKilled,
    Unknown,
}

#[uniffi::remote(Enum)]
pub enum PageEvent {
    Started { url: String },
    Progress(u8),
    Location { url: String },
    Title(Option<String>),
    Painted,
    Ended { success: bool },
    Failed { url: Option<String>, error: LoadError, code: String },
    Response { status: u16, address: Option<String> },
    RequestFailed { reason: String },
    Security { secure: bool },
    Refused { url: String, error: LoadError },
    Download,
    Kept,
    Crashed,
    Killed,
    Tick,
}

#[uniffi::remote(Record)]
pub struct NetworkState {
    pub connected: bool,
    pub kind: String,
    pub validated: bool,
    pub captive_portal: bool,
    pub vpn: bool,
    pub metered: bool,
    pub private_dns: String,
}

#[uniffi::remote(Record)]
pub struct AppFacts {
    pub version: String,
    pub engine: String,
    pub apk_sha256: String,
    pub android: String,
    pub device: String,
    pub time: String,
}
