//! What the browser uses from several threads: settings, storage and the network.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant};

use browser_core::{BrowserConfig, CrashReports};
use browser_ext::{Extensions, UserScript, UserStyle};
use browser_net::{
    ContentBlocker, DohConfig, FilterError, FilterStore, HttpClient, PolicyEngine, Resolver,
    tls_config,
};
use browser_storage::{PrivateOverlay, SiteSettings, Storage, UserContentKind};

use crate::diagnostics::ConsoleLog;
use crate::saved::SavedPages;
use crate::thumbnails::Thumbnails;
use crate::types::BrowserError;

/// How often to look whether the filter lists are due for an update.
const FILTER_CHECK: Duration = Duration::from_secs(6 * 60 * 60);

/// What an ad or tracker takes on average, scripts and pictures together. Nobody can know
/// the size of something that was never loaded.
const AVERAGE_BLOCKED_BYTES: u64 = 40_000;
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
    pub policy: Arc<PolicyEngine>,
    pub resolver: Resolver,
    pub client: HttpClient,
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
        blocker.set_enabled(config.block_ads);
        match storage.exempt_sites() {
            Ok(sites) => blocker.replace_exempt(sites),
            Err(error) => tracing::error!(%error, "could not read the sites without a shield"),
        }
        let tls = tls_config([]).map_err(BrowserError::start)?;
        let resolver = Resolver::new(doh_config(&config)?, tls.clone());
        let policy = PolicyEngine::with_blocker(&config, blocker.clone());
        policy.log().set_detailed(config.developer_tools);
        let filters = FilterStore::new(data_dir.join("filters"));
        filters.set_annoyances(config.block_annoyances);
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
            resolver,
        };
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

    pub fn count_blocked(&self) {
        self.blocked.fetch_add(1, Ordering::Relaxed);
        self.blocked_unsaved.fetch_add(1, Ordering::Relaxed);
    }

    /// How much was blocked since the installation, and the bytes that probably saved.
    pub fn blocked_total(&self) -> (u64, u64) {
        let blocked = self.blocked.load(Ordering::Relaxed);
        (blocked, blocked.saturating_mul(AVERAGE_BLOCKED_BYTES))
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
        self.blocker.set_enabled(config.block_ads);
        self.policy.set_https_only(config.https_only);
        self.policy.set_strip_tracking(config.strip_tracking);
        self.policy.log().set_detailed(config.developer_tools);
        if !config.developer_tools {
            self.console.clear();
        }
        self.filters.set_annoyances(config.block_annoyances);
        self.extensions.set_force_dark(config.force_dark);
        *current = config;
        Ok(())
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
        self.blocker.set_exempt(site, settings.shield_exempt);
    }

    /// Forgets the choices that were made in private tabs.
    pub fn end_private_session(&self) {
        self.private.clear();
        match self.storage.exempt_sites() {
            Ok(sites) => self.blocker.replace_exempt(sites),
            Err(error) => tracing::error!(%error, "could not read the sites without a shield"),
        }
    }

    /// Loads the filter lists and keeps them up to date for as long as it runs.
    pub async fn maintain_filters(self: Arc<Self>) {
        self.install_filters().await;
        loop {
            if self.blocker.is_enabled()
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
        let load = move || services.blocker.install(services.filters.load());
        if tokio::task::spawn_blocking(load).await.is_err() {
            tracing::error!("could not load the filter lists");
        }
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
