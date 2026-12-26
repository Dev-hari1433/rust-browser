//! Finds the addresses in a style sheet, without understanding the rest of it.

use std::ops::Range;

/// An address that a style sheet loads.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Reference {
    /// What to replace: `url(…)`, or a whole `@import …;`.
    pub range: Range<usize>,
    pub url: String,
    /// The conditions of an `@import`, which may be empty. `None` for anything else.
    pub import: Option<String>,
}

/// All references, in order and without overlaps.
pub(crate) fn references(css: &str) -> Vec<Reference> {
    let bytes = css.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'/' if css[at..].starts_with("/*") => {
                at = css[at + 2..].find("*/").map_or(css.len(), |end| at + 2 + end + 2);
            }
            b'"' | b'\'' => at = string(css, at).1,
            b'@' if starts_with_ignoring_case(&css[at..], "@import") => {
                let (reference, end) = import(css, at);
                found.extend(reference);
                at = end;
            }
            b'u' | b'U' if !follows_name(bytes, at) => match function(css, at) {
                Some((url, end)) => {
                    found.push(Reference { range: at..end, url, import: None });
                    at = end;
                }
                None => at += 1,
            },
            b'\\' => at += 2,
            _ => at += 1,
        }
        while at < css.len() && !css.is_char_boundary(at) {
            at += 1;
        }
    }
    found
}

/// Puts something else in the place of each reference.
pub(crate) fn replace(css: &str, mut with: impl FnMut(&Reference) -> String) -> String {
    let mut result = String::with_capacity(css.len());
    let mut copied = 0;
    for reference in references(css) {
        result.push_str(&css[copied..reference.range.start]);
        result.push_str(&with(&reference));
        copied = reference.range.end;
    }
    result.push_str(&css[copied..]);
    result
}

fn starts_with_ignoring_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len()).is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

fn follows_name(bytes: &[u8], at: usize) -> bool {
    at.checked_sub(1)
        .and_then(|before| bytes.get(before))
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// The contents of the string that starts at `at`, and where it ends.
fn string(css: &str, at: usize) -> (String, usize) {
    let quote = if css[at..].starts_with('"') { '"' } else { '\'' };
    let mut text = String::new();
    let mut characters = css[at + 1..].char_indices().peekable();
    while let Some((offset, character)) = characters.next() {
        let position = at + 1 + offset;
        match character {
            '\n' => return (text, position),
            '\\' => match characters.next() {
                Some((_, '\n')) | None => {}
                Some((_, first)) => text.push(unescape(first, &mut characters)),
            },
            _ if character == quote => return (text, position + 1),
            _ => text.push(character),
        }
    }
    (text, css.len())
}

/// Reads the rest of an escape such as `\26 `.
fn unescape(
    first: char,
    rest: &mut std::iter::Peekable<impl Iterator<Item = (usize, char)>>,
) -> char {
    let Some(mut code) = first.to_digit(16) else { return first };
    for _ in 0..5 {
        let Some(digit) = rest.peek().and_then(|(_, next)| next.to_digit(16)) else { break };
        code = code * 16 + digit;
        rest.next();
    }
    if rest.peek().is_some_and(|(_, next)| next.is_whitespace()) {
        rest.next();
    }
    char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// The address in the `url(…)` that starts at `at`, and where it ends.
fn function(css: &str, at: usize) -> Option<(String, usize)> {
    if !starts_with_ignoring_case(&css[at..], "url(") {
        return None;
    }
    let start = at + 4 + leading_space(&css[at + 4..]);
    if css[start..].starts_with(['"', '\'']) {
        let (url, end) = string(css, start);
        let end = end + leading_space(&css[end..]);
        return css[end..].starts_with(')').then_some((url, end + 1));
    }
    let mut url = String::new();
    let mut characters = css[start..].char_indices().peekable();
    while let Some((offset, character)) = characters.next() {
        match character {
            ')' => return Some((url.trim_end().to_owned(), start + offset + 1)),
            '\\' => {
                let (_, first) = characters.next()?;
                url.push(unescape(first, &mut characters));
            }
            '"' | '\'' | '(' => return None,
            _ => url.push(character),
        }
    }
    None
}

fn import(css: &str, at: usize) -> (Option<Reference>, usize) {
    let after = at + "@import".len();
    let start = after + leading_space(&css[after..]);
    let address = if css[start..].starts_with(['"', '\'']) {
        Some(string(css, start))
    } else {
        function(css, start)
    };
    let Some((url, rest)) = address else { return (None, after) };
    let end = css[rest..].find([';', '{', '}']).map_or(css.len(), |end| rest + end);
    let conditions = css[rest..end].trim().to_owned();
    let end = if css[end..].starts_with(';') { end + 1 } else { end };
    (Some(Reference { range: at..end, url, import: Some(conditions) }), end)
}

fn leading_space(text: &str) -> usize {
    text.len() - text.trim_start().len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(css: &str) -> Vec<String> {
        references(css).into_iter().map(|reference| reference.url).collect()
    }

    #[test]
    fn finds_every_way_to_write_an_address() {
        assert_eq!(
            urls(
                "a{background:url(a.png) , URL( \"b (1).png\" )}\
                 /* url(no.png) */ b::before{content:'url(no.png)'}\
                 @font-face{src:url('c.woff2')format('woff2')} c{x:url(d\\26 e.png)}\
                 d{mask:-my-url(no.png)}"
            ),
            ["a.png", "b (1).png", "c.woff2", "d&e.png"]
        );
        assert!(urls("a{b:url(unclosed").is_empty());
        assert!(urls("a{b:'é\\").is_empty());
        assert!(urls("é\\é url(").is_empty());
    }

    #[test]
    fn finds_imports_with_their_conditions() {
        let css = "@import 'a.css';@IMPORT url(b.css) screen and (min-width: 1px);p{}";
        let found = references(css);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].url.as_str(), found[0].import.as_deref()), ("a.css", Some("")));
        assert_eq!(found[1].import.as_deref(), Some("screen and (min-width: 1px)"));
        assert_eq!(replace(css, |_| "/**/".into()), "/**//**/p{}");
    }

    #[test]
    fn replaces_in_place() {
        let css = "é{background:url(x) url(y)}";
        assert_eq!(
            replace(css, |reference| format!("url(\"{}!\")", reference.url)),
            "é{background:url(\"x!\") url(\"y!\")}"
        );
    }
}
