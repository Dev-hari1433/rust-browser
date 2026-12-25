//! Search engines: the ones that come with the browser and the ones users add.

use serde::{Deserialize, Serialize};
use url::Url;

use crate::config::ConfigError;

/// Placeholder replaced by the encoded query in a search template.
const QUERY_PLACEHOLDER: &str = "{query}";
/// What other browsers call it, so that users can copy an address from there.
const COMMON_PLACEHOLDER: &str = "%s";
const MAX_NAME: usize = 40;
const MAX_TEMPLATE: usize = 2048;

/// A search engine that comes with the browser.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BuiltInEngine {
    pub name: &'static str,
    pub template: &'static str,
    /// Answers with suggestions in the OpenSearch format.
    pub suggestions: &'static str,
}

/// The first one is the default.
pub const BUILT_IN_ENGINES: [BuiltInEngine; 7] = [
    BuiltInEngine {
        name: "DuckDuckGo",
        // The version without scripts, which also works where the other one fails.
        template: "https://duckduckgo.com/html/?q={query}",
        suggestions: "https://duckduckgo.com/ac/?type=list&q={query}",
    },
    BuiltInEngine {
        name: "Google",
        template: "https://www.google.com/search?q={query}",
        suggestions: "https://suggestqueries.google.com/complete/search?client=firefox&q={query}",
    },
    BuiltInEngine {
        name: "Brave Search",
        template: "https://search.brave.com/search?q={query}",
        suggestions: "https://search.brave.com/api/suggest?q={query}",
    },
    BuiltInEngine {
        name: "Startpage",
        template: "https://www.startpage.com/do/search?q={query}",
        suggestions: "https://www.startpage.com/suggestions?format=opensearch&q={query}",
    },
    BuiltInEngine {
        name: "Bing",
        template: "https://www.bing.com/search?q={query}",
        suggestions: "https://api.bing.com/osjson.aspx?query={query}",
    },
    BuiltInEngine {
        name: "Ecosia",
        template: "https://www.ecosia.org/search?q={query}",
        suggestions: "https://ac.ecosia.org/autocomplete?type=list&q={query}",
    },
    BuiltInEngine {
        name: "Wikipedia",
        template: "https://en.wikipedia.org/w/index.php?search={query}",
        suggestions: "https://en.wikipedia.org/w/api.php?action=opensearch&format=json&search={query}",
    },
];

impl BuiltInEngine {
    pub fn engine(&self) -> SearchEngine {
        SearchEngine { name: self.name.into(), template: self.template.into() }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SearchEngine {
    pub name: String,
    /// URL containing `{query}` where the percent-encoded search terms go.
    pub template: String,
}

impl Default for SearchEngine {
    fn default() -> Self {
        BUILT_IN_ENGINES[0].engine()
    }
}

impl SearchEngine {
    /// Checks what a user entered. Both `%s` and `{query}` stand for the search terms,
    /// and `https://` may be left out.
    pub fn custom(name: &str, template: &str) -> Result<Self, ConfigError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME || name.contains(char::is_control) {
            return Err(ConfigError::Invalid {
                field: "name",
                reason: format!("must have between 1 and {MAX_NAME} characters"),
            });
        }
        let mut template = template.trim().replace(COMMON_PLACEHOLDER, QUERY_PLACEHOLDER);
        if !template.contains("://") {
            template.insert_str(0, "https://");
        }
        if template.len() > MAX_TEMPLATE {
            return Err(invalid_template("is too long"));
        }
        let engine = Self { name: name.to_owned(), template };
        // The terms may only go where they cannot choose the server.
        let hosts = ["a", "b"].map(|query| {
            let url = engine.search_url(query)?;
            Ok::<_, ConfigError>(url.host_str().map(str::to_owned))
        });
        let [first, second] = hosts;
        if first? != second? {
            return Err(invalid_template("must have the search terms after the host"));
        }
        Ok(engine)
    }

    pub fn search_url(&self, query: &str) -> Result<Url, ConfigError> {
        fill(&self.template, query)
    }

    /// Where to ask for suggestions, for the engines known to have such a service.
    pub fn suggestions_url(&self, query: &str) -> Option<Url> {
        let known = BUILT_IN_ENGINES.iter().find(|known| known.template == self.template)?;
        fill(known.suggestions, query).ok()
    }
}

fn invalid_template(reason: impl Into<String>) -> ConfigError {
    ConfigError::Invalid { field: "search_engine.template", reason: reason.into() }
}

fn fill(template: &str, query: &str) -> Result<Url, ConfigError> {
    if !template.contains(QUERY_PLACEHOLDER) {
        return Err(invalid_template(format!(
            "must contain {COMMON_PLACEHOLDER} where the search terms go"
        )));
    }
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let url = Url::parse(&template.replace(QUERY_PLACEHOLDER, &encoded))
        .map_err(|error| invalid_template(error.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(invalid_template("must be an http(s) URL"));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_terms_are_encoded() {
        let url = SearchEngine::default().search_url("a&b=c d#é").unwrap();
        assert_eq!(url.query(), Some("q=a%26b%3Dc+d%23%C3%A9"));
        assert_eq!(url.fragment(), None);
    }

    #[test]
    fn every_built_in_engine_searches_and_suggests() {
        for known in BUILT_IN_ENGINES {
            let engine = known.engine();
            for url in [engine.search_url("a b").unwrap(), engine.suggestions_url("a b").unwrap()] {
                assert_eq!(url.scheme(), "https", "{}", known.name);
                assert!(url.query_pairs().any(|(_, value)| value == "a b"), "{url}");
            }
            assert_eq!(SearchEngine::custom(known.name, known.template).unwrap(), engine);
        }
    }

    #[test]
    fn custom_engines_take_either_placeholder() {
        let engine = SearchEngine::custom(" Mine ", "search.example/?q=%s&l=en").unwrap();
        assert_eq!(engine.name, "Mine");
        assert_eq!(engine.template, "https://search.example/?q={query}&l=en");
        assert_eq!(
            engine.search_url("ü").unwrap().as_str(),
            "https://search.example/?q=%C3%BC&l=en"
        );
        assert_eq!(engine.suggestions_url("x"), None);
        assert!(SearchEngine::custom("Path", "http://wiki.example/find/{query}").is_ok());
    }

    #[test]
    fn unusable_engines_are_refused() {
        let long = format!("https://a.example/{}%s", "x".repeat(MAX_TEMPLATE));
        for template in [
            "",
            "https://search.example/",
            "javascript://x%0aalert(%s)",
            "ftp://a.example/%s",
            "https://%s.example/",
            "https://%s/",
            "https://exa mple/%s",
            &long,
        ] {
            assert!(SearchEngine::custom("x", template).is_err(), "{template}");
        }
        let template = "https://a.example/%s";
        for name in ["", "  ", "a\nb", &"x".repeat(MAX_NAME + 1)] {
            assert!(SearchEngine::custom(name, template).is_err(), "{name:?}");
        }
        for template in ["https://search.example/", "javascript:{query}"] {
            let engine = SearchEngine { name: "x".into(), template: template.into() };
            assert!(engine.search_url("q").is_err(), "{template} should be rejected");
        }
    }
}
