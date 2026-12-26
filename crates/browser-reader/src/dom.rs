//! Parsing with limits, because the page chooses how much work it causes.

use std::cell::Cell;
use std::time::{Duration, Instant};

use dom_query::{Document, NodeId};
use html5ever::tendril::TendrilSink;
use html5ever::tokenizer::TokenizerOpts;
use html5ever::tree_builder::{Tracer, TreeBuilderOpts};
use html5ever::{ParseOpts, parse_document};

use crate::ReaderError;

/// Chromium flattens anything deeper than this, so real pages stay below it. The
/// extraction library recurses, and some of its steps take depth squared.
pub(crate) const MAX_DEPTH: usize = 512;
/// A full 8 MB of ordinary markup has about 250,000 nodes.
const MAX_NODES: usize = 400_000;
/// Small enough that little can go wrong between two checks of the limits.
const CHUNK_BYTES: usize = 4096;
/// Ordinary pages parse in milliseconds. This stops the ones written to make the
/// tokenizer slow, such as a single tag with a million attributes.
const PARSE_TIME: Duration = Duration::from_secs(5);

/// Parses a page, unless that takes unreasonable time or memory. Also for others who
/// have to work on pages as the web delivers them.
pub fn parse(html: &str) -> Result<Document, ReaderError> {
    let options = ParseOpts {
        tokenizer: TokenizerOpts::default(),
        // Scripts never run here, so `<noscript>` holds markup rather than text.
        tree_builder: TreeBuilderOpts { scripting_enabled: false, ..Default::default() },
    };
    let started = Instant::now();
    let mut parser = parse_document(Document::default(), options);
    let mut rest = html;
    while !rest.is_empty() {
        let end = (CHUNK_BYTES..rest.len()).find(|&end| rest.is_char_boundary(end));
        let (chunk, tail) = rest.split_at(end.unwrap_or(rest.len()));
        rest = tail;
        parser.process(chunk.into());

        let builder = &parser.tokenizer.sink;
        // One entry per mistake in the page, which nobody reads.
        builder.sink.errors.borrow_mut().clear();
        let open = OpenElements::default();
        builder.trace_handles(&open);
        if open.0.get() > MAX_DEPTH * 2
            || builder.sink.tree.len() > MAX_NODES
            || started.elapsed() > PARSE_TIME
        {
            return Err(ReaderError::TooComplex);
        }
    }
    let document = parser.finish();
    if document.tree.len() > MAX_NODES || is_deeper_than(&document, MAX_DEPTH) {
        return Err(ReaderError::TooComplex);
    }
    Ok(document)
}

/// Counts the elements the parser has not closed yet, which is how deep it is. Open
/// formatting elements count twice, hence the doubled limit while parsing.
#[derive(Default)]
struct OpenElements(Cell<usize>);

impl Tracer for OpenElements {
    type Handle = NodeId;

    fn trace_handle(&self, _: &NodeId) {
        self.0.set(self.0.get() + 1);
    }
}

/// Walks the finished tree without recursion.
fn is_deeper_than(document: &Document, limit: usize) -> bool {
    let mut depth = 0;
    let mut node = document.root();
    loop {
        if let Some(child) = node.first_child() {
            depth += 1;
            if depth > limit {
                return true;
            }
            node = child;
            continue;
        }
        loop {
            if let Some(sibling) = node.next_sibling() {
                node = sibling;
                break;
            }
            match node.parent() {
                Some(parent) if depth > 0 => {
                    depth -= 1;
                    node = parent;
                }
                _ => return false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsing_in_pieces_gives_the_same_tree() {
        let page = "<!DOCTYPE html><title>é</title><table><tr><td>héllo &amp; wörld 漢字</table>\
                    <p>one<p>two<script>a < b</script>"
            .repeat(200);
        assert_eq!(parse(&page).unwrap().html(), Document::from(page.as_str()).html());
    }

    #[test]
    fn depth_is_measured_from_the_document() {
        // html, body, 10 divs and the text inside.
        let document = parse(&format!("{}x", "<div>".repeat(10))).unwrap();
        assert!(is_deeper_than(&document, 12));
        assert!(!is_deeper_than(&document, 13));
    }

    #[test]
    fn a_page_as_deep_as_browsers_allow_is_accepted() {
        assert!(parse(&"<div>".repeat(MAX_DEPTH - 2)).is_ok());
        assert!(matches!(parse(&"<div>".repeat(MAX_DEPTH)), Err(ReaderError::TooComplex)));
    }

    #[test]
    fn reopened_formatting_elements_cannot_multiply_without_limit() {
        // Every paragraph reopens every font element that was never closed.
        let fonts: String = (0..500).map(|i| format!("<font size={i}>")).collect();
        let page = format!("{fonts}{}", "<p>x".repeat(1_000_000));
        assert!(matches!(parse(&page), Err(ReaderError::TooComplex)));
    }
}
