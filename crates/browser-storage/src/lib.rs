//! What the browser remembers on the device: bookmarks, history, per-site
//! choices and unfinished downloads.
//!
//! Everything lives in one SQLite database behind [`Storage`]. Calls block for
//! as long as the disk takes, so make them off the UI thread. Private tabs must
//! not write here; they use a [`PrivateOverlay`], which never leaves memory.

pub mod bookmarks;
pub mod downloads;
pub mod error;
pub mod history;
pub mod private;
mod schema;
pub mod sites;
pub mod storage;
pub mod suggestions;
mod text;

pub use bookmarks::{Bookmark, BookmarkEdit};
pub use downloads::DownloadRecord;
pub use error::{Result, StorageError};
pub use history::HistoryItem;
pub use private::PrivateOverlay;
pub use sites::{SitePermission, SiteSettings};
pub use storage::{Clock, Storage};
pub use suggestions::{Suggestion, SuggestionKind};
