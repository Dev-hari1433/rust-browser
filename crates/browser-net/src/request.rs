//! Engine-independent description of a request about to be made.

use url::{Host, Url};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ResourceKind {
    /// The page itself.
    Document,
    /// A nested browsing context.
    Frame,
    Script,
    Style,
    Image,
    Font,
    Media,
    /// `fetch()`, `XMLHttpRequest`, beacons and event streams.
    Fetch,
    Worker,
    Other,
}

#[derive(Clone, Debug)]
pub struct RequestInfo {
    pub url: Url,
    pub method: String,
    pub kind: ResourceKind,
    /// URL of the page or frame that caused the request; `None` if unknown or for
    /// loads the user started.
    pub initiator: Option<Url>,
    /// Whether this request follows an HTTP redirect.
    pub is_redirect: bool,
}

impl RequestInfo {
    pub fn document(url: Url) -> Self {
        Self {
            url,
            method: "GET".into(),
            kind: ResourceKind::Document,
            initiator: None,
            is_redirect: false,
        }
    }
}

/// Whether a URL points at this device.
pub(crate) fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => {
            let domain = domain.trim_end_matches('.');
            domain == "localhost" || domain.ends_with(".localhost")
        },
        Some(Host::Ipv4(address)) => address.is_loopback() || address.is_unspecified(),
        Some(Host::Ipv6(address)) => {
            address.is_loopback() ||
                address.is_unspecified() ||
                address.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        },
        None => false,
    }
}

/// Whether a URL names an address that is only meaningful on the local network.
/// Hostnames that merely *resolve* to such an address are not detected.
pub(crate) fn is_private_network(url: &Url) -> bool {
    if is_loopback(url) {
        return true;
    }
    match url.host() {
        Some(Host::Domain(domain)) => domain.trim_end_matches('.').ends_with(".local"),
        Some(Host::Ipv4(address)) => address.is_private() || address.is_link_local(),
        Some(Host::Ipv6(address)) => match address.to_ipv4_mapped() {
            Some(v4) => v4.is_private() || v4.is_link_local(),
            None => address.is_unique_local() || address.is_unicast_link_local(),
        },
        None => false,
    }
}
