//! The one error type of this crate. Messages never contain addresses.

use std::io;

use rusqlite::ErrorCode;
use thiserror::Error;

pub type Result<T, E = StorageError> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("the database failed: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("could not access the database file: {0}")]
    Io(#[from] io::Error),
    #[error(
        "the data was saved by a newer version of the browser (format {found}, this version reads up to {supported})"
    )]
    TooNew { found: i64, supported: i64 },
    #[error("only http and https addresses can be saved")]
    InvalidUrl,
    #[error("{0}")]
    InvalidValue(&'static str),
    #[error("this bookmark or folder no longer exists")]
    NotFound,
    #[error("bookmarks can only be placed in folders")]
    NotAFolder,
    #[error("a folder cannot be moved into itself")]
    Cycle,
}

impl StorageError {
    /// Whether the file itself is broken, as opposed to a full disk or a bad call.
    pub(crate) fn is_corruption(&self) -> bool {
        matches!(
            self,
            Self::Database(error) if matches!(
                error.sqlite_error_code(),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            )
        )
    }

    /// Also counts tables that are missing or have the wrong shape. Only
    /// meaningful while opening, when no other statement can be at fault.
    pub(crate) fn is_unusable_file(&self) -> bool {
        self.is_corruption()
            || matches!(self, Self::Database(rusqlite::Error::SqlInputError { .. }))
            || matches!(
                self,
                Self::Database(error) if error.sqlite_error_code() == Some(ErrorCode::Unknown)
            )
    }
}
