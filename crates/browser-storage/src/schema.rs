//! The database format and the steps that lead to it.
//!
//! `PRAGMA user_version` counts the steps already applied. Never edit a step
//! that has been released; append a new one.

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{Result, StorageError};

/// `host` and `path` are readable forms of parts of `url` that exist only to be
/// searched (see `text::SearchableUrl`). `score` orders history by how often and
/// how recently a page was visited (see `history::score_after_visit`).
///
/// The `_search` tables store words only and read the text from the real tables,
/// which is why triggers have to report the exact old text on every change.
/// `secure-delete` makes them erase words instead of marking them as deleted.
const BOOKMARKS_AND_HISTORY: &str = "
CREATE TABLE bookmarks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    parent INTEGER REFERENCES bookmarks (id) DEFERRABLE INITIALLY DEFERRED,
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    url TEXT,
    host TEXT NOT NULL,
    path TEXT NOT NULL,
    tags TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX bookmarks_parent ON bookmarks (parent, position);
CREATE INDEX bookmarks_url ON bookmarks (url);

CREATE VIRTUAL TABLE bookmarks_search USING fts5 (
    title, host, path, tags,
    content = 'bookmarks', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2', prefix = '1 2 3'
);
INSERT INTO bookmarks_search (bookmarks_search, rank) VALUES ('secure-delete', 1);
CREATE TRIGGER bookmarks_added AFTER INSERT ON bookmarks BEGIN
    INSERT INTO bookmarks_search (rowid, title, host, path, tags)
    VALUES (new.id, new.title, new.host, new.path, new.tags);
END;
CREATE TRIGGER bookmarks_removed AFTER DELETE ON bookmarks BEGIN
    INSERT INTO bookmarks_search (bookmarks_search, rowid, title, host, path, tags)
    VALUES ('delete', old.id, old.title, old.host, old.path, old.tags);
END;
CREATE TRIGGER bookmarks_changed AFTER UPDATE OF title, host, path, tags ON bookmarks BEGIN
    INSERT INTO bookmarks_search (bookmarks_search, rowid, title, host, path, tags)
    VALUES ('delete', old.id, old.title, old.host, old.path, old.tags);
    INSERT INTO bookmarks_search (rowid, title, host, path, tags)
    VALUES (new.id, new.title, new.host, new.path, new.tags);
END;

CREATE TABLE history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    url TEXT NOT NULL UNIQUE,
    host TEXT NOT NULL,
    path TEXT NOT NULL,
    title TEXT,
    visits INTEGER NOT NULL,
    last_visit INTEGER NOT NULL,
    score INTEGER NOT NULL
);
CREATE INDEX history_last_visit ON history (last_visit);
CREATE INDEX history_score ON history (score);
CREATE INDEX history_host ON history (host, score);

CREATE VIRTUAL TABLE history_search USING fts5 (
    title, host, path,
    content = 'history', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2', prefix = '1 2 3'
);
INSERT INTO history_search (history_search, rank) VALUES ('secure-delete', 1);
CREATE TRIGGER history_added AFTER INSERT ON history BEGIN
    INSERT INTO history_search (rowid, title, host, path)
    VALUES (new.id, new.title, new.host, new.path);
END;
CREATE TRIGGER history_retitled AFTER UPDATE OF title ON history
WHEN old.title IS NOT new.title BEGIN
    INSERT INTO history_search (history_search, rowid, title, host, path)
    VALUES ('delete', old.id, old.title, old.host, old.path);
    INSERT INTO history_search (rowid, title, host, path)
    VALUES (new.id, new.title, new.host, new.path);
END;
";

/// Separate so that clearing the whole history can go without it for a moment.
pub(crate) const HISTORY_REMOVED_TRIGGER: &str = "
CREATE TRIGGER history_removed AFTER DELETE ON history BEGIN
    INSERT INTO history_search (history_search, rowid, title, host, path)
    VALUES ('delete', old.id, old.title, old.host, old.path);
END;
";

const SITES_AND_DOWNLOADS: &str = "
CREATE TABLE site_settings (
    site TEXT PRIMARY KEY,
    shield_exempt INTEGER NOT NULL,
    desktop_mode INTEGER NOT NULL,
    zoom_percent INTEGER
) WITHOUT ROWID;

CREATE TABLE permissions (
    host TEXT NOT NULL,
    permission TEXT NOT NULL,
    allowed INTEGER NOT NULL,
    PRIMARY KEY (host, permission)
) WITHOUT ROWID;

CREATE TABLE downloads (
    id INTEGER PRIMARY KEY,
    url TEXT NOT NULL,
    file_name TEXT NOT NULL,
    mime TEXT,
    total INTEGER,
    received INTEGER NOT NULL,
    state TEXT NOT NULL,
    validator TEXT,
    part_path TEXT NOT NULL,
    public_uri TEXT,
    created_at INTEGER NOT NULL
);
";

