//! Names of hosts.

/// The part of a host's name that somebody registered, and that says whose site it is:
/// `example.co.uk` of `accounts.example.co.uk`. The whole host if it has no such part, such as an
/// IP address or `localhost`.
pub fn registrable_domain(host: &str) -> &str {
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return host;
    }
    addr::parse_domain_name(host).ok().and_then(|name| name.root()).unwrap_or(host)
}

#[cfg(test)]
mod tests {
    use super::registrable_domain;

    #[test]
    fn finds_whose_site_it_is() {
        for (host, domain) in [
            ("www.youtube.com", "youtube.com"),
            ("accounts.example.co.uk", "example.co.uk"),
            ("paypal.com.evil.example", "evil.example"),
            ("someone.github.io", "someone.github.io"),
            ("example.org", "example.org"),
            ("localhost", "localhost"),
            ("192.168.1.10", "192.168.1.10"),
            ("[::1]", "[::1]"),
            ("co.uk", "co.uk"),
            ("", ""),
        ] {
            assert_eq!(registrable_domain(host), domain, "{host}");
        }
    }
}
