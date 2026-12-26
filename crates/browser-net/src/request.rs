//! Engine-independent description of a request about to be made.

use std::net::{IpAddr, Ipv4Addr};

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
    /// Tells a server something without waiting for an answer.
    Ping,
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
    /// Address of the page shown in the tab, which decides whose rules apply.
    pub page: Option<Url>,
    /// The name behind the name of the host (CNAME), if it was looked up.
    pub canonical: Option<String>,
    /// Whether this request follows an HTTP redirect.
    pub is_redirect: bool,
    /// Whether a private tab makes it, so that no log may mention it.
    pub private: bool,
}

impl RequestInfo {
    pub fn document(url: Url) -> Self {
        Self {
            url,
            method: "GET".into(),
            kind: ResourceKind::Document,
            initiator: None,
            page: None,
            canonical: None,
            is_redirect: false,
            private: false,
        }
    }
}

/// Whether a URL points at this device.
pub(crate) fn is_loopback(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => is_localhost(domain),
        Some(Host::Ipv4(address)) => is_loopback_address(address.into()),
        Some(Host::Ipv6(address)) => is_loopback_address(address.into()),
        None => false,
    }
}

/// Whether a URL names something that is only meaningful on the local network.
/// Public names that *resolve* to such an address are caught later, when the
/// [`Resolver`](crate::Resolver) looks them up.
pub(crate) fn is_private_network(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(domain)) => is_local_name(domain),
        Some(Host::Ipv4(address)) => is_private_address(address.into()),
        Some(Host::Ipv6(address)) => is_private_address(address.into()),
        None => false,
    }
}

pub(crate) fn is_localhost(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    name == "localhost" || name.ends_with(".localhost")
}

/// Names that no public DNS server can answer for: special-use suffixes, the ones
/// home routers hand out, and single labels such as `printer`.
pub(crate) fn is_local_name(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    match name.rsplit_once('.') {
        None => true,
        Some((rest, suffix)) => {
            matches!(suffix, "localhost" | "local" | "lan" | "internal" | "home")
                || (suffix == "arpa" && (rest == "home" || rest.ends_with(".home")))
        }
    }
}

fn is_loopback_address(address: IpAddr) -> bool {
    match embedded_ipv4(address) {
        IpAddr::V4(v4) => v4.octets()[0] == 127 || v4.octets()[0] == 0,
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
    }
}

/// Whether an address is not reachable over the public internet: this device, the
/// local network, a carrier's internal network, or a reserved range.
pub(crate) fn is_private_address(address: IpAddr) -> bool {
    if is_loopback_address(address) {
        return true;
    }
    match embedded_ipv4(address) {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            v4.is_private()
                || v4.is_link_local()
                || v4.is_multicast()
                // 100.64.0.0/10, carrier-grade NAT (RFC 6598).
                || (a == 100 && b & 0xc0 == 64)
                // 192.0.0.0/24, protocol assignments (RFC 6890).
                || (a == 192 && b == 0 && c == 0)
                // 198.18.0.0/15, benchmarking (RFC 2544).
                || (a == 198 && b & 0xfe == 18)
                // 240.0.0.0/4, reserved, and broadcast.
                || a >= 240
        }
        IpAddr::V6(v6) => {
            v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_multicast()
                // fec0::/10, the deprecated site-local range.
                || v6.segments()[0] & 0xffc0 == 0xfec0
        }
    }
}

/// Unwraps IPv6 addresses that merely carry an IPv4 one, so that `::ffff:10.0.0.1`
/// and its NAT64 and 6to4 forms are judged as 10.0.0.1.
fn embedded_ipv4(address: IpAddr) -> IpAddr {
    let IpAddr::V6(v6) = address else {
        return address;
    };
    let from = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        IpAddr::V4(Ipv4Addr::new(a, b, c, d))
    };
    match v6.segments() {
        [0, 0, 0, 0, 0, 0xffff, high, low] | [0x64, 0xff9b, 0, 0, 0, 0, high, low] => {
            from(high, low)
        }
        [0x2002, high, low, ..] => from(high, low),
        _ => address,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses_are_recognised_in_every_disguise() {
        for private in [
            "127.0.0.1",
            "0.0.0.0",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "198.19.0.1",
            "255.255.255.255",
            "224.0.0.251",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "fec0::1",
            "ff02::fb",
            "::ffff:192.168.1.1",
            "64:ff9b::10.0.0.1",
            "2002:7f00:1::",
        ] {
            assert!(is_private_address(private.parse().unwrap()), "{private}");
        }
        for public in [
            "1.1.1.1",
            "100.63.0.1",
            "100.128.0.1",
            "172.32.0.1",
            "198.20.0.1",
            "2606:4700::1111",
            "::ffff:1.1.1.1",
            "64:ff9b::1.1.1.1",
        ] {
            assert!(!is_private_address(public.parse().unwrap()), "{public}");
        }
    }

    #[test]
    fn local_names() {
        for local in ["localhost", "app.localhost.", "nas", "router.lan", "a.home.arpa", "tv.local"]
        {
            assert!(is_local_name(local), "{local}");
        }
        for public in ["example.com", "local.example", "1.in-addr.arpa", "notlocal.dev"] {
            assert!(!is_local_name(public), "{public}");
        }
    }
}
