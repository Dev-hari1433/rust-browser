//! The decision made for every request, and the policies that make it.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError, RwLock};

use browser_core::BrowserConfig;
use url::Url;

use crate::blocker::{AdblockPolicy, ContentBlocker};
use crate::log::RequestLog;
use crate::request::{RequestInfo, ResourceKind, is_loopback, is_private_network};
use crate::shields::Shields;
use crate::stats::{Counters, PolicyStats};
use crate::tracking::TrackingParamPolicy;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BlockReason {
    /// The host, or a parent domain of it, is on a blocklist.
    BlockedHost(String),
    /// A public page tried to reach a device on the local network.
    PrivateNetwork,
    /// The request is unencrypted and cannot be upgraded.
    Insecure,
    /// An ad or tracker rule matched.
    Filter(String),
}

impl fmt::Display for BlockReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BlockedHost(host) => write!(formatter, "{host} is on your blocklist"),
            Self::PrivateNetwork => {
                formatter.write_str("a public site tried to reach your local network")
            }
            Self::Insecure => formatter.write_str("the connection would not be encrypted"),
            Self::Filter(rule) => write!(formatter, "blocked by filter {rule}"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Decision {
    Allow,
    Block(BlockReason),
    /// Load this URL instead, which is the same over HTTPS.
    Upgrade(Url),
    /// Load this URL instead, which is the same without tracking parameters.
    Clean(Url),
    /// Answer locally, for example with an inert stand-in for a tracking script.
    Respond {
        content_type: Cow<'static, str>,
        body: Cow<'static, [u8]>,
    },
}

/// One rule in the chain. Runs synchronously for every request, so it must be
/// fast and must not block.
pub trait RequestPolicy: Send + Sync {
    fn name(&self) -> &'static str;

    /// Returns `None` to leave the decision to the next policy.
    fn evaluate(&self, request: &RequestInfo) -> Option<Decision>;
}

/// Runs policies in order; the first one with an opinion wins.
#[derive(Default)]
pub struct PolicyEngine {
    policies: Vec<Box<dyn RequestPolicy>>,
    /// Sites that the user opened without encryption, until the app ends.
    insecure: Arc<RwLock<HashSet<String>>>,
    tracking: Option<TrackingParamPolicy>,
    counters: Counters,
    log: RequestLog,
}

impl fmt::Debug for PolicyEngine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<_> = self.policies.iter().map(|policy| policy.name()).collect();
        formatter
            .debug_struct("PolicyEngine")
            .field("policies", &names)
            .field("counters", &self.counters)
            .finish()
    }
}

impl PolicyEngine {
    /// The built-in policies, as configured by the user.
    pub fn from_config(config: &BrowserConfig) -> Self {
        Self::build(config, None)
    }

    /// Like [`from_config`](Self::from_config), and also blocks ads and trackers.
    pub fn with_blocker(config: &BrowserConfig, blocker: ContentBlocker) -> Self {
        Self::build(config, Some(blocker))
    }

    fn build(config: &BrowserConfig, blocker: Option<ContentBlocker>) -> Self {
        let mut engine = Self::default();
        let shields = match &blocker {
            Some(blocker) => blocker.shields().clone(),
            None => Shields::from_config(config),
        };
        engine.push(HostBlocklist::new(&config.blocked_hosts));
        engine.push(PrivateNetworkGuard);
        let tracking = TrackingParamPolicy::new(config.strip_tracking);
        engine.push(tracking.clone());
        engine.tracking = Some(tracking);
        // Before the upgrade, which would otherwise let plain-HTTP ads through.
        if let Some(blocker) = blocker {
            engine.push(AdblockPolicy(blocker));
        }
        engine.push(HttpsUpgrade { shields, allowed: engine.insecure.clone() });
        engine
    }

    /// Loads this host as it is from now on, encrypted or not.
    pub fn allow_insecure(&self, host: &str) {
        self.insecure.write().unwrap_or_else(PoisonError::into_inner).insert(host.to_owned());
    }

    /// Whether to remove tracking parameters from the addresses of pages. Only for
    /// engines made from a configuration.
    pub fn set_strip_tracking(&self, enabled: bool) {
        if let Some(tracking) = &self.tracking {
            tracking.set_enabled(enabled);
        }
    }

    /// What was decided recently.
    pub fn log(&self) -> &RequestLog {
        &self.log
    }

    /// Adds a policy that runs after the existing ones.
    pub fn push(&mut self, policy: impl RequestPolicy + 'static) {
        self.policies.push(Box::new(policy));
    }

    /// What would be decided, without counting it as a request.
    pub fn evaluate(&self, request: &RequestInfo) -> Decision {
        self.policies
            .iter()
            .find_map(|policy| {
                let decision = policy.evaluate(request)?;
                // Hosts only: full URLs do not belong in the device log.
                let host = request.url.host_str();
                tracing::debug!(policy = policy.name(), host, kind = ?request.kind, "matched");
                Some(decision)
            })
            .unwrap_or(Decision::Allow)
    }

