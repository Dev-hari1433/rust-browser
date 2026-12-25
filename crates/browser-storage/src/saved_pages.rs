//! Pages kept for reading without a network. The pages themselves are files, which
//! whoever calls this writes and deletes.

use rusqlite::{OptionalExtension, Row, params};

use crate::error::Result;
use crate::storage::Storage;
use crate::text::{clean_title, web_url};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SavedPage {
    pub id: i64,
    pub url: String,
    pub title: String,
    /// Name within the directory of saved pages.
    pub file: String,
    pub size: u64,
    /// Milliseconds since 1970.
    pub saved_at: i64,
}

const COLUMNS: &str = "id, url, title, file, size, saved_at";

fn read(row: &Row) -> rusqlite::Result<SavedPage> {
    Ok(SavedPage {
        id: row.get(0)?,
        url: row.get(1)?,
        title: row.get(2)?,
        file: row.get(3)?,
        size: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
        saved_at: row.get(5)?,
    })
}

impl Storage {
    /// The latest first.
    pub fn saved_pages(&self) -> Result<Vec<SavedPage>> {
        self.read(|db| {
            let sql = format!("SELECT {COLUMNS} FROM saved_pages ORDER BY saved_at DESC, id DESC");
            let mut statement = db.prepare(&sql)?;
            Ok(statement.query_map([], read)?.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn saved_page(&self, id: i64) -> Result<Option<SavedPage>> {
        self.read(|db| {
            let sql = format!("SELECT {COLUMNS} FROM saved_pages WHERE id = ?1");
            Ok(db.query_row(&sql, [id], read).optional()?)
        })
    }

    pub fn add_saved_page(&self, url: &str, title: &str, file: &str, size: u64) -> Result<i64> {
        let url = web_url(url)?;
        let title = clean_title(title).unwrap_or_else(|| url.as_str().to_owned());
        let size = i64::try_from(size).unwrap_or(i64::MAX);
        let now = self.now();
        self.write(|db| {
            db.execute(
                "INSERT INTO saved_pages (url, title, file, size, saved_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![url.as_str(), title, file, size, now],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    /// Forgets the page. Its file is the caller's to delete, before this.
    pub fn remove_saved_page(&self, id: i64) -> Result<()> {
        self.erase(|db| {
            db.execute("DELETE FROM saved_pages WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn clear_saved_pages(&self) -> Result<()> {
        self.erase(|db| {
            db.execute("DELETE FROM saved_pages", [])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::storage::Storage;
    use crate::storage::tests::{TestClock, memory, on_disk};

    #[test]
    fn pages_are_listed_by_date_and_can_be_removed() {
        let (storage, clock) = memory();
        let old = storage.add_saved_page("https://a.example/", "A", "1.html", 10).unwrap();
        clock.advance(1);
        let new = storage.add_saved_page("https://a.example/", "", "2.html", 20).unwrap();
        let pages = storage.saved_pages().unwrap();
        assert_eq!(pages.iter().map(|page| page.id).collect::<Vec<_>>(), [new, old]);
        assert_eq!((pages[0].title.as_str(), pages[0].size), ("https://a.example/", 20));
        assert_eq!(storage.saved_page(old).unwrap().unwrap(), pages[1]);
        storage.remove_saved_page(new).unwrap();
        assert_eq!(storage.saved_page(new).unwrap(), None);
        storage.clear_saved_pages().unwrap();
        assert!(storage.saved_pages().unwrap().is_empty());
        assert!(storage.add_saved_page("about:blank", "", "3.html", 1).is_err());
    }

    #[test]
    fn removed_pages_leave_nothing_in_the_database() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("browser.db");
        let storage = Storage::open_with_clock(&path, TestClock::new().clock()).unwrap();
        let id = storage.add_saved_page("https://secret.example/", "x", "1.html", 1).unwrap();
        assert!(on_disk(directory.path(), "secret.example"));
        storage.remove_saved_page(id).unwrap();
        assert!(!on_disk(directory.path(), "secret.example"));
    }
}
