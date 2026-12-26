//! What the browser uses from several threads: settings, storage and the network.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use browser_core::{BrowserConfig, CrashReports, Url, site_of};
use browser_engine::PageRules;
use browser_ext::{Extensions, UserScript, UserStyle};
use browser_net::{
    ContentBlocker, DohConfig, FilterError, FilterStore, HttpClient, PolicyEngine, Resolver,
    SiteRules, tls_config,
};
use browser_storage::{PrivateOverlay, SiteBlocking, SiteSettings, Storage, UserContentKind};

use crate::diagnostics::ConsoleLog;
use crate::saved::SavedPages;
use crate::thumbnails::Thumbnails;
use crate::types::{Blocking, BrowserError, ShieldChoices};

/// How often to look whether the filter lists are due for an update.
const FILTER_CHECK: Duration = Duration::from_secs(6 * 60 * 60);

/// What an ad or tracker takes on average, scripts and pictures together. Nobody can know
/// the size of something that was never loaded.
const AVERAGE_BLOCKED_BYTES: u64 = 40_000;
/// What they hold up a page on average, as other browsers estimate it.
const AVERAGE_BLOCKED_MILLIS: u64 = 50;
/// The sites that show YouTube's player.
const YOUTUBE: [&str; 4] =
    ["www.youtube.com", "m.youtube.com", "music.youtube.com", "www.youtube-nocookie.com"];
const MAX_UPGRADED: usize = 1000;
/// Name of the counter in the database; must never change.
const BLOCKED: &str = "blocked";

/// Where crash reports go, which has to work without anything else.
pub(crate) fn crash_reports(data_dir: &Path) -> CrashReports {
    CrashReports::new(data_dir.join("crashes"), env!("CARGO_PKG_VERSION"))
}

pub(crate) struct Services {
    config: RwLock<BrowserConfig>,
    config_path: PathBuf,
    pub storage: Storage,
    /// Choices made in private tabs.
    pub private: PrivateOverlay,
    pub blocker: ContentBlocker,
    /// The sites with choices of their own, those of private tabs included.
    sites: RwLock<BTreeMap<String, SiteSettings>>,
    pub policy: Arc<PolicyEngine>,
    pub resolver: Resolver,
    pub client: HttpClient,
    /// Hosts of pages that the browser wanted encrypted although the link was not. They may
    /// not offer that.
    upgraded: Mutex<HashSet<String>>,
    pub thumbnails: Thumbnails,
    pub filters: FilterStore,
    pub extensions: Extensions,
    pub console: ConsoleLog,
    pub crashes: CrashReports,
    /// Such as `GeckoView 162.0`.
    pub engine_version: String,
    pub saved: SavedPages,
    /// When the first page showed something.
    pub first_paint: OnceLock<Instant>,
    /// For the diagnostics.
    pub live_tabs: AtomicUsize,
    pub hibernated_tabs: AtomicUsize,
    /// Ads and trackers blocked since the installation, and how many of them the database
    /// does not know yet.
    blocked: AtomicU64,
    blocked_unsaved: AtomicU64,
}

impl Services {
    pub fn open(data_dir: &Path, engine_version: String) -> Result<Self, BrowserError> {
        let config_path = data_dir.join("config.json");
        // A damaged file must not lock the user out of their browser.
        let config = BrowserConfig::load(&config_path).unwrap_or_else(|error| {
            tracing::error!(%error, "using the default configuration");
            BrowserConfig::default()
        });
        let storage = Storage::open(data_dir.join("browser.db")).or_else(|error| {
            tracing::error!(%error, "nothing will be remembered this time");
            Storage::in_memory()
        })?;
        let blocker = ContentBlocker::new();
        blocker.shields().configure(&config);
        let tls = tls_config([]).map_err(BrowserError::start)?;
        let resolver = Resolver::new(doh_config(&config)?, tls.clone());
        let policy = PolicyEngine::with_blocker(&config, blocker.clone());
        policy.log().set_detailed(config.developer_tools);
        let filters = FilterStore::new(data_dir.join("filters"));
        filters.choose(&config.disabled_lists, &config.custom_lists);
        let extensions = Extensions::default();
        extensions.set_force_dark(config.force_dark);
        let blocked = storage.counter(BLOCKED).unwrap_or_else(|error| {
            tracing::error!(%error, "could not read how much was blocked");
            0
        });
        let services = Self {
            policy: Arc::new(policy),
            client: HttpClient::with_resolver(resolver.clone(), tls),
            private: PrivateOverlay::new(storage.clone()),
            upgraded: Mutex::default(),
            thumbnails: Thumbnails::new(data_dir.join("thumbnails")),
            filters,
            extensions,
            console: ConsoleLog::default(),
            crashes: crash_reports(data_dir),
            engine_version,
            saved: SavedPages::new(data_dir.join("saved"), storage.clone()),
            first_paint: OnceLock::new(),
            live_tabs: AtomicUsize::new(0),
            hibernated_tabs: AtomicUsize::new(0),
            blocked: AtomicU64::new(blocked),
            blocked_unsaved: AtomicU64::new(0),
            config: RwLock::new(config),
            config_path,
            storage,
            blocker,
            sites: RwLock::default(),
            resolver,
        };
        services.load_sites();
        services.load_user_content();
        Ok(services)
    }

