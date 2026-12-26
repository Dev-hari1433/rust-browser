//! The key under which per-site settings are kept.

use url::Url;

/// Host of a web page without a leading `www.`, or `None` for anything that is not
/// a website. Subdomains otherwise count as separate sites.
pub fn site_of(url: &Url) -> Option<String> {
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?.trim_end_matches('.');
    Some(host.strip_prefix("www.").unwrap_or(host).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn websites_have_a_site_and_nothing_else_does() {
        let site = |url: &str| site_of(&Url::parse(url).unwrap());
        assert_eq!(site("https://www.Example.com:8080/a?b").as_deref(), Some("example.com"));
        assert_eq!(site("http://news.example.com./").as_deref(), Some("news.example.com"));
        assert_eq!(site("about:blank"), None);
        assert_eq!(site("data:text/html,x"), None);
    }
}
