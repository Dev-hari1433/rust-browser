//! Reader mode: turns a cluttered web page into its article alone.
//!
//! [`render`] parses the page, lets a port of Mozilla's Readability find the article,
//! rebuilds that article from a strict allow-list of tags, and wraps it in our own
//! template. The result is shown inside the original site's origin, so nothing the
//! page wrote may survive that could run code there: see [`sanitize`].
//!
//! Work is proportional to the size of the page and can take a noticeable fraction
//! of a second, so call it from a worker thread.

mod article;
mod dom;
mod sanitize;
mod template;

use std::panic::{AssertUnwindSafe, catch_unwind};

use url::Url;

pub use dom::parse;

/// Larger pages are refused; no article comes close.
pub const MAX_INPUT_BYTES: usize = 8 * 1024 * 1024;

/// The colours of the reader page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReaderTheme {
    Light,
    Dark,
    /// Dark on a truly black background, which OLED screens show by switching off.
    Amoled,
    /// Light or dark, whichever the system prefers.
    #[default]
    System,
}

/// An article ready to be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReaderPage {
    /// Plain text, not HTML.
    pub title: String,
    /// A complete HTML document that runs no scripts and loads nothing but images.
    pub html: String,
    /// Words in the article. Chinese and Japanese characters count as one word each.
    pub word_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReaderError {
    #[error("no article was found on this page")]
    NoArticle,
    #[error("the page is too large for reader mode")]
    TooLarge,
    /// Nested too deeply, or built from too many elements, to process safely.
    #[error("the page is too complex for reader mode")]
    TooComplex,
}

/// Builds the reader version of `html`, which was loaded from `url`.
pub fn render(html: &str, url: &Url, theme: ReaderTheme) -> Result<ReaderPage, ReaderError> {
    if html.len() > MAX_INPUT_BYTES {
        return Err(ReaderError::TooLarge);
    }
    // The libraries underneath contain assertions. We know of no page that trips one,
    // but if a page does, it should cost the user the article and not the browser.
    // Everything they touch is local to the call, so no broken state can leak out.
    catch_unwind(AssertUnwindSafe(|| {
        let article = article::extract(html, url)?;
        Ok(ReaderPage {
            html: template::page(&article, theme),
            title: article.title,
            word_count: article.words.total(),
        })
    }))
    .unwrap_or(Err(ReaderError::NoArticle))
}

#[cfg(test)]
mod tests;