    /// Hands the user's scripts and styles to the engine, for pages that load from now on.
    pub fn load_user_content(&self) {
        let stored = self.storage.user_content().unwrap_or_else(|error| {
            tracing::error!(%error, "could not read the user scripts");
            Vec::new()
        });
        let (mut scripts, mut styles) = (Vec::new(), Vec::new());
        for content in stored.into_iter().filter(|content| content.enabled) {
            match content.kind {
                UserContentKind::Script => match UserScript::parse(&content.source) {
                    Ok(script) => scripts.push(script),
                    Err(error) => tracing::warn!(%error, "skipped a user script"),
                },
                UserContentKind::Style => match content.site.parse() {
                    Ok(site) => styles.push(UserStyle { site, css: content.source }),
                    Err(error) => tracing::warn!(%error, "skipped a user style"),
                },
            }
        }
        self.extensions.replace(scripts, styles);
    }

    pub fn note_upgrade(&self, url: &Url) {
        if let Some(host) = url.host_str() {
            let mut upgraded = self.upgraded.lock().unwrap_or_else(PoisonError::into_inner);
            if upgraded.len() >= MAX_UPGRADED {
                upgraded.clear();
            }
            upgraded.insert(host.to_owned());
        }
    }

    pub fn was_upgraded(&self, url: &Url) -> bool {
        let upgraded = self.upgraded.lock().unwrap_or_else(PoisonError::into_inner);
        url.host_str().is_some_and(|host| upgraded.contains(host))
    }

    pub fn count_blocked(&self) {
        self.blocked.fetch_add(1, Ordering::Relaxed);
        self.blocked_unsaved.fetch_add(1, Ordering::Relaxed);
    }

    /// How much was blocked since the installation, and the bytes and milliseconds that
    /// probably saved.
    pub fn blocked_total(&self) -> (u64, u64, u64) {
        let blocked = self.blocked.load(Ordering::Relaxed);
        let each = |average| blocked.saturating_mul(average);
        (blocked, each(AVERAGE_BLOCKED_BYTES), each(AVERAGE_BLOCKED_MILLIS))
    }

    pub fn save_counters(&self) {
        let new = self.blocked_unsaved.swap(0, Ordering::Relaxed);
        if new > 0
            && let Err(error) = self.storage.add_to_counter(BLOCKED, new)
        {
            tracing::error!(%error, "could not save how much was blocked");
        }
    }

    /// Forgets what the diagnostics recorded about pages.
    pub fn clear_logs(&self) {
        self.policy.log().clear();
        self.console.clear();
    }

