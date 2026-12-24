//! User configuration: defaults, validation and persistence.

use std::ops::RangeInclusive;
use std::path::Path;
use std::{fs, io};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::persist::write_atomically;

/// Every live page costs tens of megabytes, and the engine stops at 32.
const LIVE_TABS: RangeInclusive<u32> = 1..=32;

/// Placeholder replaced by the encoded query in a search template.
const QUERY_PLACEHOLDER: &str = "{query}";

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
    Off,
    /// Prefer DNS-over-HTTPS and fall back to the system resolver.
    #[default]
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
    #[default]
    System,
    Light,
    Dark,
    /// Dark on pure black, which saves power on OLED screens.
    Amoled,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SearchEngine {
    pub name: String,
    /// URL containing `{query}` where the percent-encoded search terms go.
    pub template: String,
}

impl Default for SearchEngine {
    fn default() -> Self {
        Self {
            name: "DuckDuckGo".into(),
            template: "https://duckduckgo.com/html/?q={query}".into(),
        }
    }
}

impl SearchEngine {
    pub fn search_url(&self, query: &str) -> Result<Url, ConfigError> {
        if !self.template.contains(QUERY_PLACEHOLDER) {
            return Err(ConfigError::Invalid {
                field: "search_engine.template",
                reason: format!("must contain {QUERY_PLACEHOLDER}"),
            });
        }
        let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        let url =
            Url::parse(&self.template.replace(QUERY_PLACEHOLDER, &encoded)).map_err(|error| {
                ConfigError::Invalid { field: "search_engine.template", reason: error.to_string() }
            })?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(ConfigError::Invalid {
                field: "search_engine.template",
                reason: "must be an http(s) URL".into(),
            });
        }
        Ok(url)
    }
}

/// Everything the user can configure. Unknown or missing fields fall back to
/// defaults so older and newer versions can read each other's files.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct BrowserConfig {
    pub homepage: String,
    pub search_engine: SearchEngine,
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
    /// Remember visited pages. Private tabs are never remembered.
    pub save_history: bool,
    pub toolbar_position: ToolbarPosition,
    pub theme: Theme,
    /// How many tabs keep their page in memory, from 1 to 32.
    pub max_live_tabs: u32,
}

impl Default for BrowserConfig {
    fn default() -> Self {
        Self {
            homepage: "https://servo.org/".into(),
            search_engine: SearchEngine::default(),
            https_only: true,
            global_privacy_control: true,
            doh_mode: DohMode::default(),
            doh_endpoint: "https://cloudflare-dns.com/dns-query".into(),
            blocked_hosts: Vec::new(),
            restore_session: true,
            block_ads: true,
            save_history: true,
            toolbar_position: ToolbarPosition::default(),
            theme: Theme::default(),
            max_live_tabs: 8,
        }
    }
}

impl BrowserConfig {
    pub fn homepage_url(&self) -> Result<Url, ConfigError> {
        Url::parse(&self.homepage)
            .map_err(|error| ConfigError::Invalid { field: "homepage", reason: error.to_string() })
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        self.homepage_url()?;
        self.search_engine.search_url("test")?;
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
        let config: Self = serde_json::from_slice(&bytes)?;
        config.validate()?;
        Ok(config)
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
        assert_eq!(BrowserConfig::default().doh_mode, DohMode::Opportunistic);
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
        assert_eq!(json["doh_mode"], "opportunistic");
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

        for template in ["https://search.example/", "javascript:{query}"] {
            let engine = SearchEngine { name: "x".into(), template: template.into() };
            assert!(engine.search_url("q").is_err(), "{template} should be rejected");
        }
    }

    #[test]
    fn search_terms_are_encoded() {
        let url = SearchEngine::default().search_url("a&b=c d#é").unwrap();
        assert_eq!(url.query(), Some("q=a%26b%3Dc+d%23%C3%A9"));
        assert_eq!(url.fragment(), None);
    }
}
