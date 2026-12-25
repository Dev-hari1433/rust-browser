//! The sites on the start page.

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::error::{Result, StorageError};
use crate::storage::Storage;
use crate::text::{clean_title, web_url};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Shortcut {
    pub id: i64,
    pub title: String,
    pub url: String,
}

fn read(row: &Row) -> rusqlite::Result<Shortcut> {
    Ok(Shortcut { id: row.get(0)?, title: row.get(1)?, url: row.get(2)? })
}

/// Gives the shortcuts the positions 0, 1, 2 and so on, in this order.
fn renumber(db: &Connection, ids: &[i64]) -> Result<()> {
    let mut statement = db.prepare("UPDATE shortcuts SET position = ?2 WHERE id = ?1")?;
    for (id, position) in ids.iter().zip(0i64..) {
        statement.execute(params![id, position])?;
    }
    Ok(())
}

fn ids(db: &Connection) -> Result<Vec<i64>> {
    let mut statement = db.prepare("SELECT id FROM shortcuts ORDER BY position, id")?;
    let ids = statement.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

impl Storage {
    /// In the order the user chose.
    pub fn shortcuts(&self) -> Result<Vec<Shortcut>> {
        self.read(|db| {
            let mut statement =
                db.prepare("SELECT id, title, url FROM shortcuts ORDER BY position, id")?;
            Ok(statement.query_map([], read)?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Adds a shortcut at the end. If there is one for this address already, it only
    /// gets the new title.
    pub fn add_shortcut(&self, url: &str, title: &str) -> Result<i64> {
        let url = web_url(url)?;
        let title = title_or_host(title, &url);
        self.write(|db| {
            Ok(db.query_row(
                "INSERT INTO shortcuts (position, title, url)
                 VALUES ((SELECT COALESCE(MAX(position), -1) + 1 FROM shortcuts), ?1, ?2)
                 ON CONFLICT (url) DO UPDATE SET title = excluded.title RETURNING id",
                params![title, url.as_str()],
                |row| row.get(0),
            )?)
        })
    }

    pub fn update_shortcut(&self, id: i64, url: &str, title: &str) -> Result<()> {
        let url = web_url(url)?;
        let title = title_or_host(title, &url);
        self.write(|db| {
            // Two shortcuts to one address would look the same.
            db.execute(
                "DELETE FROM shortcuts WHERE url = ?1 AND id <> ?2",
                params![url.as_str(), id],
            )?;
            let changed = db.execute(
                "UPDATE shortcuts SET title = ?2, url = ?3 WHERE id = ?1",
                params![id, title, url.as_str()],
            )?;
            if changed == 0 { Err(StorageError::NotFound) } else { Ok(()) }
        })
    }

    pub fn remove_shortcut(&self, id: i64) -> Result<()> {
        self.erase(|db| {
            db.execute("DELETE FROM shortcuts WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    /// Moves a shortcut to a place counted from 0. Too large a number means the end.
    pub fn move_shortcut(&self, id: i64, to: usize) -> Result<()> {
        self.write(|db| {
            let mut ids = ids(db)?;
            let from = ids.iter().position(|other| *other == id).ok_or(StorageError::NotFound)?;
            ids.remove(from);
            ids.insert(to.min(ids.len()), id);
            renumber(db, &ids)
        })
    }

    pub fn has_shortcut(&self, url: &str) -> Result<bool> {
        self.read(|db| {
            let found: Option<i64> = db
                .query_row("SELECT id FROM shortcuts WHERE url = ?1", [url], |row| row.get(0))
                .optional()?;
            Ok(found.is_some())
        })
    }
}

fn title_or_host(title: &str, url: &url::Url) -> String {
    clean_title(title)
        .unwrap_or_else(|| url.host_str().unwrap_or_default().trim_start_matches("www.").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::memory;

    fn titles(storage: &Storage) -> Vec<String> {
        storage.shortcuts().unwrap().into_iter().map(|shortcut| shortcut.title).collect()
    }

    #[test]
    fn shortcuts_can_be_added_edited_and_removed() {
        let (storage, _) = memory();
        let first = storage.add_shortcut("https://www.a.example/", " ").unwrap();
        let second = storage.add_shortcut("https://b.example/", "B").unwrap();
        assert_eq!(titles(&storage), ["a.example", "B"]);
        assert_eq!(storage.add_shortcut("https://b.example/", "Bee").unwrap(), second);
        assert_eq!(titles(&storage), ["a.example", "Bee"]);
        assert!(storage.has_shortcut("https://b.example/").unwrap());

        storage.update_shortcut(first, "https://c.example/", "C").unwrap();
        assert_eq!(
            storage.shortcuts().unwrap()[0],
            Shortcut { id: first, title: "C".into(), url: "https://c.example/".into() }
        );
        storage.update_shortcut(first, "https://b.example/", "Only").unwrap();
        assert_eq!(titles(&storage), ["Only"]);
        storage.remove_shortcut(first).unwrap();
        assert!(storage.shortcuts().unwrap().is_empty());
        assert!(storage.update_shortcut(first, "https://b.example/", "x").is_err());
        assert!(storage.add_shortcut("javascript:alert(1)", "x").is_err());
    }

    #[test]
    fn shortcuts_can_be_moved() {
        let (storage, _) = memory();
        let ids: Vec<_> = ["a", "b", "c", "d"]
            .map(|name| storage.add_shortcut(&format!("https://{name}.example/"), name).unwrap())
            .into();
        storage.move_shortcut(ids[3], 0).unwrap();
        assert_eq!(titles(&storage), ["d", "a", "b", "c"]);
        storage.move_shortcut(ids[0], 2).unwrap();
        assert_eq!(titles(&storage), ["d", "b", "a", "c"]);
        storage.move_shortcut(ids[1], 99).unwrap();
        assert_eq!(titles(&storage), ["d", "a", "c", "b"]);
        assert!(storage.move_shortcut(99, 0).is_err());
        storage.remove_shortcut(ids[2]).unwrap();
        storage.add_shortcut("https://e.example/", "e").unwrap();
        assert_eq!(titles(&storage), ["d", "a", "b", "e"]);
    }
}
