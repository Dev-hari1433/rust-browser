//! Which addresses a script or style is for.

use std::fmt;
use std::str::FromStr;

use thiserror::Error;
use url::{Host, Url};

const MAX_PATTERN: usize = 2048;

#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum PatternError {
    #[error("`{0}` is not a pattern such as https://*.example.com/*")]
    Pattern(String),
    #[error("`{0}` is not a site such as example.com")]
    Site(String),
}

/// A pattern as in `@match`: a scheme, a host that may start with `*.`, and a path in
/// which `*` stands for anything.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MatchPattern {
    /// `None` for both HTTP and HTTPS.
    scheme: Option<String>,
    host: HostPattern,
    path: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum HostPattern {
    Any,
    Exactly(String),
    /// The host itself, or anything below it.
    Within(String),
}

impl HostPattern {
    fn matches(&self, host: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Exactly(only) => host == only,
            Self::Within(parent) => is_within(host, parent),
        }
    }
}

fn is_within(host: &str, parent: &str) -> bool {
    host.strip_suffix(parent).is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

impl FromStr for MatchPattern {
    type Err = PatternError;

    fn from_str(text: &str) -> Result<Self, PatternError> {
        let text = text.trim();
        let invalid = || PatternError::Pattern(text.chars().take(100).collect());
        if text.len() > MAX_PATTERN {
            return Err(invalid());
        }
        if matches!(text, "<all_urls>" | "*") {
            return Ok(Self { scheme: None, host: HostPattern::Any, path: "/*".into() });
        }
        let (scheme, rest) = text.split_once("://").ok_or_else(invalid)?;
        let scheme = match scheme {
            "*" | "http*" => None,
            "http" | "https" => Some(scheme.to_owned()),
            _ => return Err(invalid()),
        };
        let (host, path) = rest.split_at(rest.find('/').ok_or_else(invalid)?);
        let host = match host.strip_prefix("*.") {
            _ if host == "*" => HostPattern::Any,
            Some(parent) => HostPattern::Within(normal_host(parent).ok_or_else(invalid)?),
            None => HostPattern::Exactly(normal_host(host).ok_or_else(invalid)?),
        };
        Ok(Self { scheme, host, path: path.to_owned() })
    }
}

impl MatchPattern {
    pub fn matches(&self, url: &Url) -> bool {
        let scheme_matches = match &self.scheme {
            Some(scheme) => url.scheme() == scheme,
            None => matches!(url.scheme(), "http" | "https"),
        };
        let mut path = url.path().to_owned();
        if let Some(query) = url.query() {
            path.push('?');
            path.push_str(query);
        }
        scheme_matches
            && self.host.matches(url.host_str().unwrap_or_default())
            && matches_glob(&self.path, &path)
    }
}

/// Written the way addresses are compared, or `None` if it is no host.
fn normal_host(host: &str) -> Option<String> {
    if host.contains(['*', '@', ':', '?', '#']) {
        return None;
    }
    match Host::parse(host).ok()? {
        Host::Domain(domain) if domain.is_empty() => None,
        host => Some(host.to_string()),
    }
}

/// `*` stands for any text. Takes the shortest match for each, which is enough because
/// only the last one has to reach the end.
fn matches_glob(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else { return false };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else { return rest.is_empty() };
    for part in parts {
        match rest.find(part) {
            Some(at) => rest = rest.get(at + part.len()..).unwrap_or_default(),
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// A host with everything below it, or every site.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Site(Option<String>);

impl Site {
    pub fn contains(&self, url: &Url) -> bool {
        match &self.0 {
            Some(site) => is_within(url.host_str().unwrap_or_default(), site),
            None => true,
        }
    }
}

impl fmt::Display for Site {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.0.as_deref().unwrap_or("*"))
    }
}

impl FromStr for Site {
    type Err = PatternError;

    /// Takes a host, an address, or `*` for every site.
    fn from_str(text: &str) -> Result<Self, PatternError> {
        let text = text.trim();
        if text == "*" {
            return Ok(Self(None));
        }
        let host = match Url::parse(text) {
            Ok(url) if matches!(url.scheme(), "http" | "https") => {
                url.host_str().map(str::to_owned)
            }
            _ => normal_host(text.trim_start_matches("*.").trim_end_matches('/')),
        };
        let host = host.map(|host| host.trim_start_matches("www.").to_owned());
        match host.filter(|host| !host.is_empty()) {
            Some(host) => Ok(Self(Some(host))),
            None => Err(PatternError::Site(text.chars().take(100).collect())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, url: &str) -> bool {
        pattern.parse::<MatchPattern>().unwrap().matches(&Url::parse(url).unwrap())
    }

    #[test]
    fn patterns_follow_the_rules_of_user_scripts() {
        for (pattern, url, expected) in [
            ("https://a.example/*", "https://a.example/x?y=1", true),
            ("https://a.example/*", "http://a.example/", false),
            ("https://a.example/*", "https://www.a.example/", false),
            ("*://*.a.example/*", "http://a.example/", true),
            ("*://*.a.example/*", "https://b.c.a.example/", true),
            ("*://*.a.example/*", "https://nota.example/", false),
            ("*://*/*", "https://a.example/", true),
            ("*://*/*", "data:text/html,x", false),
            ("<all_urls>", "http://a.example/", true),
            ("https://a.example/news/*/print", "https://a.example/news/1/2/print", true),
            ("https://a.example/news/*/print", "https://a.example/news/1/printer", false),
            ("https://a.example/one", "https://a.example/one", true),
            ("https://a.example/one", "https://a.example/one/two", false),
            ("https://a.example/*?q=*", "https://a.example/find?q=x", true),
            ("https://A.Example/*", "https://a.example/", true),
            ("https://bücher.example/*", "https://xn--bcher-kva.example/", true),
            ("https://a.example/a*a", "https://a.example/a", false),
        ] {
            assert_eq!(matches(pattern, url), expected, "{pattern} on {url}");
        }
    }

    #[test]
    fn broken_patterns_are_refused() {
        for pattern in [
            "",
            "a.example",
            "https://a.example",
            "ftp://a.example/*",
            "https:///*",
            "https://a.*/*",
            "https://a*.example/*",
            "/regex/",
        ] {
            assert!(pattern.parse::<MatchPattern>().is_err(), "{pattern}");
        }
    }

    #[test]
    fn sites_can_be_written_in_several_ways() {
        for text in ["a.example", " https://www.a.example/path ", "*.a.example", "A.example/"] {
            assert_eq!(text.parse::<Site>().unwrap().to_string(), "a.example", "{text}");
        }
        let site: Site = "a.example".parse().unwrap();
        let contains = |url: &str| site.contains(&Url::parse(url).unwrap());
        assert!(contains("https://a.example/") && contains("http://m.a.example/x"));
        assert!(!contains("https://ba.example/"));
        let all: Site = "*".parse().unwrap();
        assert!(all.contains(&Url::parse("https://b.example/").unwrap()));
        for text in ["", " ", "a b", "javascript:x", "a.example/path"] {
            assert!(text.parse::<Site>().is_err(), "{text}");
        }
    }
}
