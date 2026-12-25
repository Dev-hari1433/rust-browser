//! Removes from addresses what only serves to recognise the person who follows them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use percent_encoding::percent_decode_str;
use url::Url;

use crate::policy::{Decision, RequestPolicy};
use crate::request::{RequestInfo, ResourceKind};

/// Any parameter that starts like this.
const PREFIXES: &[&str] = &["utm_", "hsa_", "mtm_", "pk_", "matomo_", "oly_", "vero_", "__hs"];

/// Click and campaign identifiers that no page needs to show its content.
const NAMES: &[&str] = &[
    "_ga",
    "_gl",
    "_hsenc",
    "_hsmi",
    "_openstat",
    "dclid",
    "epik",
    "fb_action_ids",
    "fb_action_types",
    "fb_source",
    "fbclid",
    "gad_campaignid",
    "gad_source",
    "gbraid",
    "gclid",
    "gclsrc",
    "igsh",
    "igshid",
    "li_fat_id",
    "mc_cid",
    "mc_eid",
    "mkt_tok",
    "msclkid",
    "rb_clickid",
    "s_cid",
    "srsltid",
    "ttclid",
    "twclid",
    "wbraid",
    "wickedid",
    "yclid",
    "ysclid",
];

/// Names that are harmless, or even needed, on other sites.
const ON_SITES: &[(&[&str], &[&str])] = &[
    (&["youtube.com", "youtu.be", "youtube-nocookie.com"], &["si", "pp", "feature"]),
    (&["spotify.com"], &["si", "sp_cid", "nd"]),
    (&["soundcloud.com"], &["si"]),
    (&["twitter.com", "x.com"], &["s", "t", "ref_src", "ref_url"]),
    (&["tiktok.com"], &["is_from_webapp", "sender_device", "_r", "_t"]),
    (&["reddit.com"], &["share_id", "rdt"]),
    (&["linkedin.com"], &["trk", "trackingid", "lipi"]),
];

/// The address without tracking parameters, or `None` if it has none. Everything else
/// stays exactly as it was written, because sites may depend on it.
pub fn strip_tracking(url: &Url) -> Option<Url> {
    let query = url.query().filter(|_| matches!(url.scheme(), "http" | "https"))?;
    let host = url.host_str().unwrap_or_default();
    let of_site: Vec<&str> = ON_SITES
        .iter()
        .filter(|(sites, _)| sites.iter().any(|site| is_within(host, site)))
        .flat_map(|(_, names)| names.iter().copied())
        .collect();
    let kept: Vec<&str> =
        query.split('&').filter(|parameter| !is_tracking(parameter, &of_site)).collect();
    if kept.len() == query.split('&').count() {
        return None;
    }
    let mut clean = url.clone();
    clean.set_query((!kept.is_empty()).then(|| kept.join("&")).as_deref());
    Some(clean)
}

fn is_tracking(parameter: &str, of_site: &[&str]) -> bool {
    let name = parameter.split('=').next().unwrap_or_default();
    let name = percent_decode_str(name).decode_utf8_lossy().to_ascii_lowercase();
    PREFIXES.iter().any(|prefix| name.starts_with(prefix))
        || NAMES.contains(&name.as_str())
        || of_site.contains(&name.as_str())
}

fn is_within(host: &str, site: &str) -> bool {
    host.strip_suffix(site).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// Opens pages without the tracking parameters of the link that led to them.
///
/// Only pages: what they load themselves is up to the content blocker, and an address
/// that a script put together may be signed.
#[derive(Clone, Debug)]
pub struct TrackingParamPolicy(Arc<AtomicBool>);

impl TrackingParamPolicy {
    pub fn new(enabled: bool) -> Self {
        Self(Arc::new(AtomicBool::new(enabled)))
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.0.store(enabled, Ordering::Relaxed);
    }
}

impl RequestPolicy for TrackingParamPolicy {
    fn name(&self) -> &'static str {
        "tracking-parameters"
    }

    fn evaluate(&self, request: &RequestInfo) -> Option<Decision> {
        let applies = self.0.load(Ordering::Relaxed)
            && request.kind == ResourceKind::Document
            && request.method == "GET";
        applies.then(|| strip_tracking(&request.url))?.map(Decision::Clean)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(url: &str) -> Option<String> {
        strip_tracking(&Url::parse(url).unwrap()).map(String::from)
    }

    #[test]
    fn known_parameters_go_and_the_rest_stays_as_it_was() {
        for (dirty, clean) in [
            ("https://a.example/?utm_source=x&utm_medium=y", "https://a.example/"),
            ("https://a.example/p?id=7&fbclid=abc#part", "https://a.example/p?id=7#part"),
            ("https://a.example/?q=a%20b+c&gclid=1&&x", "https://a.example/?q=a%20b+c&&x"),
            ("https://a.example/?UTM_Source=x&b=2", "https://a.example/?b=2"),
            ("https://a.example/?%75tm_source=x&b=2", "https://a.example/?b=2"),
            ("https://a.example/?mc_cid=1&mc_eid=2&igshid=3&page=4", "https://a.example/?page=4"),
            ("https://youtu.be/abc?si=track&t=30", "https://youtu.be/abc?t=30"),
            ("https://open.spotify.com/track/1?si=2", "https://open.spotify.com/track/1"),
        ] {
            assert_eq!(strip(dirty).as_deref(), Some(clean), "for {dirty}");
        }
    }

    #[test]
    fn other_addresses_are_left_alone() {
        for url in [
            "https://a.example/",
            "https://a.example/?q=utm_source",
            "https://a.example/?si=units",
            "https://notyoutube.com/?si=1",
            "https://a.example/?gclidx=1",
            "data:text/html,?utm_source=x",
        ] {
            assert_eq!(strip(url), None, "for {url}");
        }
    }

    #[test]
    fn only_page_loads_are_changed_and_only_when_wanted() {
        let policy = TrackingParamPolicy::new(true);
        let url = Url::parse("https://a.example/?fbclid=1").unwrap();
        let page = RequestInfo::document(url);
        assert_eq!(
            policy.evaluate(&page),
            Some(Decision::Clean(Url::parse("https://a.example/").unwrap()))
        );
        let script = RequestInfo { kind: ResourceKind::Script, ..page.clone() };
        let form = RequestInfo { method: "POST".into(), ..page.clone() };
        assert_eq!((policy.evaluate(&script), policy.evaluate(&form)), (None, None));
        policy.set_enabled(false);
        assert_eq!(policy.evaluate(&page), None);
    }
}
