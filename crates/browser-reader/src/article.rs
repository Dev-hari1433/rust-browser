//! Finds the article in a page and collects what the template needs to know.

use dom_query::{Document, Selection};
use dom_smoothie::{Config, Readability};
use url::Url;

use crate::{ReaderError, dom, sanitize};

/// Below this many letters and digits, what was found is a teaser or an error message.
const MIN_CHARACTERS: usize = 200;
/// Above this share of link text, what was found is a list of links to articles.
const MAX_LINK_SHARE: f64 = 0.6;
const MAX_TITLE_CHARS: usize = 300;
const MAX_DETAIL_CHARS: usize = 150;
/// About as wide as the text column gets on a dense phone screen.
const WANTED_IMAGE_WIDTH: f64 = 1300.0;

/// Everything but `body` is plain text and still has to be escaped.
pub(crate) struct Article {
    pub title: String,
    pub site: String,
    pub byline: Option<String>,
    pub lang: Option<String>,
    pub direction: Option<&'static str>,
    pub words: WordCount,
    /// Sanitised HTML.
    pub body: String,
}

pub(crate) fn extract(html: &str, url: &Url) -> Result<Article, ReaderError> {
    let document = dom::parse(html)?;
    let base = document
        .base_uri()
        .and_then(|href| url.join(&href).ok())
        .filter(|base| matches!(base.scheme(), "http" | "https"))
        .unwrap_or_else(|| url.clone());
    // The sanitiser resolves every address itself. Without this, the library would do
    // it first, with a simpler algorithm.
    document.select("base").remove();
    remove_broken_metadata(&document);

    let reader = Readability::with_document(document, None, Some(Config::default()))
        .map_err(|_| ReaderError::NoArticle)?;
    let found = reader.extract().map_err(|_| ReaderError::NoArticle)?;
    let content = found.selection();

    let text = TextStats::of(&content);
    if text.characters < MIN_CHARACTERS
        || text.link_characters as f64 > text.characters as f64 * MAX_LINK_SHARE
    {
        return Err(ReaderError::NoArticle);
    }
    choose_image_sources(&content);
    unwrap_noscript(&content);

    let host = url.host_str().unwrap_or_default();
    let host = host.strip_prefix("www.").unwrap_or(host);
    let metadata = &found.metadata;
    Ok(Article {
        title: tidy(&metadata.title, MAX_TITLE_CHARS).unwrap_or_else(|| host.to_owned()),
        site: metadata
            .site_name
            .as_deref()
            .and_then(|name| tidy(name, MAX_DETAIL_CHARS))
            .unwrap_or_else(|| host.to_owned()),
        byline: metadata.byline.as_deref().and_then(|name| tidy(name, MAX_DETAIL_CHARS)),
        lang: metadata.lang.as_deref().and_then(language_tag),
        direction: match metadata.dir.as_deref().map(str::trim) {
            Some(dir) if dir.eq_ignore_ascii_case("rtl") => Some("rtl"),
            Some(dir) if dir.eq_ignore_ascii_case("ltr") => Some("ltr"),
            // Many right-to-left sites say so only in their style sheet.
            _ if text.right_to_left * 2 > text.characters => Some("rtl"),
            _ => None,
        },
        words: text.words,
        body: sanitize::clean(&content.inner_html(), &base),
    })
}

/// The library reads structured data with a parser that trusts its input to be valid
/// JSON, so only valid JSON (nested to a sane depth, which serde_json checks) is left.
fn remove_broken_metadata(document: &Document) {
    for script in document.select("script[type='application/ld+json' i]").nodes() {
        if serde_json::from_str::<serde_json::Value>(&script.text()).is_err() {
            script.remove_from_parent();
        }
    }
}

/// Collapses white space, and cuts text that is too long to be what it claims.
fn tidy(text: &str, max_chars: usize) -> Option<String> {
    let mut tidied = String::new();
    for word in text.split_whitespace() {
        if !tidied.is_empty() {
            tidied.push(' ');
        }
        tidied.push_str(word);
        // Counting bytes only bounds the loop; characters are counted once below.
        if tidied.len() > max_chars * 4 {
            break;
        }
    }
    if let Some((end, _)) = tidied.char_indices().nth(max_chars) {
        tidied.truncate(end);
        tidied.push('…');
    }
    (!tidied.is_empty()).then_some(tidied)
}

fn language_tag(lang: &str) -> Option<String> {
    let lang = lang.trim();
    let valid = (2..=35).contains(&lang.len())
        && lang.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    valid.then(|| lang.to_owned())
}

/// Words, with Chinese and Japanese characters kept apart: those scripts do not put
/// spaces between words, and are read at a different pace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct WordCount {
    pub spaced: usize,
    pub ideographs: usize,
}

impl WordCount {
    pub fn total(self) -> usize {
        self.spaced + self.ideographs
    }

    /// At 230 words or 500 ideographs a minute, and never less than one.
    pub fn minutes(self) -> usize {
        (self.spaced * 500 + self.ideographs * 230).div_ceil(230 * 500).max(1)
    }

    fn add(&mut self, text: &str) {
        for word in text.split_whitespace() {
            let ideographs = word.chars().filter(|&c| is_ideograph(c)).count();
            self.ideographs += ideographs;
            if ideographs == 0 && word.chars().any(char::is_alphanumeric) {
                self.spaced += 1;
            }
        }
    }
}

fn is_ideograph(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{3ffff}')
}