const START_PAGE_AND_EXTRAS: &str = "
CREATE TABLE shortcuts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    url TEXT NOT NULL UNIQUE
);

CREATE TABLE saved_pages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    url TEXT NOT NULL,
    title TEXT NOT NULL,
    file TEXT NOT NULL UNIQUE,
    size INTEGER NOT NULL,
    saved_at INTEGER NOT NULL
);

CREATE TABLE counters (
    name TEXT PRIMARY KEY,
    value INTEGER NOT NULL
) WITHOUT ROWID;

CREATE TABLE user_content (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    site TEXT NOT NULL,
    source TEXT NOT NULL,
    enabled INTEGER NOT NULL
);
";

const SHIELDS_PER_SITE: &str = "
ALTER TABLE site_settings ADD COLUMN blocking INTEGER;
ALTER TABLE site_settings ADD COLUMN https_upgrade INTEGER;
ALTER TABLE site_settings ADD COLUMN block_scripts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE site_settings ADD COLUMN allow_fingerprinting INTEGER NOT NULL DEFAULT 0;
ALTER TABLE site_settings ADD COLUMN block_notices INTEGER;
";

const FOLDERS_AND_SCRIPTS: &str = "
ALTER TABLE site_settings ADD COLUMN allow_scripts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE downloads ADD COLUMN folder TEXT;
";

const STEPS: &[&[&str]] = &[
    &[BOOKMARKS_AND_HISTORY, HISTORY_REMOVED_TRIGGER],
    &[SITES_AND_DOWNLOADS],
    &[START_PAGE_AND_EXTRAS],
    &[SHIELDS_PER_SITE],
    &[FOLDERS_AND_SCRIPTS],
];

pub(crate) const LATEST: i64 = STEPS.len() as i64;

/// Brings the database to [`LATEST`], one transaction per step.
pub(crate) fn migrate(connection: &mut Connection) -> Result<()> {
    migrate_to(connection, LATEST)
}

fn migrate_to(connection: &mut Connection, target: i64) -> Result<()> {
    let found = version(connection)?;
    if found > LATEST {
        return Err(StorageError::TooNew { found, supported: LATEST });
    }
    for (step, next) in STEPS.iter().zip(1..=target) {
        if next <= found {
            continue;
        }
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for statements in *step {
            transaction.execute_batch(statements)?;
        }
        transaction.pragma_update(None, "user_version", next)?;
        transaction.commit()?;
    }
    Ok(())
}

pub(crate) fn version(connection: &Connection) -> Result<i64> {
    Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// Fails if a table is missing or damaged at its root, which a file can be even
/// though its version number is fine.
pub(crate) fn check_tables(connection: &Connection) -> Result<()> {
    // Only that they exist: a damaged search table can be rebuilt, so it is no reason
    // to give up the file. See `storage::repair`.
    for table in ["bookmarks_search", "history_search"] {
        connection.prepare(&format!("SELECT * FROM {table}"))?;
    }
    for table in [
        "bookmarks",
        "history",
        "site_settings",
        "permissions",
        "downloads",
        "shortcuts",
        "saved_pages",
        "counters",
        "user_content",
    ] {
        let mut statement = connection.prepare(&format!("SELECT * FROM {table} LIMIT 1"))?;
        statement.query([])?.next()?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A database as the first version of the format left it.
    pub(crate) fn create_version_1(path: &std::path::Path) -> Connection {
        let mut connection = Connection::open(path).unwrap();
        migrate_to(&mut connection, 1).unwrap();
        connection
    }

    #[test]
    fn migrating_twice_changes_nothing() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate(&mut connection).unwrap();
        migrate(&mut connection).unwrap();
        assert_eq!(version(&connection).unwrap(), LATEST);
        check_tables(&connection).unwrap();
    }

    #[test]
    fn choices_from_before_the_shields_are_kept() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate_to(&mut connection, 3).unwrap();
        let insert = "INSERT INTO site_settings (site, shield_exempt, desktop_mode, zoom_percent)
                      VALUES ('a.test', 1, 0, 120)";
        connection.execute_batch(insert).unwrap();
        migrate(&mut connection).unwrap();
        let found: (bool, u32, Option<i64>, bool) = connection
            .query_row(
                "SELECT shield_exempt, zoom_percent, blocking, block_scripts FROM site_settings",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(found, (true, 120, None, false));
    }

    #[test]
    fn a_failed_step_leaves_the_previous_version_intact() {
        let mut connection = Connection::open_in_memory().unwrap();
        migrate_to(&mut connection, 1).unwrap();
        // The last statement of step 2 will collide with this.
        connection.execute_batch("CREATE TABLE downloads (x)").unwrap();
        assert!(migrate(&mut connection).is_err());
        assert_eq!(version(&connection).unwrap(), 1);
        assert!(connection.prepare("SELECT * FROM site_settings").is_err());
    }
}
