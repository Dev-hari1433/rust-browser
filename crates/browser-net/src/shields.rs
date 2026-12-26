//! What the user chose to have blocked: everywhere, and on single sites.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use browser_core::{Blocking, BrowserConfig, site_of};
use url::Url;

/// The choices for one site. `None` stands for what applies everywhere.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SiteRules {
    /// No ads, trackers or cookie notices are blocked here, whatever the rest says.
    pub down: bool,
    pub blocking: Option<Blocking>,
    pub https_upgrade: Option<bool>,
    pub block_notices: Option<bool>,
}

/// Clones share the same choices.
#[derive(Clone, Debug, Default)]
pub struct Shields(Arc<RwLock<Choices>>);

#[derive(Debug)]
struct Choices {
    blocking: Blocking,
    https_upgrade: bool,
    block_notices: bool,
    /// Named as by [`site_of`].
    sites: HashMap<String, SiteRules>,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            blocking: Blocking::Standard,
            https_upgrade: true,
            block_notices: false,
            sites: HashMap::new(),
        }
    }
}

impl Shields {
    pub fn from_config(config: &BrowserConfig) -> Self {
        let shields = Self::default();
        shields.configure(config);
        shields
    }

    /// Changes what applies to sites without a choice of their own.
    pub fn configure(&self, config: &BrowserConfig) {
        let mut choices = self.write();
        choices.blocking = config.blocking();
        choices.https_upgrade = config.https_only;
        choices.block_notices = config.block_annoyances;
    }

    pub fn set_site(&self, site: &str, rules: SiteRules) {
        let mut choices = self.write();
        if rules == SiteRules::default() {
            choices.sites.remove(site);
        } else {
            choices.sites.insert(site.to_owned(), rules);
        }
    }

    pub fn replace_sites(&self, sites: impl IntoIterator<Item = (String, SiteRules)>) {
        let sites = sites.into_iter().collect();
        self.write().sites = sites;
    }

    /// How much is blocked on this page. Only websites have ads.
    pub fn blocking(&self, page: &Url) -> Blocking {
        let Some(site) = site_of(page) else { return Blocking::Off };
        let choices = self.read();
        let rules = choices.sites.get(&site).copied().unwrap_or_default();
        if rules.down { Blocking::Off } else { rules.blocking.unwrap_or(choices.blocking) }
    }

    /// Whether cookie notices are blocked on this page.
    pub fn blocks_notices(&self, page: &Url) -> bool {
        let Some(site) = site_of(page) else { return false };
        let choices = self.read();
        let rules = choices.sites.get(&site).copied().unwrap_or_default();
        !rules.down && rules.block_notices.unwrap_or(choices.block_notices)
    }

    /// Whether pages of the site behind this address have to be encrypted. That has
    /// nothing to do with ads, so it holds with the shield down as well.
    pub fn upgrades(&self, page: &Url) -> bool {
        let choices = self.read();
        let rules = site_of(page).and_then(|site| choices.sites.get(&site)?.https_upgrade);
        rules.unwrap_or(choices.https_upgrade)
    }

    /// Whether the rules against cookie notices are needed at all.
    pub fn wants_notices(&self) -> bool {
        let choices = self.read();
        choices.block_notices
            || choices.sites.values().any(|rules| rules.block_notices == Some(true))
    }

    /// Whether the rules against ads are needed at all.
    pub fn wants_blocking(&self) -> bool {
        let choices = self.read();
        let blocks = |blocking| blocking != Blocking::Off;
        blocks(choices.blocking)
            || choices.sites.values().any(|rules| rules.blocking.is_some_and(blocks))
    }

    /// Whether blocking is strict anywhere.
    pub fn wants_strict_blocking(&self) -> bool {
        let choices = self.read();
        choices.blocking == Blocking::Aggressive
            || choices.sites.values().any(|site| site.blocking == Some(Blocking::Aggressive))
    }

    fn read(&self) -> RwLockReadGuard<'_, Choices> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write(&self) -> RwLockWriteGuard<'_, Choices> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn a_site_can_differ_from_the_rest() {
        let shields = Shields::from_config(&BrowserConfig::default());
        let (page, other) = (url("https://www.news.example/a"), url("https://other.example/"));
        assert_eq!(shields.blocking(&page), Blocking::Standard);
        assert!(shields.upgrades(&page) && !shields.blocks_notices(&page));
        assert!(!shields.wants_notices());

        let rules = SiteRules {
            down: false,
            blocking: Some(Blocking::Aggressive),
            https_upgrade: Some(false),
            block_notices: Some(true),
        };
        shields.set_site("news.example", rules);
        assert_eq!(shields.blocking(&page), Blocking::Aggressive);
        assert!(!shields.upgrades(&page) && shields.blocks_notices(&page));
        assert_eq!(shields.blocking(&other), Blocking::Standard);
        assert!(shields.upgrades(&other) && !shields.blocks_notices(&other));
        assert!(shields.wants_notices());

        shields.set_site("news.example", SiteRules { down: true, ..rules });
        assert_eq!(shields.blocking(&page), Blocking::Off);
        assert!(!shields.blocks_notices(&page));
        shields.replace_sites([]);
        assert_eq!(shields.blocking(&page), Blocking::Standard);
    }

    #[test]
    fn a_site_can_be_protected_while_the_rest_is_not() {
        let config = BrowserConfig { block_ads: false, https_only: false, ..Default::default() };
        let shields = Shields::from_config(&config);
        let page = url("http://news.example/");
        assert_eq!(shields.blocking(&page), Blocking::Off);
        assert!(!shields.wants_blocking() && !shields.upgrades(&page));
        let rules = SiteRules {
            blocking: Some(Blocking::Standard),
            https_upgrade: Some(true),
            ..Default::default()
        };
        shields.set_site("news.example", rules);
        assert_eq!(shields.blocking(&page), Blocking::Standard);
        assert!(shields.wants_blocking() && shields.upgrades(&page));
        assert_eq!(shields.blocking(&url("about:blank")), Blocking::Off);
    }
}