    /// Decides about a request that is being made now.
    pub fn decide(&self, request: &RequestInfo) -> Decision {
        let decision = self.evaluate(request);
        let counter = match decision {
            Decision::Allow => &self.counters.allowed,
            Decision::Block(_) | Decision::Respond { .. } => &self.counters.blocked,
            Decision::Upgrade(_) => &self.counters.upgraded,
            Decision::Clean(_) => &self.counters.cleaned,
        };
        counter.fetch_add(1, Ordering::Relaxed);
        self.log.record(request, &decision);
        decision
    }

    pub fn stats(&self) -> PolicyStats {
        self.counters.snapshot()
    }
}

/// Blocks listed hosts and all of their subdomains.
#[derive(Debug, Default)]
pub struct HostBlocklist {
    hosts: HashSet<String>,
}

impl HostBlocklist {
    /// Entries are normalised the way URLs are; ones that are not hosts are skipped.
    pub fn new<S: AsRef<str>>(hosts: impl IntoIterator<Item = S>) -> Self {
        let hosts = hosts
            .into_iter()
            .filter_map(|host| {
                let host = host.as_ref().trim().trim_start_matches("*.").trim_matches('.');
                match url::Host::parse(host) {
                    Ok(parsed) => Some(parsed.to_string()),
                    Err(error) => {
                        tracing::warn!(host, %error, "ignoring invalid blocklist entry");
                        None
                    }
                }
            })
            .collect();
        Self { hosts }
    }

    fn matching(&self, url: &Url) -> Option<&str> {
        let mut candidate = url.host_str()?.trim_end_matches('.');
        loop {
            if let Some(found) = self.hosts.get(candidate) {
                return Some(found);
            }
            // Walking up the labels of an IP address would be meaningless, but
            // also harmless: no suffix of one is a valid blocklist entry.
            candidate = candidate.split_once('.')?.1;
        }
    }
}

impl RequestPolicy for HostBlocklist {
    fn name(&self) -> &'static str {
        "host-blocklist"
    }

    fn evaluate(&self, request: &RequestInfo) -> Option<Decision> {
        self.matching(&request.url)
            .map(|host| Decision::Block(BlockReason::BlockedHost(host.to_owned())))
    }
}

/// Upgrades plain-HTTP requests to HTTPS. Local addresses are exempt because
/// routers and development servers usually have no certificate, and so are the hosts that
/// are listed here.
#[derive(Debug, Default)]
pub struct HttpsUpgrade {
    shields: Shields,
    allowed: Arc<RwLock<HashSet<String>>>,
}

impl RequestPolicy for HttpsUpgrade {
    fn name(&self) -> &'static str {
        "https-upgrade"
    }

    fn evaluate(&self, request: &RequestInfo) -> Option<Decision> {
        if request.url.scheme() != "http" || is_private_network(&request.url) {
            return None;
        }
        // The page decides about what belongs to it.
        if !self.shields.upgrades(request.page.as_ref().unwrap_or(&request.url)) {
            return None;
        }
        let allowed = self.allowed.read().unwrap_or_else(PoisonError::into_inner);
        if request.url.host_str().is_some_and(|host| allowed.contains(host)) {
            return None;
        }
        let mut upgraded = request.url.clone();
        upgraded.set_scheme("https").ok()?;
        Some(Decision::Upgrade(upgraded))
    }
}

/// Stops public pages from probing routers, printers and services on this phone.
///
/// Recognises literal addresses and local names. Public names that resolve to a
/// private address (DNS rebinding) are refused by the [`Resolver`](crate::Resolver).
#[derive(Debug)]
pub struct PrivateNetworkGuard;

