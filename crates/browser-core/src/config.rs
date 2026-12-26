//! User configuration: defaults, validation and persistence.

use std::ops::RangeInclusive;
use std::path::Path;
use std::{fs, io};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::persist::write_atomically;
use crate::search::{BUILT_IN_ENGINES, SearchEngine};

/// Every live page costs tens of megabytes, and the engine stops at 32.
const LIVE_TABS: RangeInclusive<u32> = 1..=32;

/// The browser's own start page.
pub const HOME: &str = "about:home";
/// What earlier versions wrote for a homepage that nobody had chosen.
const OLD_HOMEPAGE: &str = "https://servo.org/";
/// Written to new files, to tell them from those of earlier versions.
const VERSION: u32 = 6;
const PARALLEL_DOWNLOADS: RangeInclusive<u32> = 1..=6;
const ZOOM_PERCENT: RangeInclusive<u32> = 50..=300;
/// Rules that hide more than ads can break more than ads, so they start switched off.
const OPTIONAL_LISTS: &str = "ubo-annoyances";

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("could not read or write the configuration: {0}")]
    Io(#[from] io::Error),
    #[error("the configuration is not valid JSON: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("invalid value for `{field}`: {reason}")]
    Invalid { field: &'static str, reason: String },
}

/// How DNS lookups should be protected.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DohMode {
    /// Use the operating system resolver.
    #[default]
    Off,
    /// Prefer DNS-over-HTTPS and fall back to the system resolver.
    Opportunistic,
    /// Only ever use DNS-over-HTTPS; fail the lookup otherwise.
    Strict,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolbarPosition {
    Top,
    /// Within reach of the thumb.
    #[default]
    Bottom,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Follow the device.
    System,
    Light,
    #[default]
    Dark,
    /// Dark on pure black, which saves power on OLED screens.
    Amoled,
}

/// How much is done about ads and trackers.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Blocking {
    Off,
    /// What the filter lists say, with all exceptions that keep pages working.
    #[default]
    Standard,
    /// Third parties get no exceptions, and trackers that hide behind a name of the
    /// page's own site are looked up. Can break pages.
    Aggressive,
}

/// The extra button at the end of the address bar.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolbarShortcut {
    #[default]
    Off,
    NewTab,
    Share,
    Bookmark,
    Voice,
}

/// Which cookies are refused.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CookieBlocking {
    Off,
    /// What a page includes from other sites gets a set of its own on every site, so that
    /// it cannot follow anybody around.
    #[default]
    CrossSite,
    All,
}

/// The sites on the start page.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TopSites {
    Off,
    /// Chosen by the user.
    #[default]
    Favorites,
    /// Taken from the history.
    Frequent,
}

