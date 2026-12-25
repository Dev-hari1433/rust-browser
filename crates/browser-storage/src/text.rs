//! Turning untrusted text into what is stored and what is searched for.

use percent_encoding::percent_decode_str;
use url::Url;

use crate::error::{Result, StorageError};

/// Longer addresses are mostly embedded data, and nobody types them.
const MAX_URL_BYTES: usize = 32 * 1024;
const MAX_TITLE_CHARS: usize = 512;
const MAX_KEY_BYTES: usize = 512;
/// Enough for any title; more only makes the search slow.
const MAX_QUERY_WORDS: usize = 10;
const MAX_QUERY_CHARS: usize = 256;

/// An http(s) address without user name and password, which must never be stored.
pub(crate) fn web_url(input: &str) -> Result<Url> {
    if input.len() > MAX_URL_BYTES {
        return Err(StorageError::InvalidUrl);
    }
    let mut url = Url::parse(input.trim()).map_err(|_| StorageError::InvalidUrl)?;
    if !matches!(url.scheme(), "http" | "https")
        || url.set_username("").is_err()
        || url.set_password(None).is_err()
    {
        return Err(StorageError::InvalidUrl);
    }
    Ok(url)
}

/// Like [`web_url`], also without the fragment: positions within a page are not
/// separate pages in the history.
pub(crate) fn page_url(input: &str) -> Result<Url> {
    let mut url = web_url(input)?;
    url.set_fragment(None);
    Ok(url)
}

/// The words people remember of an address. The scheme, "www." and the query are
/// left out, or typing "w" or a tracking parameter would match everything.
#[derive(Default)]
pub(crate) struct SearchableUrl {
    pub host: String,
    pub path: String,
}

impl SearchableUrl {
    pub fn new(url: &Url) -> Self {
        let (host, _) = idna::domain_to_unicode(url.host_str().unwrap_or_default());
        let path = percent_decode_str(url.path()).decode_utf8_lossy();
        Self {
            host: without_www(&host).to_owned(),
            // The null character ends a string for some of SQLite's functions.
            path: path.chars().filter(|c| !c.is_control()).collect(),
        }
    }
}

fn without_www(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

/// A title on one line and of sane length; `None` if nothing is left.
pub(crate) fn clean_title(title: &str) -> Option<String> {
    let mut clean = String::new();
    // Bounded before looking at the words, as a page can send megabytes.
    let bounded: String = title.chars().take(MAX_TITLE_CHARS * 4).collect();
    for word in bounded.split(|c: char| c.is_whitespace() || c.is_control()) {
        if !word.is_empty() {
            if !clean.is_empty() {
                clean.push(' ');
            }
            clean.push_str(word);
        }
    }
    let clean: String = clean.chars().take(MAX_TITLE_CHARS).collect();
    (!clean.is_empty()).then_some(clean)
}

/// Sites, hosts and permission names, compared without regard to case.
pub(crate) fn key(text: &str) -> Result<String> {
    let key = text.trim().to_lowercase();
    if key.is_empty() || key.len() > MAX_KEY_BYTES {
        return Err(StorageError::InvalidValue("a site or permission has no usable name"));
    }
    Ok(key)
}

/// What somebody typed to find a page.
pub(crate) struct Query {
    /// An FTS5 expression matching the pages that contain, for every word typed,
    /// a word that starts with it.
    pub expression: String,
    /// The same words in lower case.
    pub words: Vec<String>,
    /// The beginning of an address without scheme and "www.", if it may be one.
    pub address: Option<String>,
}

impl Query {
    /// `None` if there is nothing to search for, e.g. only punctuation.
    pub fn new(input: &str) -> Option<Self> {
        let text: String = input.trim().chars().take(MAX_QUERY_CHARS).collect();
        let text = text.to_lowercase();
        let text = text
            .strip_prefix("https://")
            .or_else(|| text.strip_prefix("http://"))
            .unwrap_or(text.as_str());
        let text = without_www(text);
        let words: Vec<String> =
            split_words(text).take(MAX_QUERY_WORDS).map(str::to_owned).collect();
        if words.is_empty() {
            return None;
        }
        // Quoted, a word is only text: it can be neither an operator nor a column.
        // No word contains a quote, as they are split at all ASCII punctuation.
        let expression =
            words.iter().map(|word| format!("\"{word}\" *")).collect::<Vec<_>>().join(" AND ");
        let address = (!text.contains(char::is_whitespace)).then(|| text.to_owned());
        Some(Self { expression, words, address })
    }

    /// Whether every word starts some word of `texts`. Unlike the full-text
    /// search this does not see through accents, so it may miss a page but never
    /// invents one.
    pub fn matches(&self, texts: &[&str]) -> bool {
        let texts: Vec<String> = texts.iter().map(|text| text.to_lowercase()).collect();
        self.words.iter().all(|word| {
            texts.iter().flat_map(|text| split_words(text)).any(|other| other.starts_with(word))
        })
    }
}

fn split_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| {
        c.is_ascii_punctuation() || c.is_ascii_control() || c.is_control() || c.is_whitespace()
    })
    // Other symbols alone are not words to the full-text search either.
    .filter(|word| word.chars().any(char::is_alphanumeric))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_accepted_and_lose_their_credentials() {
        assert_eq!(
            web_url("https://me:pw@Example.com/a#b").unwrap().as_str(),
            "https://example.com/a#b"
        );
        assert_eq!(
            page_url("http://example.com/a?q#b").unwrap().as_str(),
            "http://example.com/a?q"
        );
        for bad in ["about:blank", "file:///etc/passwd", "javascript:alert(1)", "data:,x", "", "x"]
        {
            assert!(web_url(bad).is_err(), "{bad}");
        }
        assert!(web_url(&format!("https://example.com/{}", "a".repeat(MAX_URL_BYTES))).is_err());
    }

    #[test]
    fn addresses_are_searchable_in_their_readable_form() {
        let url = Url::parse("https://www.xn--mnchen-3ya.de/stra%C3%9Fe%00x?token=1").unwrap();
        let text = SearchableUrl::new(&url);
        assert_eq!((text.host.as_str(), text.path.as_str()), ("münchen.de", "/straßex"));
    }

    #[test]
    fn titles_become_one_short_line() {
        assert_eq!(clean_title(" a\n\tb\0c ").as_deref(), Some("a b c"));
        assert_eq!(clean_title(" \n "), None);
        assert_eq!(clean_title(&"é".repeat(5_000)).unwrap().chars().count(), MAX_TITLE_CHARS);
    }

    #[test]
    fn typed_text_becomes_a_quoted_prefix_search() {
        let query = Query::new("https://www.Example.com/New").unwrap();
        assert_eq!(query.expression, "\"example\" * AND \"com\" * AND \"new\" *");
        assert_eq!(query.address.as_deref(), Some("example.com/new"));
        let query = Query::new("rust OR \"book\"").unwrap();
        assert_eq!(query.expression, "\"rust\" * AND \"or\" * AND \"book\" *");
        assert_eq!(query.address, None);
        assert!(Query::new(" \"*' - ").is_none());
    }
}
