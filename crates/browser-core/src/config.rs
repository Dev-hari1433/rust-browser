//! User configuration: defaults, validation and persistence.

use std::ops::RangeInclusive;
use std::path::Path;
use std::{fs, io};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::persist::write_atomically;
use crate::search::SearchEngine;

/// Every live page costs tens of megabytes, and the engine stops at 32.
const LIVE_TABS: RangeInclusive<u32> = 1..=32;

/// The browser's own start page.
pub const HOME: &str = "about:home";
/// What earlier versions wrote for a homepage that nobody had chosen.
const OLD_HOMEPAGE: &str = "https://servo.org/";
/// Written to new files, to tell them from those of earlier versions.
const VERSION: u32 = 4;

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

/// What the button in the middle of the toolbar does.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuickAction {
    #[default]
    Search,
    NewTab,
    Home,
    Bookmarks,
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
    /// Added by the user, next to [`BUILT_IN_ENGINES`](crate::search::BUILT_IN_ENGINES).
    pub custom_search_engines: Vec<SearchEngine>,
    /// Ask the search engine for suggestions while typing, which tells it every letter.
    pub search_suggestions: bool,
    /// Upgrade plain-HTTP page loads to HTTPS (loopback hosts are exempt).
    pub https_only: bool,
    /// Expose `navigator.globalPrivacyControl`, asking sites not to sell or share data.
    pub global_privacy_control: bool,
    pub doh_mode: DohMode,
    /// RFC 8484 endpoint used when `doh_mode` is not `off`.
    pub doh_endpoint: String,
    /// Hosts (and their subdomains) that are never contacted.
    pub blocked_hosts: Vec<String>,
    /// Restore the previous session's tabs at launch.
    pub restore_session: bool,
    /// Block ads and trackers with filter lists.
    pub block_ads: bool,
    /// Whether blocking is strict. Needs `block_ads`; see [`Blocking::Aggressive`].
    pub aggressive_blocking: bool,
    /// Give pages less exact answers about this device.
    pub block_fingerprinting: bool,
    /// Block cookie notices too. Needs `block_ads`.
    pub block_annoyances: bool,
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
    pub quick_action: QuickAction,
    /// Show on the start page what was blocked.
    pub show_statistics: bool,
    /// Keep videos playing when the app is in the background.
    pub background_playback: bool,
    /// These three only change YouTube.
    pub hide_shorts: bool,
    pub hide_promoted: bool,
    /// Videos for members of a channel, and games.
    pub hide_members_only: bool,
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
            custom_search_engines: Vec::new(),
            search_suggestions: false,
            https_only: true,
            global_privacy_control: true,
            doh_mode: DohMode::default(),
            doh_endpoint: "https://cloudflare-dns.com/dns-query".into(),
            blocked_hosts: Vec::new(),
            restore_session: true,
            block_ads: true,
            aggressive_blocking: false,
            block_fingerprinting: true,
            block_annoyances: false,
            strip_tracking: true,
            save_history: true,
            toolbar_position: ToolbarPosition::default(),
            theme: Theme::default(),
            force_dark: false,
            dynamic_colors: false,
            hide_toolbar: true,
            quick_action: QuickAction::default(),
            show_statistics: true,
            background_playback: true,
            hide_shorts: false,
            hide_promoted: true,
            hide_members_only: false,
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
        for engine in &self.custom_search_engines {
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
        if !LIVE_TABS.contains(&self.max_live_tabs) {
            return Err(ConfigError::Invalid {
                field: "max_live_tabs",
                reason: format!("must be from {} to {}", LIVE_TABS.start(), LIVE_TABS.end()),
            });
        }
        Ok(())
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
