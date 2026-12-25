//! Opening the database, and keeping the browser usable when that goes wrong.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, io};

use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::error::{Result, StorageError};
use crate::schema;

/// Returns the current time in milliseconds since 1970. Tests supply their own.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// A handle to the database. Clones share one connection, and calls from several
/// threads take turns.
#[derive(Clone)]
pub struct Storage {
    shared: Arc<Shared>,
}

struct Shared {
    connection: Mutex<Connection>,
    clock: Clock,
    files: Option<Files>,
    set_aside: Option<PathBuf>,
}

impl fmt::Debug for Storage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Storage").finish_non_exhaustive()
    }
}

impl Storage {
    /// Opens or creates the database at `path`.
    ///
    /// A damaged file is moved aside and replaced by an empty one, because the
    /// browser has to start regardless; see [`Storage::damaged_file`]. A file
    /// from a newer version is left alone and refused.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_clock(path, system_clock())
    }

    pub fn open_with_clock(path: impl AsRef<Path>, clock: Clock) -> Result<Self> {
        let files = Files { database: path.as_ref().to_owned() };
        if let Some(directory) = files.database.parent() {
            fs::create_dir_all(directory)?;
        }
        let (connection, set_aside) = match files.connect() {
            Err(error) if error.is_unusable_file() => {
                tracing::error!(%error, "the database is damaged, starting with an empty one");
                files.set_aside()?;
                (files.connect()?, Some(files.damaged()))
            }
            result => (result?, None),
        };
        let storage = Self::new(connection, clock, Some(files), set_aside);
        // Damage found here is handled at the next start, like any found in use.
        if let Err(error) = storage.prune_history() {
            tracing::warn!(%error, "could not remove old history");
        }
        Ok(storage)
    }

    /// A database that never touches the disk and is gone with its last handle.
    pub fn in_memory() -> Result<Self> {
        Self::in_memory_with_clock(system_clock())
    }

    pub fn in_memory_with_clock(clock: Clock) -> Result<Self> {
        let mut connection = Connection::open_in_memory()?;
        prepare(&mut connection)?;
        Ok(Self::new(connection, clock, None, None))
    }

    fn new(
        connection: Connection,
        clock: Clock,
        files: Option<Files>,
        set_aside: Option<PathBuf>,
    ) -> Self {
        let connection = Mutex::new(connection);
        Self { shared: Arc::new(Shared { connection, clock, files, set_aside }) }
    }

    /// Where the previous database went if [`Storage::open`] found it damaged,
    /// so that the user can be told that their data was lost.
    pub fn damaged_file(&self) -> Option<&Path> {
        self.shared.set_aside.as_deref()
    }

    pub(crate) fn now(&self) -> i64 {
        (self.shared.clock)()
    }

    pub(crate) fn read<T>(&self, action: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let connection = self.lock();
        self.noting_damage(action(&connection))
    }

    /// Runs `action` completely or, if it fails, not at all.
    pub(crate) fn write<T>(&self, action: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut connection = self.lock();
        self.noting_damage(in_transaction(&mut connection, action))
    }

    /// Like [`Storage::write`] for something the user wants gone: afterwards no
    /// file contains it any more, including the log and a damaged old database.
    pub(crate) fn erase<T>(&self, action: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut connection = self.lock();
        let result = in_transaction(&mut connection, action).and_then(|value| {
            // Overwritten pages reach the database file, and the log is emptied.
            connection.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
            if let Some(files) = &self.shared.files {
                files.delete_damaged()?;
            }
            Ok(value)
        });
        self.noting_damage(result)
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        // After a panic elsewhere, the transaction was rolled back and all is well.
        self.shared.connection.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Checking the whole file on every start would delay it, so damage deep
    /// inside only shows up in use. Then the next start checks and repairs.
    fn noting_damage<T>(&self, result: Result<T>) -> Result<T> {
        if let (Err(error), Some(files)) = (&result, &self.shared.files)
            && error.is_corruption()
        {
            tracing::error!(%error, "the database is damaged, it will be checked at the next start");
            if let Err(error) = fs::write(files.suspect(), []) {
                tracing::warn!(%error, "could not request a check of the database");
            }
        }
        result
    }
}

fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |time| i64::try_from(time.as_millis()).unwrap_or(i64::MAX))
    })
}

fn in_transaction<T>(
    connection: &mut Connection,
    action: impl FnOnce(&Transaction) -> Result<T>,
) -> Result<T> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let value = action(&transaction)?;
    transaction.commit()?;
    Ok(value)
}

fn prepare(connection: &mut Connection) -> Result<()> {
    connection.busy_timeout(BUSY_TIMEOUT)?;
    // Before the first write, so that a newer database is not modified.
    let found = schema::version(connection)?;
    if found > schema::LATEST {
        return Err(StorageError::TooNew { found, supported: schema::LATEST });
    }
    // Large sorts would otherwise go through temporary files, even for the
    // database in memory.
    connection.pragma_update(None, "temp_store", "MEMORY")?;
    connection.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    connection.pragma_update(None, "synchronous", "NORMAL")?;
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.pragma_update_and_check(None, "secure_delete", true, |_| Ok(()))?;
    schema::migrate(connection)?;
    schema::check_tables(connection)
}

/// The database and the files next to it.
struct Files {
    database: PathBuf,
}

impl Files {
    fn sibling(&self, suffix: &str) -> PathBuf {
        let mut name = OsString::from(&self.database);
        name.push(suffix);
        name.into()
    }

    fn damaged(&self) -> PathBuf {
        self.sibling(".damaged")
    }

    /// Exists if the database reported damage while in use.
    fn suspect(&self) -> PathBuf {
        self.sibling(".suspect")
    }

    fn connect(&self) -> Result<Connection> {
        let mut connection = Connection::open(&self.database)?;
        prepare(&mut connection)?;
        if self.suspect().try_exists()? {
            repair(&connection)?;
            remove_if_present(&self.suspect())?;
        }
        Ok(connection)
    }

    /// Keeps only the most recent damaged database, so that they cannot pile up.
    fn set_aside(&self) -> Result<()> {
        self.delete_damaged()?;
        fs::rename(&self.database, self.damaged())?;
        // Holds the latest changes; useful only together with the database.
        match fs::rename(self.sibling("-wal"), self.sibling(".damaged-wal")) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        remove_if_present(&self.sibling("-shm"))?;
        remove_if_present(&self.suspect())
    }

    fn delete_damaged(&self) -> Result<()> {
        remove_if_present(&self.damaged())?;
        remove_if_present(&self.sibling(".damaged-wal"))
    }
}

/// The search tables can be rebuilt from the others; anything else is final.
fn repair(connection: &Connection) -> Result<()> {
    connection.execute_batch(
        "INSERT INTO bookmarks_search (bookmarks_search) VALUES ('rebuild');
         INSERT INTO history_search (history_search) VALUES ('rebuild');",
    )?;
    let verdict: String = connection.query_row("PRAGMA quick_check(1)", [], |row| row.get(0))?;
    if verdict == "ok" {
        return Ok(());
    }
    let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CORRUPT);
    Err(rusqlite::Error::SqliteFailure(code, None).into())
}