fn is_right_to_left(c: char) -> bool {
    matches!(c, '\u{0590}'..='\u{08ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

#[derive(Default)]
struct TextStats {
    words: WordCount,
    /// Letters and digits.
    characters: usize,
    link_characters: usize,
    right_to_left: usize,
}

impl TextStats {
    /// Looks at one text node at a time, because joining them would glue the last word
    /// of a paragraph to the first word of the next.
    fn of(content: &Selection) -> Self {
        let mut stats = Self::default();
        for node in content.nodes().iter().flat_map(|root| root.descendants_it()) {
            if !node.is_text() {
                continue;
            }
            let text = node.text();
            stats.words.add(&text);
            for c in text.chars().filter(|c| c.is_alphanumeric()) {
                stats.characters += 1;
                stats.right_to_left += usize::from(is_right_to_left(c));
            }
        }
        for link in content.select("a[href]").nodes() {
            stats.link_characters += link.text().chars().filter(|c| c.is_alphanumeric()).count();
        }
        stats
    }
}

/// Gives images that only list alternatives a plain address, since `srcset` and
/// `<source>` do not survive sanitising.
fn choose_image_sources(content: &Selection) {
    for image in content.select("img").nodes() {
        let has_source = image.attr("src").is_some_and(|src| {
            let src = src.trim();
            // An inline image next to a list of real ones is a placeholder.
            !src.is_empty() && !(src.starts_with("data:") && image.has_attr("srcset"))
        });
        if has_source {
            continue;
        }
        let from_picture = || {
            let picture = image.parent().filter(|parent| parent.has_name("picture"))?;
            picture.children_it(false).find_map(|child| child.attr("srcset"))
        };
        let srcset = image.attr("srcset").or_else(from_picture);
        if let Some(address) = srcset.as_deref().and_then(best_candidate) {
            image.set_attr("src", address);
        }
    }
}

/// The largest image that is not wastefully large, or else the smallest.
fn best_candidate(srcset: &str) -> Option<&str> {
    let mut best: Option<(&str, f64)> = None;
    let mut rest = srcset;
    loop {
        rest = rest.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
        if rest.is_empty() {
            return best.map(|(address, _)| address);
        }
        // Addresses may contain commas, so an address ends at a space.
        let (word, tail) = rest.split_once(|c: char| c.is_ascii_whitespace()).unwrap_or((rest, ""));
        let address = word.trim_end_matches(',');
        let descriptor = if address.len() == word.len() {
            let (descriptor, tail) = tail.split_once(',').unwrap_or((tail, ""));
            rest = tail;
            descriptor.trim()
        } else {
            rest = tail;
            ""
        };
        let number = |unit| descriptor.strip_suffix(unit).and_then(|n: &str| n.parse::<f64>().ok());
        let width = number('w').or_else(|| number('x').map(|x| x * 600.0)).unwrap_or(600.0);
        let better = best.is_none_or(|(_, best)| {
            if width <= WANTED_IMAGE_WIDTH {
                best > WANTED_IMAGE_WIDTH || width > best
            } else {
                width < best
            }
        });
        if better {
            best = Some((address, width));
        }
    }
}

/// What the page offers when scripts are off is what we want, scripts being off.
fn unwrap_noscript(content: &Selection) {
    content.select("noscript").rename("div");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_ideographs_are_counted_separately() {
        let mut words = WordCount::default();
        words.add("It's a well-known — fact, 42 times.");
        assert_eq!(words, WordCount { spaced: 6, ideographs: 0 });
        words.add("日本語 です");
        assert_eq!(words, WordCount { spaced: 6, ideographs: 5 });
        assert_eq!(words.total(), 11);
    }

    #[test]
    fn reading_time_rounds_up() {
        let minutes = |spaced, ideographs| WordCount { spaced, ideographs }.minutes();
        assert_eq!(minutes(0, 0), 1);
        assert_eq!(minutes(230, 0), 1);
        assert_eq!(minutes(231, 0), 2);
        assert_eq!(minutes(230, 500), 2);
    }

    #[test]
    fn the_largest_reasonable_image_is_chosen() {
        let cases = [
            ("a.jpg 320w, b.jpg 1200w, c.jpg 4000w", Some("b.jpg")),
            ("c.jpg 4000w, b.jpg 2000w", Some("b.jpg")),
            ("one.jpg, two.jpg 2x,three.jpg 3x", Some("two.jpg")),
            // Commas inside an address, as image services write them.
            ("w_1,h_2/a.jpg 100w", Some("w_1,h_2/a.jpg")),
            (" , ", None),
        ];
        for (srcset, expected) in cases {
            assert_eq!(best_candidate(srcset), expected, "{srcset}");
        }
    }

    #[test]
    fn overlong_and_blank_details_are_tidied() {
        assert_eq!(tidy(" \n ", 10), None);
        assert_eq!(tidy(" By \n Ann  Lee ", 10).as_deref(), Some("By Ann Lee"));
        assert_eq!(tidy("ééééé", 3).as_deref(), Some("ééé…"));
        assert_eq!(tidy(&"word ".repeat(1_000_000), 10).unwrap().chars().count(), 11);
    }

    #[test]
    fn only_real_language_tags_are_kept() {
        assert_eq!(language_tag(" pt-BR ").as_deref(), Some("pt-BR"));
        assert_eq!(language_tag("en\"onload"), None);
        assert_eq!(language_tag(""), None);
    }
}