/// Everything the user can configure. Unknown or missing fields fall back to
/// defaults so older and newer versions can read each other's files.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BrowserConfig {
    /// Which version of the browser wrote this; 0 for the ones that did not say.
    #[serde(default)]
    pub version: u32,
    /// [`HOME`] for the browser's own start page, or any website.
    pub homepage: String,
    pub search_engine: SearchEngine,
    /// For private tabs, if they should use another one.
    pub private_search_engine: Option<SearchEngine>,
    /// Added by the user, next to [`BUILT_IN_ENGINES`](crate::search::BUILT_IN_ENGINES).
    pub custom_search_engines: Vec<SearchEngine>,
    /// Ask the search engine for suggestions while typing, which tells it every letter.
    pub search_suggestions: bool,
    /// Upgrade plain-HTTP page loads to HTTPS (loopback hosts are exempt).
    pub https_only: bool,
    /// Ask before a page is loaded without encryption because its site has none. Otherwise
    /// that happens by itself. Needs `https_only`.
    pub https_strict: bool,
    /// Expose `navigator.globalPrivacyControl`, asking sites not to sell or share data.
    pub global_privacy_control: bool,
    pub doh_mode: DohMode,
    /// RFC 8484 endpoint used when `doh_mode` is not `off`.
    pub doh_endpoint: String,
    /// Hosts (and their subdomains) that are never contacted.
    pub blocked_hosts: Vec<String>,
    /// Restore the previous session's tabs at launch.
    pub restore_session: bool,
    /// Close the normal tabs when the user leaves with Exit.
    pub close_tabs_on_exit: bool,
    /// Block ads and trackers with filter lists.
    pub block_ads: bool,
    /// Whether blocking is strict. Needs `block_ads`; see [`Blocking::Aggressive`].
    pub aggressive_blocking: bool,
    /// Give pages less exact answers about this device.
    pub block_fingerprinting: bool,
    /// Block cookie notices too. Needs `block_ads`.
    pub block_annoyances: bool,
    /// Pages run no scripts, except on the sites where the user allows them.
    pub block_scripts: bool,
    pub block_cookies: CookieBlocking,
    /// Delete what a site stored when its last tab is closed.
    pub forget_sites: bool,
    /// Names of filter lists that are not used.
    pub disabled_lists: Vec<String>,
    /// Addresses of filter lists that the user added.
    pub custom_lists: Vec<String>,
    /// Keep pages from opening windows that nobody asked for.
    pub block_popups: bool,
    /// Offer to open links in other apps.
    pub open_external_apps: bool,
    /// Never ask for these on behalf of a site; sites that were allowed them keep them.
    pub block_location: bool,
    pub block_camera: bool,
    pub block_microphone: bool,
    pub block_notifications: bool,
    /// Keep private tabs out of screenshots and the list of recent apps.
    pub private_screenshots_blocked: bool,
    /// Ask for the screen lock before private tabs are shown again.
    pub lock_private_tabs: bool,
    /// Remove click and campaign identifiers from the addresses of pages.
    pub strip_tracking: bool,
    /// Remember visited pages. Private tabs are never remembered.
    pub save_history: bool,
    pub toolbar_position: ToolbarPosition,
    pub theme: Theme,
    /// Show websites with dark colours, whether or not they have a dark design.
    pub force_dark: bool,
    /// Take the colours from the wallpaper of the phone, where Android offers that.
    pub dynamic_colors: bool,
    /// Let the toolbar slide away while the page scrolls down.
    pub hide_toolbar: bool,
    /// The row of buttons at the bottom. Without it, they are in the address bar.
    pub bottom_toolbar: bool,
    /// Back and Forward at the bottom as well, apart from the gesture and the menu.
    pub pin_navigation: bool,
    pub home_button: bool,
    pub toolbar_shortcut: ToolbarShortcut,
    /// Entries of the main menu, by name, in the order the user gave them. Those that are
    /// not named follow in their usual order.
    pub menu_order: Vec<String>,
    pub menu_hidden: Vec<String>,
    /// The picture behind the start page: the name of one, `random`, `own` or `none`.
    /// `auto`, as long as the user chose nothing, leaves it to the theme.
    pub wallpaper: String,
    pub top_sites: TopSites,
    /// Sites that the user does not want to see among the frequent ones.
    pub hidden_top_sites: Vec<String>,
    /// Show the start page when the user comes back after so many minutes; 0 for never.
    pub fresh_start_minutes: u32,
    pub tab_groups: bool,
    /// Links on a page of a group open in the same group.
    pub links_stay_in_group: bool,
    /// Put tabs away that were not used for so many days; 0 for never.
    pub archive_days: u32,
    /// Offer to bring a tab back after closing it.
    pub offer_undo: bool,
    pub tabs_as_list: bool,
    /// Show on the start page what was blocked.
    pub show_statistics: bool,
    /// Keep videos playing when the app is in the background.
    pub background_playback: bool,
    /// Shrink a video into a small window when the user leaves the app.
    pub picture_in_picture: bool,
    /// Play what is encrypted, which takes a component from Google.
    pub protected_media: bool,
    /// These three only change YouTube.
    pub hide_shorts: bool,
    pub hide_promoted: bool,
    /// Videos for members of a channel, and games.
    pub hide_members_only: bool,
    /// For sites without a zoom level of their own.
    pub default_zoom: u32,
    /// Allow zooming even where the page forbids it.
    pub force_zoom: bool,
    /// Point out when a page can be read as an article.
    pub offer_reader: bool,
    pub pull_to_refresh: bool,
    /// Android's address of the folder for downloads. `None` for the usual one.
    pub download_folder: Option<String>,
    /// Ask for the name and folder before every download.
    pub ask_where_to_save: bool,
    /// From 1 to 6.
    pub parallel_downloads: u32,
    /// Keep a log of requests and console messages, in memory only.
    pub developer_tools: bool,
    /// Answer diagnostic requests on this device, for use over `adb forward`.
    pub diagnostic_server: bool,
    /// How many tabs keep their page in memory, from 1 to 32.
    pub max_live_tabs: u32,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            version: VERSION,
            homepage: HOME.into(),
            search_engine: SearchEngine::default(),
            private_search_engine: None,
            custom_search_engines: Vec::new(),
            search_suggestions: false,
            https_only: true,
            https_strict: true,
            global_privacy_control: true,
            doh_mode: DohMode::default(),
            doh_endpoint: "https://cloudflare-dns.com/dns-query".into(),
            blocked_hosts: Vec::new(),
            restore_session: true,
            close_tabs_on_exit: false,
            block_ads: true,
            aggressive_blocking: false,
            block_fingerprinting: true,
            block_annoyances: false,
            block_scripts: false,
            block_cookies: CookieBlocking::default(),
            forget_sites: false,
            disabled_lists: vec![OPTIONAL_LISTS.into()],
            custom_lists: Vec::new(),
            block_popups: true,
            open_external_apps: true,
            block_location: false,
            block_camera: false,
            block_microphone: false,
            block_notifications: false,
            private_screenshots_blocked: true,
            lock_private_tabs: false,
            strip_tracking: true,
            save_history: true,
            toolbar_position: ToolbarPosition::default(),
            theme: Theme::default(),
            force_dark: false,
            dynamic_colors: false,
            hide_toolbar: true,
            bottom_toolbar: true,
            pin_navigation: false,
            home_button: true,
            toolbar_shortcut: ToolbarShortcut::default(),
            menu_order: Vec::new(),
            menu_hidden: Vec::new(),
            wallpaper: "auto".into(),
            top_sites: TopSites::default(),
            hidden_top_sites: Vec::new(),
            fresh_start_minutes: 0,
            tab_groups: true,
            links_stay_in_group: true,
            archive_days: 0,
            offer_undo: true,
            tabs_as_list: false,
            show_statistics: true,
            background_playback: true,
            picture_in_picture: true,
            protected_media: true,
            hide_shorts: false,
            hide_promoted: true,
            hide_members_only: false,
            default_zoom: 100,
            force_zoom: false,
            offer_reader: false,
            pull_to_refresh: true,
            download_folder: None,
            ask_where_to_save: false,
            parallel_downloads: 3,
            developer_tools: false,
            diagnostic_server: false,
            max_live_tabs: 8,
        }
    }
}