    pub fn config(&self) -> BrowserConfig {
        self.config.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Saves a changed configuration and applies it to everything but the tabs.
    pub fn change_config(
        &self,
        change: impl FnOnce(&BrowserConfig) -> Result<BrowserConfig, BrowserError>,
    ) -> Result<(), BrowserError> {
        let mut current = self.config.write().unwrap_or_else(PoisonError::into_inner);
        let config = change(&current)?;
        let doh = DohConfig::from_config(&config)
            .map_err(|error| BrowserError::Invalid(error.to_string()))?;
        config.save(&self.config_path)?;
        self.resolver.configure(doh);
        self.blocker.shields().configure(&config);
        self.policy.set_strip_tracking(config.strip_tracking);
        self.policy.log().set_detailed(config.developer_tools);
        if !config.developer_tools {
            self.console.clear();
        }
        self.extensions.set_force_dark(config.force_dark);
        *current = config;
        Ok(())
    }

    /// Whether rules against cookie notices are in memory.
    pub fn has_notices(&self) -> bool {
        self.blocker.has_notices()
    }

    pub fn site_settings(&self, site: &str, private: bool) -> SiteSettings {
        let found = if private {
            self.private.site_settings(site)
        } else {
            self.storage.site_settings(site)
        };
        found.unwrap_or_else(|error| {
            tracing::error!(%error, "could not read the settings of a site");
            SiteSettings::default()
        })
    }

    pub fn change_site_settings(
        &self,
        site: &str,
        private: bool,
        change: impl FnOnce(&mut SiteSettings),
    ) {
        let mut settings = self.site_settings(site, private);
        change(&mut settings);
        let saved = if private {
            self.private.set_site_settings(site, settings)
        } else {
            self.storage.set_site_settings(site, settings)
        };
        if let Err(error) = saved {
            tracing::error!(%error, "could not save the settings of a site");
        }
        let mut sites = self.sites.write().unwrap_or_else(PoisonError::into_inner);
        self.blocker.shields().set_site(site, rules_of(&settings));
        sites.insert(site.to_owned(), settings);
    }

    /// The choices that apply to the site of an address.
    pub fn shield_choices(&self, url: &Url, private: bool) -> ShieldChoices {
        let settings = site_of(url).map(|site| self.site_settings(&site, private));
        ShieldChoices::new(settings.unwrap_or_default(), &self.config())
    }

    /// What the engine needs to know about single sites, and about YouTube.
    pub fn page_rules(&self, config: &BrowserConfig) -> PageRules {
        let shields = self.blocker.shields();
        let youtube = |wanted: bool, applies: &dyn Fn(&ShieldChoices) -> bool| {
            let sites = self.sites.read().unwrap_or_else(PoisonError::into_inner);
            let hosts = YOUTUBE.into_iter().filter(|host| {
                let site = host.strip_prefix("www.").unwrap_or(host);
                let settings = sites.get(site).copied().unwrap_or_default();
                wanted && applies(&ShieldChoices::new(settings, config))
            });
            hosts.map(str::to_owned).collect::<Vec<_>>()
        };
        PageRules {
            uncloak: shields.wants_strict_blocking(),
            scriptless: self.sites_where(|site| site.block_scripts && !site.shield_exempt),
            all_scriptless: config.block_scripts,
            scripted: self.sites_where(|site| site.allow_scripts || site.shield_exempt),
            youtube_ads: youtube(true, &|site| site.up && site.blocking != Blocking::Off),
            youtube_shorts: youtube(config.hide_shorts, &|site| site.up),
            youtube_promoted: youtube(config.hide_promoted, &|site| site.up),
            youtube_members: youtube(config.hide_members_only, &|site| site.up),
        }
    }

    /// Where pages get exact answers about this device.
    pub fn exact_sites(&self) -> Vec<String> {
        self.sites_where(|site| site.allow_fingerprinting || site.shield_exempt)
    }

    fn sites_where(&self, matches: impl Fn(&SiteSettings) -> bool) -> Vec<String> {
        let sites = self.sites.read().unwrap_or_else(PoisonError::into_inner);
        sites.iter().filter(|(_, it)| matches(it)).map(|(site, _)| site.clone()).collect()
    }

    /// Applies the choices that are stored, and no others.
    fn load_sites(&self) {
        let stored = self.storage.changed_sites().unwrap_or_else(|error| {
            tracing::error!(%error, "could not read the choices for single sites");
            Vec::new()
        });
        let rules = stored.iter().map(|(site, settings)| (site.clone(), rules_of(settings)));
        self.blocker.shields().replace_sites(rules);
        *self.sites.write().unwrap_or_else(PoisonError::into_inner) = stored.into_iter().collect();
    }

    /// Forgets the choices that were made in private tabs.
    pub fn end_private_session(&self) {
        self.private.clear();
        self.load_sites();
    }

    /// Loads the filter lists and keeps them up to date for as long as it runs.
    pub async fn maintain_filters(self: Arc<Self>) {
        self.install_filters().await;
        loop {
            if self.blocker.shields().wants_blocking()
                && let Err(error) = self.update_filters(false).await
            {
                tracing::warn!(%error, "could not update the filter lists");
            }
            tokio::time::sleep(FILTER_CHECK).await;
        }
    }

    pub async fn update_filters(self: &Arc<Self>, force: bool) -> Result<(), FilterError> {
        let report = self.filters.update(&self.client, force).await?;
        if report.changed {
            self.install_filters().await;
        }
        // The first is enough to tell the user what is wrong.
        match report.failed.into_iter().next() {
            Some((list, error)) => {
                tracing::warn!(list, %error, "could not update a filter list");
                Err(error)
            }
            None => Ok(()),
        }
    }

    /// Building the rules takes long, so it happens on a thread of its own.
    pub async fn install_filters(self: &Arc<Self>) {
        let services = self.clone();
        let load = move || {
            services.filters.set_annoyances(services.blocker.shields().wants_notices());
            services.blocker.install(services.filters.load());
            services.blocker.install_notices(services.filters.load_notices());
        };
        if tokio::task::spawn_blocking(load).await.is_err() {
            tracing::error!("could not load the filter lists");
        }
    }
}

fn rules_of(settings: &SiteSettings) -> SiteRules {
    SiteRules {
        down: settings.shield_exempt,
        blocking: settings.blocking.map(|blocking| match blocking {
            SiteBlocking::Off => browser_core::Blocking::Off,
            SiteBlocking::Standard => browser_core::Blocking::Standard,
            SiteBlocking::Aggressive => browser_core::Blocking::Aggressive,
        }),
        https_upgrade: settings.https_upgrade,
        block_notices: settings.block_notices,
    }
}

fn doh_config(config: &BrowserConfig) -> Result<DohConfig, BrowserError> {
    DohConfig::from_config(config)
        .or_else(|error| {
            tracing::error!(%error, "using the default DNS-over-HTTPS configuration");
            DohConfig::from_config(&BrowserConfig::default())
        })
        .map_err(BrowserError::start)
}