fn remove_if_present(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::thread;

    use super::*;
    use crate::schema::tests::create_version_1;

    pub(crate) const DAY: i64 = 24 * 60 * 60 * 1000;
    pub(crate) const START: i64 = 1_800_000_000_000;

    /// A clock that stands still until told otherwise.
    #[derive(Clone)]
    pub(crate) struct TestClock(Arc<AtomicI64>);

    impl TestClock {
        pub fn new() -> Self {
            Self(Arc::new(AtomicI64::new(START)))
        }

        pub fn advance(&self, millis: i64) {
            self.0.fetch_add(millis, Ordering::Relaxed);
        }

        pub fn clock(&self) -> Clock {
            let time = self.0.clone();
            Arc::new(move || time.load(Ordering::Relaxed))
        }
    }

    pub(crate) fn memory() -> (Storage, TestClock) {
        let clock = TestClock::new();
        (Storage::in_memory_with_clock(clock.clock()).unwrap(), clock)
    }

    /// Whether any file in `directory` contains `text`, ignoring ASCII case.
    pub(crate) fn on_disk(directory: &Path, text: &str) -> bool {
        let text = text.to_ascii_lowercase();
        fs::read_dir(directory).unwrap().any(|entry| {
            let bytes = fs::read(entry.unwrap().path()).unwrap().to_ascii_lowercase();
            bytes.windows(text.len()).any(|window| window == text.as_bytes())
        })
    }

    #[test]
    fn handles_can_be_shared_between_threads() {
        fn check<T: Clone + Send + Sync + 'static>() {}
        check::<Storage>();
    }

    #[test]
    fn data_survives_a_restart() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("new/folder/browser.db");
        let storage = Storage::open(&path).unwrap();
        storage.add_bookmark("https://example.com/", "Example", None, &[]).unwrap();
        drop(storage);
        let storage = Storage::open(&path).unwrap();
        assert!(storage.is_bookmarked("https://example.com/").unwrap());
        assert_eq!(storage.damaged_file(), None);
    }

    #[test]
    fn the_connection_is_configured_for_durability_and_privacy() {
        let directory = tempfile::tempdir().unwrap();
        let storage = Storage::open(directory.path().join("browser.db")).unwrap();
        let pragma = |name: &str| {
            storage
                .read(|db| {
                    Ok(db.pragma_query_value(None, name, |row| {
                        Ok(match row.get_ref(0)? {
                            rusqlite::types::ValueRef::Integer(number) => number.to_string(),
                            other => other.as_str()?.to_owned(),
                        })
                    })?)
                })
                .unwrap()
        };
        let expected = [
            ("journal_mode", "wal"),
            ("synchronous", "1"),
            ("foreign_keys", "1"),
            ("secure_delete", "1"),
            ("temp_store", "2"),
            ("busy_timeout", "5000"),
        ];
        for (name, value) in expected {
            assert_eq!(pragma(name), value, "{name}");
        }
    }

    #[test]
    fn a_version_1_database_is_upgraded_with_its_data() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("browser.db");
        create_version_1(&path)
            .execute_batch(&format!(
                "INSERT INTO bookmarks (position, title, url, host, path, tags, created_at)
                 VALUES (0, 'Old mark', 'https://a.example/', 'a.example', '/', '[\"t\"]', 1);
                 INSERT INTO history (url, host, path, title, visits, last_visit, score)
                 VALUES ('https://b.example/', 'b.example', '/', 'Old page', 3, {START}, {START});",
            ))
            .unwrap();

        let storage = Storage::open_with_clock(&path, TestClock::new().clock()).unwrap();
        assert_eq!(storage.damaged_file(), None);
        assert_eq!(storage.search_bookmarks("mark", 10).unwrap()[0].tags, ["t"]);
        assert_eq!(storage.history("page", 10, 0).unwrap()[0].visits, 3);
        storage.set_permission("a.example", "camera", true).unwrap();
        assert!(storage.downloads().unwrap().is_empty());
        assert_eq!(storage.read(schema::version).unwrap(), schema::LATEST);
    }

    #[test]
    fn a_database_from_the_future_is_refused_and_left_alone() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("browser.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch("CREATE TABLE history (other); PRAGMA user_version = 99;")
            .unwrap();
        let before = fs::read(&path).unwrap();
        let error = Storage::open(&path).unwrap_err();
        assert!(matches!(error, StorageError::TooNew { found: 99, supported: schema::LATEST }));
        assert!(error.to_string().contains("newer version"));
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_damaged_file_is_replaced_and_reported() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("browser.db");
        for content in ["not a database, but long enough to look at".repeat(99), "short".into()] {
            fs::write(&path, &content).unwrap();
            let storage = Storage::open(&path).unwrap();
            let aside = storage.damaged_file().unwrap();
            assert_eq!(fs::read_to_string(aside).unwrap(), content);
            storage.record_visit("https://example.com/", None).unwrap();
            drop(storage);
            assert_eq!(Storage::open(&path).unwrap().damaged_file(), None);
            fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn a_database_with_the_wrong_tables_is_replaced() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("browser.db");
        for version in 0..=schema::LATEST {
            Connection::open(&path)
                .unwrap()
                .execute_batch(&format!(
                    "CREATE TABLE history (other); PRAGMA user_version = {version};"
                ))
                .unwrap();
            assert!(Storage::open(&path).unwrap().damaged_file().is_some(), "{version}");
            fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn damage_found_in_use_is_dealt_with_at_the_next_start() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("browser.db");
        let storage = Storage::open(&path).unwrap();
        for page in 0..2_000 {
            storage.record_visit(&format!("https://example.com/{page}"), Some("Title")).unwrap();
        }
        drop(storage);
        // Everything but the pages needed for opening.
        let mut bytes = fs::read(&path).unwrap();
        let tail = bytes.len() / 4;
        bytes[tail..].fill(0xa5);
        fs::write(&path, &bytes).unwrap();

        let storage = Storage::open(&path).unwrap();
        assert_eq!(storage.damaged_file(), None, "opening does not read everything");
        assert!(storage.history("", 5_000, 0).is_err());
        drop(storage);
        let storage = Storage::open(&path).unwrap();
        assert!(storage.damaged_file().is_some());
        assert!(storage.history("", 5_000, 0).unwrap().is_empty());
    }

    #[test]
    fn a_damaged_search_index_is_rebuilt_without_losing_data() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("browser.db");
        let storage = Storage::open(&path).unwrap();
        storage.add_bookmark("https://example.com/", "Precious", None, &[]).unwrap();
        storage
            .write(|db| {
                Ok(db.execute(
                    "UPDATE bookmarks_search_data SET block = x'00ff' WHERE id > 10",
                    [],
                )?)
            })
            .unwrap();
        drop(storage);
        let storage = Storage::open(&path).unwrap();
        assert!(storage.search_bookmarks("precious", 10).is_err());
        drop(storage);
        let storage = Storage::open(&path).unwrap();
        assert_eq!(storage.damaged_file(), None);
        assert_eq!(storage.search_bookmarks("precious", 10).unwrap().len(), 1);
    }

    #[test]
    fn clearing_the_history_also_deletes_a_damaged_old_database() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("browser.db");
        fs::write(&path, "https://secret.example/ ".repeat(99)).unwrap();
        let storage = Storage::open(&path).unwrap();
        assert!(on_disk(directory.path(), "secret.example"));
        storage.clear_browsing_data().unwrap();
        assert!(!on_disk(directory.path(), "secret.example"));
    }

    #[test]
    fn several_threads_can_read_and_write_at_once() {
        let directory = tempfile::tempdir().unwrap();
        let storage = Storage::open(directory.path().join("browser.db")).unwrap();
        thread::scope(|scope| {
            for thread in 0..8 {
                let storage = storage.clone();
                scope.spawn(move || {
                    for page in 0..50 {
                        let url = format!("https://example.com/{thread}/{page}");
                        storage.record_visit(&url, Some("Page")).unwrap();
                        storage.record_visit("https://shared.example/", None).unwrap();
                        storage.add_bookmark(&url, "Mark", None, &[]).unwrap();
                        storage.suggestions("exa", 5).unwrap();
                    }
                });
            }
        });
        assert_eq!(storage.history("", 1_000, 0).unwrap().len(), 401);
        assert_eq!(storage.history("shared", 1, 0).unwrap()[0].visits, 400);
        let bookmarks = storage.bookmarks(None).unwrap();
        assert!(bookmarks.iter().map(|bookmark| bookmark.position).eq(0..400));
    }

    #[test]
    fn two_connections_to_one_file_wait_for_each_other() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("browser.db");
        let handles = [Storage::open(&path).unwrap(), Storage::open(&path).unwrap()];
        thread::scope(|scope| {
            for storage in &handles {
                scope.spawn(move || {
                    for _ in 0..100 {
                        storage.record_visit("https://example.com/", None).unwrap();
                    }
                });
            }
        });
        assert_eq!(handles[0].history("", 10, 0).unwrap()[0].visits, 200);
    }

    #[test]
    fn a_panic_during_a_call_does_not_break_later_ones() {
        let (storage, _) = memory();
        let other = storage.clone();
        let result = thread::spawn(move || {
            other.write(|db| -> Result<()> {
                db.execute("INSERT INTO permissions VALUES ('a', 'b', 1)", [])?;
                panic!("on purpose")
            })
        })
        .join();
        assert!(result.is_err());
        assert!(storage.permissions().unwrap().is_empty());
        storage.set_permission("a", "b", true).unwrap();
    }
}
