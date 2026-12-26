//! The pages visited, one entry per address.

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::error::Result;
use crate::schema::HISTORY_REMOVED_TRIGGER;
use crate::storage::Storage;
use crate::text::{Query, SearchableUrl, clean_title, page_url};

/// Erasing an entry from the search index takes about 2 ms. From this many on, writing
/// the index anew is faster.
const REBUILD_FROM: i64 = 500;
const DAY: i64 = 24 * 60 * 60 * 1000;
const MAX_AGE: i64 = 365 * DAY;
const MAX_ENTRIES: i64 = 50_000;
/// Counting all entries on every visit would be wasteful, so the limit may be
/// exceeded by this many.
const PRUNE_EVERY: i64 = 100;
/// The time after which a visit counts half as much for suggestions.
const HALF_LIFE: f64 = 14.0 * DAY as f64;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistoryItem {
    pub id: i64,
    pub url: String,
    pub title: Option<String>,
    pub visits: u32,
    /// The last visit, in milliseconds since 1970.
    pub visited_at: i64,
}

impl Storage {
    /// Counts a visit. Anything but http and https is silently left out, so the
    /// caller can report every navigation.
    pub fn record_visit(&self, url: &str, title: Option<&str>) -> Result<()> {
        let Ok(url) = page_url(url) else { return Ok(()) };
        let title = title.and_then(clean_title);
        let now = self.now();
        let added = self.write(|db| {
            let known = db
                .prepare_cached("SELECT id, score FROM history WHERE url = ?1")?
                .query_row([url.as_str()], |row| Ok((row.get::<_, i64>(0)?, row.get(1)?)))
                .optional()?;
            if let Some((id, score)) = known {
                db.prepare_cached(
                    "UPDATE history SET visits = visits + 1, last_visit = ?2, score = ?3,
                         title = ifnull(?4, title)
                     WHERE id = ?1",
                )?
                .execute(params![
                    id,
                    now,
                    score_after_visit(Some(score), now),
                    title
                ])?;
                return Ok(None);
            }
            let searchable = SearchableUrl::new(&url);
            db.prepare_cached(
                "INSERT INTO history (url, host, path, title, visits, last_visit, score)
                 VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)",
            )?
            .execute(params![
                url.as_str(),
                searchable.host,
                searchable.path,
                title,
                now,
                score_after_visit(None, now),
            ])?;
            Ok(Some(db.last_insert_rowid()))
        })?;
        match added {
            Some(id) if id % PRUNE_EVERY == 0 => self.prune_history(),
            _ => Ok(()),
        }
    }

    /// Sets the title of a page already in the history, as it is known only some
    /// time after the visit.
    pub fn update_title(&self, url: &str, title: &str) -> Result<()> {
        let (Ok(url), Some(title)) = (page_url(url), clean_title(title)) else { return Ok(()) };
        self.write(|db| {
            db.prepare_cached("UPDATE history SET title = ?2 WHERE url = ?1 AND title IS NOT ?2")?
                .execute(params![url.as_str(), title])?;
            Ok(())
        })
    }

    /// Pages with words starting with those in `text`, or all of them if it is
    /// blank, most recent first.
    pub fn history(&self, text: &str, limit: u32, offset: u32) -> Result<Vec<HistoryItem>> {
        const COLUMNS: &str = "h.id, h.url, h.title, h.visits, h.last_visit";
        const ORDER: &str = "ORDER BY h.last_visit DESC, h.id DESC LIMIT ?1 OFFSET ?2";
        if text.trim().is_empty() {
            let sql = format!("SELECT {COLUMNS} FROM history h {ORDER}");
            return self.read(|db| items(db, &sql, params![limit, offset]));
        }
        let Some(query) = Query::new(text) else { return Ok(Vec::new()) };
        let sql = format!(
            "SELECT {COLUMNS} FROM history_search s JOIN history h ON h.id = s.rowid
             WHERE history_search MATCH ?3 {ORDER}"
        );
        self.read(|db| items(db, &sql, params![limit, offset, query.expression]))
    }

    /// The page of each site that was visited most often and recently, best site first.
    pub fn frequent_sites(&self, limit: u32) -> Result<Vec<HistoryItem>> {
        // SQLite takes the other columns from the row with the highest score.
        const SQL: &str = "SELECT id, url, title, visits, last_visit, max(score) AS best
             FROM history GROUP BY host ORDER BY best DESC LIMIT ?1";
        self.read(|db| items(db, SQL, params![limit]))
    }

    pub fn delete_history_item(&self, id: i64) -> Result<()> {
        self.erase(|db| {
            db.execute("DELETE FROM history WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// Deletes every page visited at or after `since` (milliseconds since 1970),
    /// including those that had been visited before as well: a remaining entry
    /// would still give away the site.
    pub fn delete_history_since(&self, since: i64) -> Result<()> {
        self.erase(|db| {
            let count: i64 = db.query_row(
                "SELECT count(*) FROM history WHERE last_visit >= ?1",
                [since],
                |row| row.get(0),
            )?;
            if count < REBUILD_FROM {
                db.execute("DELETE FROM history WHERE last_visit >= ?1", [since])?;
                return Ok(());
            }
            db.execute("DROP TRIGGER history_removed", [])?;
            db.execute("DELETE FROM history WHERE last_visit >= ?1", [since])?;
            db.execute_batch(&format!(
                "INSERT INTO history_search (history_search) VALUES ('rebuild');
                 {HISTORY_REMOVED_TRIGGER}"
            ))?;
            Ok(())
        })
    }

    pub fn clear_history(&self) -> Result<()> {
        self.erase(|db| {
            // Dropping the whole search index is far faster than removing every
            // entry from it.
            db.execute_batch(&format!(
                "DROP TRIGGER history_removed;
                 DELETE FROM history;
                 INSERT INTO history_search (history_search) VALUES ('delete-all');
                 {HISTORY_REMOVED_TRIGGER}"
            ))?;
            Ok(())
        })
    }

    /// Forgets where the user has been. Bookmarks, site settings, permissions and
    /// downloads are things they chose to keep.
    pub fn clear_browsing_data(&self) -> Result<()> {
        self.clear_history()
    }

    /// Deletes what is too old or too much.
    pub(crate) fn prune_history(&self) -> Result<()> {
        let oldest = self.now().saturating_sub(MAX_AGE);
        self.write(|db| {
            db.execute("DELETE FROM history WHERE last_visit < ?1", [oldest])?;
            db.execute(
                "DELETE FROM history WHERE id IN (
                     SELECT id FROM history ORDER BY last_visit DESC, id DESC LIMIT -1 OFFSET ?1
                 )",
                [MAX_ENTRIES],
            )?;
            Ok(())
        })
    }
}

/// Each visit is worth one point that halves every [`HALF_LIFE`]. Rather than
/// the points, which change all the time, this is the moment at which they will
/// be down to one: it only changes with a visit and orders pages the same way.
fn score_after_visit(score: Option<i64>, now: i64) -> i64 {
    let points = score.map_or(0.0, |score| ((score.saturating_sub(now)) as f64 / HALF_LIFE).exp2());
    now.saturating_add((HALF_LIFE * (points + 1.0).log2()) as i64)
}

fn items(db: &Connection, sql: &str, params: impl rusqlite::Params) -> Result<Vec<HistoryItem>> {
    let mut statement = db.prepare_cached(sql)?;
    let rows = statement.query_map(params, |row: &Row| {
        Ok(HistoryItem {
            id: row.get(0)?,
            url: row.get(1)?,
            title: row.get(2)?,
            visits: row.get(3)?,
            visited_at: row.get(4)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::{START, memory, on_disk};

    fn urls(storage: &Storage, text: &str) -> Vec<String> {
        storage.history(text, 100, 0).unwrap().into_iter().map(|item| item.url).collect()
    }

    /// Adds `count` pages, one per second from `START` on.
    fn fill(storage: &Storage, count: i64) {
        storage
            .write(|db| {
                Ok(db.execute(
                    "WITH RECURSIVE n (i) AS (VALUES (0) UNION ALL SELECT i + 1 FROM n WHERE i + 1 < ?1)
                     INSERT INTO history (url, host, path, title, visits, last_visit, score)
                     SELECT 'https://site.example/' || i, 'site.example', '/' || i, 'Page', 1,
                         ?2 + i * 1000, ?2 + i * 1000
                     FROM n",
                    [count, START],
                )?)
            })
            .unwrap();
    }

    #[test]
    fn visits_to_one_page_are_counted_together() {
        let (storage, clock) = memory();
        storage.record_visit("https://me:pw@example.com/a#top", Some("A page")).unwrap();
        clock.advance(5);
        storage.record_visit("https://example.com/a#end", None).unwrap();
        let items = storage.history("", 10, 0).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].url, "https://example.com/a");
        assert_eq!(items[0].title.as_deref(), Some("A page"));
        assert_eq!((items[0].visits, items[0].visited_at), (2, START + 5));
    }

    #[test]
    fn frequent_sites_are_there_once_with_their_best_page() {
        let (storage, clock) = memory();
        for path in ["a", "a", "b"] {
            storage.record_visit(&format!("https://often.example/{path}"), Some(path)).unwrap();
            clock.advance(5);
        }
        storage.record_visit("https://once.example/", None).unwrap();
        let sites = storage.frequent_sites(5).unwrap();
        let found: Vec<_> = sites.iter().map(|site| (site.url.as_str(), site.visits)).collect();
        assert_eq!(found, [("https://often.example/a", 2), ("https://once.example/", 1)]);
        assert_eq!(storage.frequent_sites(1).unwrap().len(), 1);
    }

    #[test]
    fn only_websites_are_remembered() {
        let (storage, _) = memory();
        for url in ["about:blank", "data:text/html,x", "file:///a", "blob:https://a/b", "nonsense"]
        {
            storage.record_visit(url, Some("x")).unwrap();
            storage.update_title(url, "x").unwrap();
        }
        assert!(urls(&storage, "").is_empty());
    }

    #[test]
    fn a_later_title_can_be_searched_and_the_old_one_not() {
        let (storage, _) = memory();
        storage.record_visit("https://example.com/", Some("Loading")).unwrap();
        storage.update_title("https://example.com/#x", "Résumé").unwrap();
        storage.update_title("https://unknown.example/", "Unknown").unwrap();
        assert_eq!(urls(&storage, "resu").len(), 1);
        assert_eq!(urls(&storage, "RÉSUMÉ").len(), 1);
        assert!(urls(&storage, "loading").is_empty());
        assert!(urls(&storage, "unknown").is_empty());
    }

    #[test]
    fn history_is_paged_from_the_most_recent() {
        let (storage, _) = memory();
        fill(&storage, 10);
        let page = |text, offset| -> Vec<i64> {
            let items = storage.history(text, 4, offset).unwrap();
            items.iter().map(|item| (item.visited_at - START) / 1000).collect()
        };
        for text in ["", "pag exam"] {
            assert_eq!(page(text, 0), [9, 8, 7, 6]);
            assert_eq!(page(text, 8), [1, 0]);
            assert!(page(text, 20).is_empty());
        }
    }

    #[test]
    fn entries_can_be_deleted_one_by_one_since_a_time_or_all() {
        let (storage, _) = memory();
        fill(&storage, 10);
        let id = storage.history("", 1, 9).unwrap()[0].id;
        storage.delete_history_item(id).unwrap();
        assert_eq!(urls(&storage, "").len(), 9);
        storage.delete_history_since(START + 5_000).unwrap();
        assert_eq!(urls(&storage, "page").len(), 4);
        storage.add_bookmark("https://kept.example/", "Kept", None, &[]).unwrap();
        storage.clear_browsing_data().unwrap();
        assert!(urls(&storage, "").is_empty() && urls(&storage, "page").is_empty());
        assert!(storage.is_bookmarked("https://kept.example/").unwrap());
        // The triggers work as before.
        fill(&storage, 2);
        storage.delete_history_since(START + 1_000).unwrap();
        assert_eq!(urls(&storage, "page").len(), 1);
        storage
            .write(|db| {
                Ok(db.execute_batch(
                    "INSERT INTO history_search (history_search, rank) VALUES ('integrity-check', 1)",
                )?)
            })
            .unwrap();
    }

    #[test]
    fn deleted_history_is_erased_from_every_file() {
        type Delete = fn(&Storage) -> Result<()>;
        let ways: [Delete; 4] = [
            |storage| {
                let id = storage.history("quokka", 1, 0)?[0].id;
                storage.delete_history_item(id)
            },
            |storage| storage.delete_history_since(START + DAY),
            |storage| storage.delete_history_since(START),
            Storage::clear_history,
        ];
        for delete in ways {
            let directory = tempfile::tempdir().unwrap();
            let clock = crate::storage::tests::TestClock::new();
            let path = directory.path().join("browser.db");
            let storage = Storage::open_with_clock(path, clock.clock()).unwrap();
            fill(&storage, 600);
            clock.advance(DAY);
            storage.record_visit("https://quokka.example/quokka", Some("Quokka")).unwrap();
            storage.update_title("https://quokka.example/quokka", "My quokka").unwrap();
            assert!(on_disk(directory.path(), "quokka"));
            delete(&storage).unwrap();
            // Including the beginning of the word, which the prefix index holds.
            assert!(!on_disk(directory.path(), "quo"));
        }
    }

    #[test]
    fn old_entries_are_forgotten_after_a_year() {
        let (storage, clock) = memory();
        storage.record_visit("https://old.example/", None).unwrap();
        clock.advance(MAX_AGE / 2);
        storage.record_visit("https://newer.example/", None).unwrap();
        clock.advance(MAX_AGE / 2 + 1);
        storage.prune_history().unwrap();
        assert_eq!(urls(&storage, ""), ["https://newer.example/"]);
    }

    #[test]
    fn the_number_of_entries_stays_limited() {
        let (storage, clock) = memory();
        fill(&storage, MAX_ENTRIES + 50);
        clock.advance(DAY);
        for page in 0..PRUNE_EVERY {
            storage.record_visit(&format!("https://new.example/{page}"), None).unwrap();
        }
        let count: i64 = storage
            .read(|db| Ok(db.query_row("SELECT count(*) FROM history", [], |row| row.get(0))?))
            .unwrap();
        assert!((MAX_ENTRIES..MAX_ENTRIES + PRUNE_EVERY).contains(&count), "{count}");
        assert_eq!(storage.history("new", 1_000, 0).unwrap().len(), PRUNE_EVERY as usize);
        assert!(storage.history("0", 1_000, 0).unwrap().iter().all(|item| item.visited_at > START));
    }

    #[test]
    fn the_score_weighs_frequency_against_recency() {
        let visits = |times: &[i64]| {
            times.iter().fold(None, |score, day| Some(score_after_visit(score, day * DAY)))
        };
        assert!(visits(&[0, 0, 0]) > visits(&[1]));
        assert!(visits(&[0, 0, 0]) < visits(&[60]));
        assert_eq!(visits(&[7]), Some(7 * DAY));
        assert_eq!(visits(&[0, 0]), Some(14 * DAY));
        assert!(score_after_visit(Some(i64::MAX), 0) > 0);
        assert_eq!(score_after_visit(Some(i64::MIN), 5), 5);
    }
}