impl BrowserConfig {
    /// What applies to sites without a choice of their own.
    pub fn blocking(&self) -> Blocking {
        match (self.block_ads, self.aggressive_blocking) {
            (false, _) => Blocking::Off,
            (true, false) => Blocking::Standard,
            (true, true) => Blocking::Aggressive,
        }
    }

    pub fn homepage_url(&self) -> Result<Url, ConfigError> {
        Url::parse(&self.homepage)
            .map_err(|error| ConfigError::Invalid { field: "homepage", reason: error.to_string() })
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        self.homepage_url()?;
        self.search_engine.search_url("test")?;
        for engine in self.custom_search_engines.iter().chain(&self.private_search_engine) {
            engine.search_url("test")?;
        }
        let endpoint = Url::parse(&self.doh_endpoint).map_err(|error| ConfigError::Invalid {
            field: "doh_endpoint",
            reason: error.to_string(),
        })?;
        if endpoint.scheme() != "https" {
            return Err(ConfigError::Invalid {
                field: "doh_endpoint",
                reason: "must use https".into(),
            });
        }
        for list in &self.custom_lists {
            if !Url::parse(list).is_ok_and(|url| url.scheme() == "https" && url.has_host()) {
                return Err(ConfigError::Invalid {
                    field: "custom_lists",
                    reason: "A filter list needs an address that starts with https://".into(),
                });
            }
        }
        for (field, value, allowed) in [
            ("max_live_tabs", self.max_live_tabs, LIVE_TABS),
            ("parallel_downloads", self.parallel_downloads, PARALLEL_DOWNLOADS),
            ("default_zoom", self.default_zoom, ZOOM_PERCENT),
        ] {
            if !allowed.contains(&value) {
                let reason = format!("must be from {} to {}", allowed.start(), allowed.end());
                return Err(ConfigError::Invalid { field, reason });
            }
        }
        Ok(())
    }

