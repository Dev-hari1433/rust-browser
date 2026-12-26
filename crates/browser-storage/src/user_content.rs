//! Scripts and styles that the user adds to websites. What they mean is up to the
//! `browser-ext` crate; here they are only text.

use rusqlite::{Row, params};

use crate::error::{Result, StorageError};
use crate::storage::Storage;
use crate::text::clean_title;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserContentKind {
    Script,
    Style,
}

impl UserContentKind {
    fn name(self) -> &'static str {
        match self {
            Self::Script => "script",
            Self::Style => "style",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserContent {
    /// 0 for one that is not stored yet.
    pub id: i64,
    pub kind: UserContentKind,
    pub name: String,
    /// The site a style is for. Empty for scripts, which say so themselves.
    pub site: String,
    pub source: String,
    pub enabled: bool,
}

fn read(row: &Row) -> rusqlite::Result<UserContent> {
    let kind: String = row.get(1)?;
    Ok(UserContent {
        id: row.get(0)?,
        kind: if kind == "script" { UserContentKind::Script } else { UserContentKind::Style },
        name: row.get(2)?,
        site: row.get(3)?,
        source: row.get(4)?,
        enabled: row.get(5)?,
    })
}

impl Storage {
    /// In the order they were added.
    pub fn user_content(&self) -> Result<Vec<UserContent>> {
        self.read(|db| {
            let mut statement = db.prepare(
                "SELECT id, kind, name, site, source, enabled FROM user_content ORDER BY id",
            )?;
            Ok(statement.query_map([], read)?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Adds `content`, or replaces the one with the same id. Returns the id.
    pub fn save_user_content(&self, content: &UserContent) -> Result<i64> {
        let name = clean_title(&content.name).ok_or(StorageError::InvalidValue("name"))?;
        self.write(|db| {
            let UserContent { id, kind, site, source, enabled, .. } = content;
            if *id == 0 {
                db.execute(
                    "INSERT INTO user_content (kind, name, site, source, enabled)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![kind.name(), name, site, source, enabled],
                )?;
                return Ok(db.last_insert_rowid());
            }
            let changed = db.execute(
                "UPDATE user_content SET name = ?2, site = ?3, source = ?4, enabled = ?5
                 WHERE id = ?1 AND kind = ?6",
                params![id, name, site, source, enabled, kind.name()],
            )?;
            if changed == 0 { Err(StorageError::NotFound) } else { Ok(*id) }
        })
    }

    pub fn enable_user_content(&self, id: i64, enabled: bool) -> Result<()> {
        self.write(|db| {
            let sql = "UPDATE user_content SET enabled = ?2 WHERE id = ?1";
            match db.execute(sql, params![id, enabled])? {
                0 => Err(StorageError::NotFound),
                _ => Ok(()),
            }
        })
    }

    pub fn remove_user_content(&self, id: i64) -> Result<()> {
        self.erase(|db| {
            db.execute("DELETE FROM user_content WHERE id = ?1", [id])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::memory;

    #[test]
    fn content_is_stored_changed_and_removed() {
        let (storage, _) = memory();
        let mut script = UserContent {
            id: 0,
            kind: UserContentKind::Script,
            name: "Hello".into(),
            site: String::new(),
            source: "alert(1)\n".into(),
            enabled: true,
        };
        script.id = storage.save_user_content(&script).unwrap();
        let mut style = UserContent {
            id: 0,
            kind: UserContentKind::Style,
            name: "Red".into(),
            site: "a.example".into(),
            source: "p{color:red}".into(),
            enabled: false,
        };
        style.id = storage.save_user_content(&style).unwrap();
        assert_eq!(storage.user_content().unwrap(), [script.clone(), style.clone()]);

        script.source = "alert(2)".into();
        assert_eq!(storage.save_user_content(&script).unwrap(), script.id);
        storage.enable_user_content(style.id, true).unwrap();
        style.enabled = true;
        assert_eq!(storage.user_content().unwrap(), [script.clone(), style.clone()]);

        storage.remove_user_content(script.id).unwrap();
        assert_eq!(storage.user_content().unwrap(), [style]);
        assert!(storage.save_user_content(&script).is_err());
        assert!(storage.enable_user_content(script.id, true).is_err());
    }
}
