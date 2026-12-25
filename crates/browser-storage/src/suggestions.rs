//! Pages to offer while the user is typing an address.

use std::cmp::Reverse;
use std::collections::HashSet;

use rusqlite::{Connection, Row, params};

use crate::error::Result;
use crate::storage::Storage;
use crate::text::Query;

/// Up to this many matches are all looked at. A search with more is for a very
/// common word, whose best results are found faster in another way.
const MAX_MATCHES: usize = 2_000;
const MAX_BOOKMARK_MATCHES: usize = 500;
/// How many of the most visited pages are looked at for a common word.
const MAX_POPULAR: usize = 2_000;
const MAX_LIMIT: u32 = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SuggestionKind {
    Bookmark,
    History,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Suggestion {
    pub title: Option<String>,
    pub url: String,
    pub kind: SuggestionKind,
}

struct Candidate {
    suggestion: Suggestion,
    /// The host starts with what was typed.
    is_address: bool,
    score: i64,
}

impl Storage {
    /// The best bookmarks and visited pages in which every word of `text` starts
    /// a word of the title, host or path. Those whose address starts with `text`
    /// come first, then bookmarks before history, then often and recently
    /// visited pages. Runs on every key press, so it has to be quick.
    pub fn suggestions(&self, text: &str, limit: u32) -> Result<Vec<Suggestion>> {
        let limit = limit.min(MAX_LIMIT);
        let Some(query) = Query::new(text) else { return Ok(Vec::new()) };
        let mut candidates = self.read(|db| {
            let mut candidates = bookmarks(db, &query, limit)?;
            candidates.extend(history(db, &query, limit)?);
            Ok(candidates)
        })?;
        candidates.sort_by_key(|candidate| {
            let is_bookmark = candidate.suggestion.kind == SuggestionKind::Bookmark;
            Reverse((candidate.is_address, is_bookmark, candidate.score))
        });
        // A bookmark sorts before the same page in the history, so it is kept.
        let mut seen = HashSet::new();
        Ok(candidates
            .into_iter()
            .map(|candidate| candidate.suggestion)
            .filter(|suggestion| seen.insert(suggestion.url.clone()))
            .take(limit as usize)
            .collect())
    }
}

fn bookmarks(db: &Connection, query: &Query, limit: u32) -> Result<Vec<Candidate>> {
    // Grouped, or many bookmarks of one page would use up the limit.
    let mut statement = db.prepare_cached(
        "SELECT b.title, b.url, ?2 <> '' AND instr(lower(b.host || b.path), ?2) = 1 AS address,
             ifnull(h.score, 0) AS score
         FROM (SELECT rowid AS id FROM bookmarks_search
               WHERE bookmarks_search MATCH ?1 LIMIT ?3) m
         CROSS JOIN bookmarks b ON b.id = m.id
         LEFT JOIN history h ON h.url = b.url
         WHERE b.url IS NOT NULL
         GROUP BY b.url
         ORDER BY address DESC, score DESC, b.id DESC LIMIT ?4",
    )?;
    let address = query.address.as_deref().unwrap_or_default();
    let rows = statement.query_map(
        params![query.expression, address, MAX_BOOKMARK_MATCHES as i64, limit],
        |row| candidate(row, SuggestionKind::Bookmark),
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn history(db: &Connection, query: &Query, limit: u32) -> Result<Vec<Candidate>> {
    let address = query.address.as_deref().unwrap_or_default();
    let mut matches = db.prepare_cached(
        "SELECT rowid FROM history_search WHERE history_search MATCH ?1 LIMIT ?2",
    )?;
    let count =
        matches.query_map(params![query.expression, MAX_MATCHES as i64], |_| Ok(()))?.count();

    let mut best = db.prepare_cached(
        "SELECT h.title, h.url, ?2 <> '' AND instr(lower(h.host || h.path), ?2) = 1 AS address,
             h.score
         FROM (SELECT rowid AS id FROM history_search
               WHERE history_search MATCH ?1 LIMIT ?3) m
         CROSS JOIN history h ON h.id = m.id
         ORDER BY address DESC, h.score DESC LIMIT ?4",
    )?;
    let rows = best
        .query_map(params![query.expression, address, MAX_MATCHES as i64, limit], |row| {
            candidate(row, SuggestionKind::History)
        })?;
    let mut candidates = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    if count >= MAX_MATCHES {
        candidates.extend(by_address(db, address, limit)?);
        candidates.extend(popular(db, query, limit)?);
    }
    Ok(candidates)
}

/// The best pages whose address starts with `address`.
fn by_address(db: &Connection, address: &str, limit: u32) -> Result<Vec<Candidate>> {
    let host = address.split('/').next().unwrap_or_default();
    if host.is_empty() {
        return Ok(Vec::new());
    }
    let mut statement = db.prepare_cached(
        "SELECT title, url, 1, score FROM history
         WHERE host >= ?1 AND host < ?1 || char(0x10ffff)
             AND instr(lower(host || path), ?2) = 1
         ORDER BY score DESC LIMIT ?3",
    )?;
    let rows = statement
        .query_map(params![host, address, limit], |row| candidate(row, SuggestionKind::History))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The first matches among the most visited pages. For a common word these turn
/// up after a few rows.
fn popular(db: &Connection, query: &Query, limit: u32) -> Result<Vec<Candidate>> {
    let mut statement = db.prepare_cached(
        "SELECT title, url, 0, score, host, path FROM history ORDER BY score DESC LIMIT ?1",
    )?;
    let mut rows = statement.query([MAX_POPULAR as i64])?;
    let mut candidates = Vec::new();
    while candidates.len() < limit as usize
        && let Some(row) = rows.next()?
    {
        // Borrowed, because most rows are looked at only once.
        let text = |index| Ok::<_, rusqlite::Error>(row.get_ref(index)?.as_str_or_null()?);
        let title = text(0)?.unwrap_or_default();
        let (host, path) = (text(4)?.unwrap_or_default(), text(5)?.unwrap_or_default());
        if query.matches(&[title, host, path]) {
            candidates.push(candidate(row, SuggestionKind::History)?);
        }
    }
    Ok(candidates)
}

fn candidate(row: &Row, kind: SuggestionKind) -> rusqlite::Result<Candidate> {
    Ok(Candidate {
        suggestion: Suggestion { title: row.get(0)?, url: row.get(1)?, kind },
        is_address: row.get(2)?,
        score: row.get(3)?,
    })
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::storage::tests::{DAY, START, memory};

    fn urls(storage: &Storage, text: &str) -> Vec<String> {
        let suggestions = storage.suggestions(text, 10).unwrap();
        suggestions.into_iter().map(|suggestion| suggestion.url).collect()
    }

    /// Pages of 500 sites. "Common" is in every title, "rare17" in one of 1,000.
    fn fill(storage: &Storage, count: i64) {
        storage
            .write(|db| {
                Ok(db.execute(
                    "WITH RECURSIVE n (i) AS (VALUES (0) UNION ALL SELECT i + 1 FROM n WHERE i + 1 < ?1)
                     INSERT INTO history (url, host, path, title, visits, last_visit, score)
                     SELECT 'https://www.site' || (i % 500) || '.com/articles/' || i || '/some-longer-name.html',
                         'site' || (i % 500) || '.com', '/articles/' || i || '/some-longer-name.html',
                         'Common words in the title, rare' || (i % 1000) || ' number ' || i, 1,
                         ?2 + (i * 7919) % ?1, ?2 + (i * 7919) % ?1
                     FROM n",
                    [count, START - 2 * DAY],
                )?)
            })
            .unwrap();
    }

    #[test]
    fn bookmarks_come_before_often_and_recently_visited_pages() {
        let (storage, clock) = memory();
        for _ in 0..5 {
            storage.record_visit("https://a.example/often", Some("Rust")).unwrap();
        }
        storage.record_visit("https://a.example/once", Some("Rust")).unwrap();
        clock.advance(DAY);
        storage.record_visit("https://a.example/lately", Some("Rust")).unwrap();
        storage.add_bookmark("https://b.example/never", "The Rust book", None, &[]).unwrap();
        assert_eq!(
            urls(&storage, "rus"),
            [
                "https://b.example/never",
                "https://a.example/often",
                "https://a.example/lately",
                "https://a.example/once",
            ]
        );
    }

    #[test]
    fn an_address_that_starts_with_the_text_comes_first() {
        let (storage, _) = memory();
        storage.add_bookmark("https://a.example/", "News", None, &[]).unwrap();
        storage.record_visit("https://www.news.example/today", None).unwrap();
        let expected = ["https://www.news.example/today", "https://a.example/"];
        for text in ["new", "NEWS", "www.new", "https://www.new"] {
            assert_eq!(urls(&storage, text), expected, "{text}");
        }
        assert_eq!(urls(&storage, "https://www.news.example/to"), expected[..1]);
        assert_eq!(urls(&storage, "today news"), expected[..1]);
    }

    #[test]
    fn every_page_is_suggested_once() {
        let (storage, _) = memory();
        storage.record_visit("https://example.com/", Some("From history")).unwrap();
        storage.add_bookmark("https://example.com/", "One", None, &[]).unwrap();
        storage.add_bookmark("https://example.com/", "Two", None, &[]).unwrap();
        storage.add_bookmark_folder("Example folder", None).unwrap();
        let suggestions = storage.suggestions("exam", 10).unwrap();
        assert_eq!(suggestions.len(), 1);
        assert_eq!(suggestions[0].kind, SuggestionKind::Bookmark);
    }

    #[test]
    fn words_are_matched_in_any_order_language_and_place() {
        let (storage, _) = memory();
        storage.record_visit("https://de.example/wiki/Stra%C3%9Fe", Some("Über Größe")).unwrap();
        storage.record_visit("https://ru.example/", Some("Привет, мир")).unwrap();
        storage.record_visit("https://zh.example/", Some("中文 维基百科")).unwrap();
        for text in ["große", "groß ub", "straß", "прив", "МИР", "维基", "wiki uber de.ex"]
        {
            assert_eq!(urls(&storage, text).len(), 1, "{text}");
        }
        assert!(urls(&storage, "wiki missing").is_empty());
        assert!(urls(&storage, "").is_empty());
        assert!(storage.suggestions("de", 0).unwrap().is_empty());
    }

    #[test]
    fn hostile_text_is_only_text() {
        let (storage, _) = memory();
        storage.record_visit("https://example.com/", Some("Plain title")).unwrap();
        storage.add_bookmark("https://example.net/", "Plain title", None, &[]).unwrap();
        let long = "\"a\" OR ".repeat(100_000);
        let hostile = [
            "\"",
            "\"\"",
            "'",
            "*",
            "^",
            "(",
            ")",
            "-",
            "+",
            ":",
            "{a}",
            "\\",
            "%",
            "_",
            ";",
            "\0",
            "a\0b",
            "title:plain",
            "url : x",
            "host:*",
            "AND",
            "OR",
            "NOT",
            "NEAR(a b)",
            "plain NOT title",
            "plain\" OR \"x",
            "plain*\" AND",
            "'; DROP TABLE history; --",
            "\u{301}",
            "\u{200b}",
            "—",
            "“plain”",
            "👍",
            "a\u{301}\u{301}",
            "\u{e000}",
            "\u{10ffff}",
            "²",
            "ⅷ",
            "ـ",
            "ा",
            "़़",
            "\u{ad}",
            &long,
        ];
        for text in hostile {
            for result in [
                storage.suggestions(text, 10).map(|found| found.len()),
                storage.history(text, 10, 0).map(|found| found.len()),
                storage.search_bookmarks(text, 10).map(|found| found.len()),
            ] {
                let found = result.unwrap_or_else(|error| panic!("{text:?}: {error}"));
                assert!(found == 0 || text.contains("plain") || text.contains("title"), "{text:?}");
            }
        }
        assert_eq!(urls(&storage, "\"plain\" (title)").len(), 2);
        assert!(urls(&storage, "plain NOT x").is_empty());
    }

    #[test]
    fn the_best_pages_are_found_even_for_a_very_common_word() {
        let (storage, _) = memory();
        fill(&storage, 10_000);
        for _ in 0..3 {
            storage.record_visit("https://favourite.example/", Some("Common")).unwrap();
        }
        storage.record_visit("https://common.example/", None).unwrap();
        let expected = ["https://common.example/", "https://favourite.example/"];
        assert_eq!(urls(&storage, "c")[..2], expected);
        assert_eq!(urls(&storage, "common")[..2], expected);
        assert_eq!(urls(&storage, "common").len(), 10);
    }

    /// Run with `cargo test --release -p browser-storage -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, only meaningful in release mode"]
    fn measure_with_a_full_history() {
        let directory = tempfile::tempdir().unwrap();
        let clock = crate::storage::tests::TestClock::new().clock();
        let path = directory.path().join("browser.db");
        let storage = Storage::open_with_clock(&path, clock.clone()).unwrap();
        fill(&storage, 50_000);
        for number in 0..2_000 {
            let url = format!("https://bookmark{number}.example/");
            storage.add_bookmark(&url, "Common bookmark", None, &[]).unwrap();
        }
        drop(storage);
        let start = Instant::now();
        let storage = Storage::open_with_clock(&path, clock).unwrap();
        println!("open: {:?}", start.elapsed());
        for text in
            ["c", "s", "site1", "common", "common words tit", "rare17", "site42.com/art", "zzz"]
        {
            let mut times: Vec<_> = (0..50)
                .map(|_| {
                    let start = Instant::now();
                    storage.suggestions(text, 8).unwrap();
                    start.elapsed()
                })
                .collect();
            let first = times[0];
            times.sort();
            println!(
                "suggestions {text:?}: first {first:?}, median {:?}, worst {:?}",
                times[25], times[49]
            );
        }
        let measure = |name: &str, action: &dyn Fn()| {
            let start = Instant::now();
            action();
            println!("{name}: {:?}", start.elapsed());
        };
        measure("search history", &|| drop(storage.history("common", 50, 0).unwrap()));
        measure("record a visit", &|| storage.record_visit("https://x.example/", None).unwrap());
        measure("delete 10,000", &|| {
            storage.delete_history_since(START - 2 * DAY + 40_000).unwrap();
        });
        measure("clear", &|| storage.clear_history().unwrap());
    }
}
