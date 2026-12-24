//! Turns what the user typed in the URL bar into a URL to load.

use std::net::{Ipv4Addr, Ipv6Addr};

use thiserror::Error;
use url::{Host, Url};

use crate::config::{ConfigError, SearchEngine};

#[derive(Debug, Error)]
pub enum OmniboxError {
    #[error("nothing was entered")]
    Empty,
    #[error("`{0}:` addresses cannot be opened from the URL bar")]
    ForbiddenScheme(String),
    #[error(transparent)]
    Search(#[from] ConfigError),
}

/// Resolves URL bar input: explicit URLs are used as they are, things that look
/// like a host get a scheme, everything else becomes a search.
pub fn resolve_input(input: &str, search: &SearchEngine) -> Result<Url, OmniboxError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(OmniboxError::Empty);
    }

    if let Some((scheme, rest)) = explicit_scheme(input) {
        // `localhost:8080` and `example.com:443/x` parse as a scheme plus a path.
        let is_host_and_port = rest
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|port| !port.is_empty() && port.parse::<u16>().is_ok());
        if !is_host_and_port {
            return match scheme.to_ascii_lowercase().as_str() {
                "http" | "https" | "about" | "data" => match Url::parse(input) {
                    Ok(url) => Ok(url),
                    Err(_) => Ok(search.search_url(input)?),
                },
                // Pasting `javascript:` is a classic self-XSS trick, and `file:`
                // would expose the app's private directory to page content.
                forbidden @ ("javascript" | "file" | "content" | "resource" | "chrome") => {
                    Err(OmniboxError::ForbiddenScheme(forbidden.to_owned()))
                },
                _ => Ok(search.search_url(input)?),
            };
        }
    }

    match guess_host(input) {
        Some(url) => Ok(url),
        None => Ok(search.search_url(input)?),
    }
}

fn explicit_scheme(input: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = input.split_once(':')?;
    let mut characters = scheme.chars();
    let valid = characters.next().is_some_and(|c| c.is_ascii_alphabetic()) &&
        characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    valid.then_some((scheme, rest))
}

fn guess_host(input: &str) -> Option<Url> {
    if input.contains(char::is_whitespace) {
        return None;
    }
    let url = Url::parse(&format!("https://{input}")).ok()?;
    // `someone@example.com` is far more likely to be a search than credentials.
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    let typed_host = input.split(['/', '?', '#']).next().unwrap_or_default();
    let (looks_like_host, is_local) = match url.host()? {
        Host::Ipv4(address) => {
            // `Url` also turns a bare `42` into 0.0.0.42, so insist on dotted quads.
            let bare = typed_host.split(':').next().unwrap_or_default();
            (bare.parse::<Ipv4Addr>().is_ok(), is_local_v4(address))
        },
        Host::Ipv6(address) => (true, address == Ipv6Addr::LOCALHOST),
        Host::Domain(domain) => {
            let domain = domain.trim_end_matches('.');
            let local = domain == "localhost" || domain.ends_with(".localhost");
            let plausible_tld = domain.rsplit_once('.').is_some_and(|(name, tld)| {
                !name.is_empty() && tld.len() >= 2 && !tld.chars().all(|c| c.is_ascii_digit())
            });
            (local || plausible_tld, local)
        },
    };
    if !looks_like_host {
        return None;
    }
    if is_local {
        // Development servers on this device or LAN rarely have certificates.
        return Url::parse(&format!("http://{input}")).ok();
    }
    Some(url)
}

fn is_local_v4(address: Ipv4Addr) -> bool {
    address.is_loopback() || address.is_private() || address.is_link_local()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolve(input: &str) -> String {
        resolve_input(input, &SearchEngine::default()).unwrap().into()
    }

    #[test]
    fn urls_and_hosts_are_loaded_directly() {
        for (input, expected) in [
            ("https://servo.org/a?b#c", "https://servo.org/a?b#c"),
            ("  servo.org  ", "https://servo.org/"),
            ("HTTP://Example.com", "http://example.com/"),
            ("example.com:8443/x", "https://example.com:8443/x"),
            ("localhost:8080", "http://localhost:8080/"),
            ("127.0.0.1:3000/app", "http://127.0.0.1:3000/app"),
            ("192.168.1.10", "http://192.168.1.10/"),
            ("8.8.8.8", "https://8.8.8.8/"),
            ("[::1]:8000", "http://[::1]:8000/"),
            ("bücher.example", "https://xn--bcher-kva.example/"),
            ("about:blank", "about:blank"),
        ] {
            assert_eq!(resolve(input), expected, "for {input:?}");
        }
    }

    #[test]
    fn everything_else_is_a_search() {
        for input in [
            "rust",
            "what is servo.org",
            "42",
            "3.14",
            "me@example.com",
            "note: buy milk",
            "node.js: streams",
            "https://",
        ] {
            assert!(
                resolve(input).starts_with("https://duckduckgo.com/html/?q="),
                "{input:?} resolved to {}",
                resolve(input)
            );
        }
    }

    #[test]
    fn dangerous_schemes_and_empty_input_are_refused() {
        let engine = SearchEngine::default();
        for input in ["javascript:alert(1)", "JavaScript:alert(1)", "file:///data/data"] {
            assert!(matches!(
                resolve_input(input, &engine),
                Err(OmniboxError::ForbiddenScheme(_))
            ));
        }
        assert!(matches!(resolve_input(" \n", &engine), Err(OmniboxError::Empty)));
    }
}
