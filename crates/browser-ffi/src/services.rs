//! What the browser uses from several threads: settings, storage and the network.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use browser_core::{BrowserConfig, ConfigError};
use browser_net::{
    ContentBlocker, DohConfig, FilterError, FilterStore, HttpClient, PolicyEngine, Resolver,
    tls_config,
};
use browser_storage::{PrivateOverlay, SiteSettings, Storage};

use crate::thumbnails::Thumbnails;
use crate::types::BrowserError;

/// How often to look whether the filter lists are due for an update.
const FILTER_CHECK: Duration = Duration::from_secs(6 * 60 * 60);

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
}

impl Services {
    pub fn open(data_dir: &Path) -> Result<Self, BrowserError> {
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
        Ok(Self {
            policy: Arc::new(PolicyEngine::with_blocker(&config, blocker.clone())),
            client: HttpClient::with_resolver(resolver.clone(), tls),
            private: PrivateOverlay::new(storage.clone()),
            thumbnails: Thumbnails::new(data_dir.join("thumbnails")),
            filters: FilterStore::new(data_dir.join("filters")),
            config: RwLock::new(config),
            config_path,
            storage,
            blocker,
            resolver,
        })
    }

    pub fn config(&self) -> BrowserConfig {
        self.config.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Saves a changed configuration and applies it to everything but the tabs.
    pub fn change_config(
        &self,
        change: impl FnOnce(&BrowserConfig) -> BrowserConfig,
    ) -> Result<(), BrowserError> {
        let mut current = self.config.write().unwrap_or_else(PoisonError::into_inner);
        let config = change(&current);
        let doh = DohConfig::from_config(&config)
            .map_err(|error| BrowserError::Invalid(error.to_string()))?;
        config.save(&self.config_path).map_err(|error| match error {
            ConfigError::Invalid { .. } => BrowserError::Invalid(error.to_string()),
            _ => BrowserError::Storage(error.to_string()),
        })?;
        self.resolver.configure(doh);
        self.blocker.set_enabled(config.block_ads);
        self.policy.set_https_only(config.https_only);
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
    async fn install_filters(self: &Arc<Self>) {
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