impl RequestPolicy for PrivateNetworkGuard {
    fn name(&self) -> &'static str {
        "private-network-guard"
    }

    fn evaluate(&self, request: &RequestInfo) -> Option<Decision> {
        // Typing or following a link to a local address is the user's choice.
        if request.kind == ResourceKind::Document {
            return None;
        }
        let page = request.initiator.as_ref()?;
        let page_is_public = matches!(page.scheme(), "http" | "https") && !is_private_network(page);
        // A LAN page may use the LAN, but not services on this device.
        let crosses_boundary = (page_is_public && is_private_network(&request.url))
            || (!is_loopback(page) && is_loopback(&request.url));
        crosses_boundary.then_some(Decision::Block(BlockReason::PrivateNetwork))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shields::SiteRules;

    fn request(url: &str) -> RequestInfo {
        RequestInfo::document(Url::parse(url).unwrap())
    }

    fn subresource(page: &str, url: &str) -> RequestInfo {
        RequestInfo {
            kind: ResourceKind::Fetch,
            initiator: Some(Url::parse(page).unwrap()),
            ..request(url)
        }
    }

    #[test]
    fn blocklist_matches_whole_labels_only() {
        let list = HostBlocklist::new(["Ads.Example", "*.tracker.test", "bücher.example", "a b"]);
        for blocked in [
            "https://ads.example/x.js",
            "https://cdn.ads.example/",
            "https://ads.example./",
            "https://tracker.test/",
            "https://xn--bcher-kva.example/",
        ] {
            assert!(list.evaluate(&request(blocked)).is_some(), "{blocked}");
        }
        for allowed in
            ["https://badads.example/", "https://example/", "data:text/plain,ads.example"]
        {
            assert!(list.evaluate(&request(allowed)).is_none(), "{allowed}");
        }
    }

    #[test]
    fn https_upgrade_keeps_everything_but_the_scheme() {
        assert_eq!(
            HttpsUpgrade::default().evaluate(&request("http://example.com/a?b=c#d")),
            Some(Decision::Upgrade(Url::parse("https://example.com/a?b=c#d").unwrap()))
        );
        for exempt in
            ["https://example.com/", "http://localhost:8080/", "http://192.168.0.1/", "about:blank"]
        {
            assert_eq!(HttpsUpgrade::default().evaluate(&request(exempt)), None, "{exempt}");
        }
    }

    #[test]
    fn private_network_boundaries() {
        let guard = |page, url| PrivateNetworkGuard.evaluate(&subresource(page, url)).is_some();
        assert!(guard("https://example.com/", "http://192.168.1.1/admin"));
        assert!(guard("https://example.com/", "http://printer.local/"));
        assert!(guard("https://example.com/", "http://[::ffff:127.0.0.1]/"));
        assert!(guard("https://example.com/", "http://[fe80::1]/"));
        assert!(guard("http://192.168.1.1/", "http://localhost:5555/"));
        assert!(!guard("http://192.168.1.1/", "http://192.168.1.2/"));
        assert!(!guard("http://localhost:3000/", "http://127.0.0.1:4000/"));
        assert!(!guard("https://example.com/", "https://cdn.example.net/"));
        assert!(PrivateNetworkGuard.evaluate(&request("http://192.168.1.1/")).is_none());
    }

    #[test]
    fn first_opinion_wins_and_is_counted() {
        struct Stub;
        impl RequestPolicy for Stub {
            fn name(&self) -> &'static str {
                "stub"
            }
            fn evaluate(&self, request: &RequestInfo) -> Option<Decision> {
                (request.kind == ResourceKind::Script).then_some(Decision::Respond {
                    content_type: "text/javascript".into(),
                    body: Cow::Borrowed(b""),
                })
            }
        }
        let mut engine = PolicyEngine::from_config(&BrowserConfig {
            blocked_hosts: vec!["ads.example".into()],
            ..Default::default()
        });
        engine.push(Stub);

        // The blocklist runs before the upgrade, so no request is ever made.
        assert!(matches!(engine.decide(&request("http://ads.example/")), Decision::Block(_)));
        assert!(matches!(engine.decide(&request("http://ok.example/")), Decision::Upgrade(_)));
        assert_eq!(engine.decide(&request("https://ok.example/")), Decision::Allow);
        let script = RequestInfo {
            kind: ResourceKind::Script,
            ..subresource("https://ok.example/", "https://ok.example/x.js")
        };
        assert!(matches!(engine.decide(&script), Decision::Respond { .. }));
        assert_eq!(engine.stats(), PolicyStats { allowed: 1, blocked: 2, upgraded: 1, cleaned: 0 });
    }

    #[test]
    fn ads_are_blocked_rather_than_upgraded() {
        let engine = PolicyEngine::with_blocker(&BrowserConfig::default(), ContentBlocker::new());
        let ad = subresource("https://news.example/", "http://ad.doubleclick.net/x");
        assert!(matches!(engine.decide(&ad), Decision::Block(BlockReason::Filter(_))));
        let other = subresource("https://news.example/", "http://cdn.example/x");
        assert!(matches!(engine.decide(&other), Decision::Upgrade(_)));
    }

    #[test]
    fn a_site_can_be_opened_without_encryption() {
        let engine = PolicyEngine::from_config(&BrowserConfig::default());
        engine.allow_insecure("old.example");
        assert_eq!(engine.evaluate(&request("http://old.example/a")), Decision::Allow);
        assert!(matches!(engine.evaluate(&request("http://new.example/")), Decision::Upgrade(_)));
    }

    #[test]
    fn https_only_can_be_turned_off() {
        let engine =
            PolicyEngine::from_config(&BrowserConfig { https_only: false, ..Default::default() });
        assert_eq!(engine.decide(&request("http://example.com/")), Decision::Allow);
    }

    #[test]
    fn one_site_can_stay_unencrypted_with_all_that_belongs_to_it() {
        let blocker = ContentBlocker::new();
        let rules = SiteRules { https_upgrade: Some(false), ..Default::default() };
        blocker.shields().set_site("old.example", rules);
        let engine = PolicyEngine::with_blocker(&BrowserConfig::default(), blocker);
        assert_eq!(engine.evaluate(&request("http://www.old.example/")), Decision::Allow);
        let page = Some(Url::parse("http://old.example/").unwrap());
        let picture = |page| RequestInfo { page, ..request("http://cdn.example/x.png") };
        assert_eq!(engine.evaluate(&picture(page)), Decision::Allow);
        assert!(matches!(engine.evaluate(&picture(None)), Decision::Upgrade(_)));
    }
}
