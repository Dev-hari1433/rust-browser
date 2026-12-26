//! What is needed to list downloads and to resume them after a restart.

use rusqlite::params;

use crate::error::Result;
use crate::storage::Storage;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DownloadRecord {
    /// Chosen by the caller.
    pub id: i64,
    pub url: String,
    pub file_name: String,
    pub mime: Option<String>,
    /// The size in bytes, if the server told.
    pub total: Option<u64>,
    pub received: u64,
    pub state: String,
    /// What the network code needs to tell whether the file changed meanwhile.
    pub validator: Option<String>,
    /// Where the bytes received so far are.
    pub part_path: String,
    /// Where the finished file was put for other apps.
    pub public_uri: Option<String>,
    /// Android's address of the folder that the user chose for this one.
    pub folder: Option<String>,
    /// Milliseconds since 1970.
    pub created_at: i64,
}

impl Storage {
    /// Adds the record or replaces the one with the same id.
    pub fn save_download(&self, record: &DownloadRecord) -> Result<()> {
        self.write(|db| {
            db.prepare_cached(
                "INSERT OR REPLACE INTO downloads (id, url, file_name, mime, total, received,
                     state, validator, part_path, public_uri, created_at, folder)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?
            .execute(params![
                record.id,
                record.url,
                record.file_name,
                record.mime,
                record.total.map(to_signed),
                to_signed(record.received),
                record.state,
                record.validator,
                record.part_path,
                record.public_uri,
                record.created_at,
                record.folder,
            ])?;
            Ok(())
        })
    }

    /// All downloads, newest first.
    pub fn downloads(&self) -> Result<Vec<DownloadRecord>> {
        self.read(|db| {
            let mut statement = db.prepare(
                "SELECT id, url, file_name, mime, total, received, state, validator, part_path,
                     public_uri, created_at, folder
                 FROM downloads ORDER BY created_at DESC, id DESC",
            )?;
            let rows = statement.query_map([], |row| {
                Ok(DownloadRecord {
                    id: row.get(0)?,
                    url: row.get(1)?,
                    file_name: row.get(2)?,
                    mime: row.get(3)?,
                    total: row.get::<_, Option<i64>>(4)?.map(to_unsigned),
                    received: to_unsigned(row.get(5)?),
                    state: row.get(6)?,
                    validator: row.get(7)?,
                    part_path: row.get(8)?,
                    public_uri: row.get(9)?,
                    created_at: row.get(10)?,
                    folder: row.get(11)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn delete_download(&self, id: i64) -> Result<()> {
        self.erase(|db| {
            db.execute("DELETE FROM downloads WHERE id = ?1", [id])?;
            Ok(())
        })
    }
}

/// SQLite has no unsigned numbers. A server can claim any size, but there are no
/// files above the limit.
fn to_signed(bytes: u64) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

fn to_unsigned(bytes: i64) -> u64 {
    u64::try_from(bytes).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::memory;

    fn record(id: i64) -> DownloadRecord {
        DownloadRecord {
            id,
            url: format!("https://example.com/{id}"),
            file_name: "file.zip".into(),
            mime: None,
            total: None,
            received: 0,
            state: "running".into(),
            validator: None,
            part_path: "/data/file.part".into(),
            public_uri: None,
            folder: None,
            created_at: id * 10,
        }
    }

    #[test]
    fn downloads_can_be_saved_updated_listed_and_deleted() {
        let (storage, _) = memory();
        storage.save_download(&record(1)).unwrap();
        storage.save_download(&record(2)).unwrap();
        let updated = DownloadRecord {
            mime: Some("application/zip".into()),
            total: Some(5_000_000_000),
            received: 4_999_999_999,
            state: "paused".into(),
            validator: Some(r#"{"etag":"\"x\""}"#.into()),
            public_uri: Some("content://downloads/1".into()),
            folder: Some("content://tree/music".into()),
            ..record(1)
        };
        storage.save_download(&updated).unwrap();
        assert_eq!(storage.downloads().unwrap(), [record(2), updated]);
        storage.delete_download(2).unwrap();
        storage.delete_download(2).unwrap();
        assert_eq!(storage.downloads().unwrap().len(), 1);
    }

    #[test]
    fn absurd_sizes_are_capped() {
        let (storage, _) = memory();
        storage.save_download(&DownloadRecord { total: Some(u64::MAX), ..record(1) }).unwrap();
        assert_eq!(storage.downloads().unwrap()[0].total, Some(i64::MAX as u64));
    }
}