    /// One of the built-in search engines or of those that the user added.
    pub fn known_search_engine(&self, name: &str) -> Option<SearchEngine> {
        let built_in = BUILT_IN_ENGINES.iter().map(|engine| engine.engine());
        let custom = self.custom_search_engines.iter().cloned();
        built_in.chain(custom).find(|engine| engine.name == name)
    }

    /// The search engine for a tab.
    pub fn search_engine_for(&self, private: bool) -> &SearchEngine {
        self.private_search_engine.as_ref().filter(|_| private).unwrap_or(&self.search_engine)
    }

    /// Loads `path`. A file that does not exist yet yields the defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut config: Self = serde_json::from_slice(&bytes)?;
        config.migrate();
        config.validate()?;
        Ok(config)
    }

    /// Brings settings from earlier versions up to date.
    fn migrate(&mut self) {
        if self.version == 0 && self.homepage == OLD_HOMEPAGE {
            self.homepage = HOME.into();
        }
        // Until version 4 this was the default, so most likely nobody chose it.
        if self.version < 4 && self.theme == Theme::System {
            self.theme = Theme::Dark;
        }
        // The same for the question on every page with an article, which got in the way.
        if self.version < 6 {
            self.offer_reader = false;
        }
        self.version = VERSION;
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        write_atomically(path, &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        BrowserConfig::default().validate().unwrap();
    }

    #[test]
    fn round_trips_through_disk() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested/config.json");
        let config = BrowserConfig {
            https_only: false,
            blocked_hosts: vec!["ads.example".into()],
            ..Default::default()
        };
        config.save(&path).unwrap();
        assert_eq!(BrowserConfig::load(&path).unwrap(), config);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn missing_file_and_missing_fields_use_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        assert_eq!(BrowserConfig::load(&path).unwrap(), BrowserConfig::default());

        fs::write(&path, r#"{"https_only": false, "from_the_future": 1}"#).unwrap();
        let config = BrowserConfig::load(&path).unwrap();
        assert!(!config.https_only);
        assert_eq!(config.homepage, BrowserConfig::default().homepage);
    }

    #[test]
    fn files_from_phase_1_get_the_new_defaults() {
        let config: BrowserConfig =
            serde_json::from_str(r#"{"doh_mode": "off", "restore_session": false}"#).unwrap();
        assert_eq!(config.doh_mode, DohMode::Off, "an explicit choice is kept");
        assert!(config.block_ads && config.save_history);
        assert_eq!(config.max_live_tabs, 8);
        assert_eq!(BrowserConfig::default().doh_mode, DohMode::Off, "a network may block the rest");
    }

    #[test]
    fn the_old_default_homepage_becomes_the_start_page_once() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        fs::write(&path, r#"{"homepage": "https://servo.org/"}"#).unwrap();
        let mut config = BrowserConfig::load(&path).unwrap();
        assert_eq!(config.homepage, HOME);
        config.homepage = OLD_HOMEPAGE.into();
        config.save(&path).unwrap();
        assert_eq!(BrowserConfig::load(&path).unwrap().homepage, OLD_HOMEPAGE, "a choice");

        fs::write(&path, r#"{"homepage": "https://mine.example/"}"#).unwrap();
        assert_eq!(BrowserConfig::load(&path).unwrap().homepage, "https://mine.example/");
    }

    #[test]
    fn the_old_default_theme_becomes_dark_once() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        fs::write(&path, r#"{"version": 3, "theme": "system"}"#).unwrap();
        let mut config = BrowserConfig::load(&path).unwrap();
        assert_eq!(config.theme, Theme::Dark);
        config.theme = Theme::System;
        config.save(&path).unwrap();
        assert_eq!(BrowserConfig::load(&path).unwrap().theme, Theme::System, "a choice");
        fs::write(&path, r#"{"version": 3, "theme": "light"}"#).unwrap();
        assert_eq!(BrowserConfig::load(&path).unwrap().theme, Theme::Light);
    }

    #[test]
    fn blocking_combines_both_choices() {
        let blocking = |block_ads, aggressive_blocking| {
            BrowserConfig { block_ads, aggressive_blocking, ..Default::default() }.blocking()
        };
        assert_eq!(BrowserConfig::default().blocking(), Blocking::Standard);
        assert_eq!(blocking(true, true), Blocking::Aggressive);
        assert_eq!(blocking(false, true), Blocking::Off);
    }

    #[test]
    fn private_tabs_can_have_a_search_engine_of_their_own() {
        let mut config = BrowserConfig::default();
        assert_eq!(config.search_engine_for(true), &config.search_engine);
        let other = SearchEngine {
            name: "Other".into(),
            template: "https://other.example/?q={query}".into(),
        };
        config.private_search_engine = Some(other.clone());
        config.validate().unwrap();
        assert_eq!(config.search_engine_for(true), &other);
        assert_eq!(config.search_engine_for(false), &config.search_engine);
    }

    #[test]
    fn choices_are_written_in_snake_case() {
        let config = BrowserConfig {
            toolbar_position: ToolbarPosition::Top,
            theme: Theme::Amoled,
            ..Default::default()
        };
        let json = serde_json::to_value(&config).unwrap();
        assert_eq!(json["toolbar_position"], "top");
        assert_eq!(json["theme"], "amoled");
        assert_eq!(json["doh_mode"], "off");
        assert_eq!(serde_json::from_value::<BrowserConfig>(json).unwrap(), config);
    }

    #[test]
    fn rejects_bad_values() {
        let insecure_doh =
            BrowserConfig { doh_endpoint: "http://dns.example/query".into(), ..Default::default() };
        assert!(matches!(
            insecure_doh.validate(),
            Err(ConfigError::Invalid { field: "doh_endpoint", .. })
        ));

        for max_live_tabs in [0, 33] {
            let config = BrowserConfig { max_live_tabs, ..Default::default() };
            assert!(matches!(
                config.validate(),
                Err(ConfigError::Invalid { field: "max_live_tabs", .. })
            ));
        }

        for (parallel_downloads, default_zoom) in [(0, 100), (7, 100), (3, 40), (3, 400)] {
            let config = BrowserConfig { parallel_downloads, default_zoom, ..Default::default() };
            assert!(config.validate().is_err());
        }
        for list in ["http://lists.example/a.txt", "easylist", "https://"] {
            let config = BrowserConfig { custom_lists: vec![list.into()], ..Default::default() };
            assert!(config.validate().is_err(), "{list}");
        }

        let config = BrowserConfig {
            custom_search_engines: vec![SearchEngine {
                name: "x".into(),
                template: "https://search.example/".into(),
            }],
            ..Default::default()
        };
        assert!(config.validate().is_err());
    }
}
