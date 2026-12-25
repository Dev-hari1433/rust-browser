//! What users add to websites: scripts, styles, and dark colours.
//!
//! This crate knows which of them belong to a page and what exactly the engine should
//! run there. It does not know the engine; that asks [`Extensions::for_page`] whenever
//! a page is about to load.

mod dark;
mod pattern;
mod script;

use std::sync::{Arc, PoisonError, RwLock};

use url::Url;

pub use dark::DARK_STYLE;
pub use pattern::{MatchPattern, PatternError, Site};
pub use script::{RunAt, ScriptError, UserScript};

/// Styles for one site.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserStyle {
    pub site: Site,
    pub css: String,
}

/// What the engine adds to a page.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PageExtras {
    /// To run in this order as soon as the document has a root.
    pub scripts: Vec<String>,
    /// To apply with the priority of the user, which is above that of the page for
    /// anything `!important`.
    pub styles: Vec<String>,
}

/// Everything that is switched on. Clones share it, so changes reach the engine at once
/// and pages with their next load.
#[derive(Clone, Debug, Default)]
pub struct Extensions(Arc<RwLock<Active>>);

#[derive(Debug, Default)]
struct Active {
    scripts: Vec<UserScript>,
    styles: Vec<UserStyle>,
    force_dark: bool,
}

impl Extensions {
    pub fn replace(&self, scripts: Vec<UserScript>, styles: Vec<UserStyle>) {
        let mut active = self.0.write().unwrap_or_else(PoisonError::into_inner);
        active.scripts = scripts;
        active.styles = styles;
    }

    pub fn set_force_dark(&self, enabled: bool) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).force_dark = enabled;
    }

    pub fn for_page(&self, url: &Url) -> PageExtras {
        if !matches!(url.scheme(), "http" | "https") {
            return PageExtras::default();
        }
        let active = self.0.read().unwrap_or_else(PoisonError::into_inner);
        let scripts = active.scripts.iter().filter(|script| script.applies_to(url));
        let styles = active.styles.iter().filter(|style| style.site.contains(url));
        let dark = active.force_dark.then(|| DARK_STYLE.to_owned());
        PageExtras {
            scripts: scripts.map(UserScript::to_javascript).collect(),
            // The user's own come last, so that they can correct the dark colours.
            styles: dark.into_iter().chain(styles.map(|style| style.css.clone())).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_get_what_is_meant_for_them() {
        let extensions = Extensions::default();
        let engine = extensions.clone();
        let page = Url::parse("https://www.a.example/x").unwrap();
        let other = Url::parse("https://b.example/").unwrap();
        assert_eq!(engine.for_page(&page), PageExtras::default());

        let script = "// ==UserScript==\n// @name S\n// @match https://*.a.example/*\n\
                      // ==/UserScript==\nrun()";
        extensions.replace(
            vec![UserScript::parse(script).unwrap()],
            vec![UserStyle { site: "a.example".parse().unwrap(), css: "p{}".into() }],
        );
        let extras = engine.for_page(&page);
        assert_eq!((extras.scripts.len(), extras.styles.as_slice()), (1, &["p{}".to_owned()][..]));
        assert_eq!(engine.for_page(&other), PageExtras::default());

        extensions.set_force_dark(true);
        assert_eq!(engine.for_page(&page).styles, [DARK_STYLE, "p{}"]);
        assert_eq!(engine.for_page(&other).styles, [DARK_STYLE]);
        let blank = Url::parse("about:blank").unwrap();
        assert_eq!(engine.for_page(&blank), PageExtras::default());
    }
}
