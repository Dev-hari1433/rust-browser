//! Bookmarks and the folders they are in.

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::error::{Result, StorageError};
use crate::storage::Storage;
use crate::text::{Query, SearchableUrl, clean_title, web_url};

const MAX_TAGS: usize = 50;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bookmark {
    pub id: i64,
    /// The folder it is in; `None` at the top level.
    pub parent: Option<i64>,
    /// Order within the folder.
    pub position: i64,
    pub title: String,
    /// `None` for a folder.
    pub url: Option<String>,
    pub tags: Vec<String>,
    /// Milliseconds since 1970.
    pub created_at: i64,
}

/// The new values of everything that can be edited.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BookmarkEdit {
    pub parent: Option<i64>,
    pub title: String,
    /// `None` for a folder. A folder cannot become a bookmark or the reverse.
    pub url: Option<String>,
    pub tags: Vec<String>,
}

const COLUMNS: &str = "b.id, b.parent, b.position, b.title, b.url, b.tags, b.created_at";

impl Storage {
    /// Adds a bookmark at the end of the folder `parent` and returns its id. An
    /// empty title is replaced by the address.
    pub fn add_bookmark(
        &self,
        url: &str,
        title: &str,
        parent: Option<i64>,
        tags: &[String],
    ) -> Result<i64> {
        let edit = BookmarkEdit {
            parent,
            title: title.to_owned(),
            url: Some(url.to_owned()),
            tags: tags.to_vec(),
        };
        self.insert(Fields::new(&edit)?)
    }

    pub fn add_bookmark_folder(&self, title: &str, parent: Option<i64>) -> Result<i64> {
        let edit = BookmarkEdit { parent, title: title.to_owned(), ..Default::default() };
        self.insert(Fields::new(&edit)?)
    }

    fn insert(&self, fields: Fields) -> Result<i64> {
        let now = self.now();
        self.write(|db| {
            require_folder(db, fields.parent)?;
            db.execute(
                "INSERT INTO bookmarks (parent, position, title, url, host, path, tags, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    fields.parent,
                    end_of(db, fields.parent)?,
                    fields.title,
                    fields.url,
                    fields.searchable.host,
                    fields.searchable.path,
                    fields.tags,
                    now,
                ],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    /// Replaces the values of a bookmark or folder. Moved to another folder, it
    /// goes to the end of it.
    pub fn update_bookmark(&self, id: i64, edit: &BookmarkEdit) -> Result<()> {
        let fields = Fields::new(edit)?;
        self.erase(|db| {
            let (parent, position, is_folder) = db
                .query_row(
                    "SELECT parent, position, url IS NULL FROM bookmarks WHERE id = ?1",
                    [id],
                    |row| Ok((row.get::<_, Option<i64>>(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?
                .ok_or(StorageError::NotFound)?;
            if is_folder != fields.url.is_none() {
                return Err(StorageError::InvalidValue(
                    "a bookmark needs an address, and a folder cannot have one",
                ));
            }
            let position: i64 = if parent == fields.parent {
                position
            } else {
                require_folder(db, fields.parent)?;
                if is_folder && is_within(db, fields.parent, id)? {
                    return Err(StorageError::Cycle);
                }
                end_of(db, fields.parent)?
            };
            db.execute(
                "UPDATE bookmarks SET parent = ?2, position = ?3, title = ?4, url = ?5,
                     host = ?6, path = ?7, tags = ?8
                 WHERE id = ?1",
                params![
                    id,
                    fields.parent,
                    position,
                    fields.title,
                    fields.url,
                    fields.searchable.host,
                    fields.searchable.path,
                    fields.tags,
                ],
            )?;
            Ok(())
        })
    }

    /// Deletes a bookmark, or a folder with everything in it. It is fine if it no
    /// longer exists.
    pub fn delete_bookmark(&self, id: i64) -> Result<()> {
        self.erase(|db| {
            db.execute(
                "WITH RECURSIVE doomed (id) AS (
                     VALUES (?1)
                     UNION SELECT b.id FROM bookmarks b JOIN doomed ON b.parent = doomed.id
                 )
                 DELETE FROM bookmarks WHERE id IN (SELECT id FROM doomed)",
                [id],
            )?;
            Ok(())
        })
    }

    /// What is directly inside the folder `parent`, or at the top level.
    pub fn bookmarks(&self, parent: Option<i64>) -> Result<Vec<Bookmark>> {
        self.read(|db| {
            select(db, "FROM bookmarks b WHERE b.parent IS ?1 ORDER BY b.position, b.id", [parent])
        })
    }

    /// Bookmarks and folders with words starting with those in `text`, in their
    /// title, tags, host or path, best match first.
    pub fn search_bookmarks(&self, text: &str, limit: u32) -> Result<Vec<Bookmark>> {
        let Some(query) = Query::new(text) else { return Ok(Vec::new()) };
        self.read(|db| {
            select(
                db,
                "FROM bookmarks_search s JOIN bookmarks b ON b.id = s.rowid
                 WHERE bookmarks_search MATCH ?1 ORDER BY s.rank LIMIT ?2",
                params![query.expression, limit],
            )
        })
    }

    /// All bookmarks of this very address; there can be several.
    pub fn bookmarks_of(&self, url: &str) -> Result<Vec<Bookmark>> {
        let Ok(url) = web_url(url) else { return Ok(Vec::new()) };
        self.read(|db| {
            select(db, "FROM bookmarks b WHERE b.url = ?1 ORDER BY b.id", [url.as_str()])
        })
    }

    pub fn is_bookmarked(&self, url: &str) -> Result<bool> {
        let Ok(url) = web_url(url) else { return Ok(false) };
        self.read(|db| {
            Ok(db
                .prepare_cached("SELECT EXISTS (SELECT 1 FROM bookmarks WHERE url = ?1)")?
                .query_row([url.as_str()], |row| row.get(0))?)
        })
    }
}

/// Checked and normalised values, ready to be stored.
struct Fields {
    parent: Option<i64>,
    title: String,
    url: Option<String>,
    searchable: SearchableUrl,
    tags: String,
}

impl Fields {
    fn new(edit: &BookmarkEdit) -> Result<Self> {
        let url = edit.url.as_deref().map(web_url).transpose()?;
        let title = clean_title(&edit.title)
            .or_else(|| url.as_ref().and_then(|url| clean_title(url.as_str())))
            .ok_or(StorageError::InvalidValue("a folder needs a name"))?;
        let mut tags: Vec<String> = Vec::new();
        for tag in edit.tags.iter().filter_map(|tag| clean_title(tag)) {
            if tags.len() < MAX_TAGS && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        Ok(Self {
            parent: edit.parent,
            title,
            searchable: url.as_ref().map(SearchableUrl::new).unwrap_or_default(),
            url: url.map(String::from),
            // The search ignores the punctuation of JSON.
            tags: serde_json::Value::from(tags).to_string(),
        })
    }
}

fn select(db: &Connection, tail: &str, params: impl rusqlite::Params) -> Result<Vec<Bookmark>> {
    let mut statement = db.prepare_cached(&format!("SELECT {COLUMNS} {tail}"))?;
    let rows = statement.query_map(params, bookmark)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn bookmark(row: &Row) -> rusqlite::Result<Bookmark> {
    let tags = serde_json::from_str(row.get_ref(5)?.as_str()?)
        .map_err(|error| rusqlite::Error::FromSqlConversionFailure(5, Type::Text, error.into()))?;
    Ok(Bookmark {
        id: row.get(0)?,
        parent: row.get(1)?,
        position: row.get(2)?,
        title: row.get(3)?,
        url: row.get(4)?,
        tags,
        created_at: row.get(6)?,
    })
}

fn require_folder(db: &Connection, id: Option<i64>) -> Result<()> {
    let Some(id) = id else { return Ok(()) };
    let is_folder = db
        .query_row("SELECT url IS NULL FROM bookmarks WHERE id = ?1", [id], |row| row.get(0))
        .optional()?;
    match is_folder {
        Some(true) => Ok(()),
        Some(false) => Err(StorageError::NotAFolder),
        None => Err(StorageError::NotFound),
    }
}

fn end_of(db: &Connection, parent: Option<i64>) -> Result<i64> {
    Ok(db.query_row(
        "SELECT ifnull(max(position) + 1, 0) FROM bookmarks WHERE parent IS ?1",
        [parent],
        |row| row.get(0),
    )?)
}

/// Whether `folder` is `ancestor` or somewhere inside it.
fn is_within(db: &Connection, folder: Option<i64>, ancestor: i64) -> Result<bool> {
    Ok(db.query_row(
        "WITH RECURSIVE above (id) AS (
             VALUES (?1)
             UNION SELECT b.parent FROM bookmarks b JOIN above ON b.id = above.id
         )
         SELECT EXISTS (SELECT 1 FROM above WHERE id = ?2)",
        params![folder, ancestor],
        |row| row.get(0),
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::{START, memory, on_disk};

    fn titles(bookmarks: &[Bookmark]) -> Vec<&str> {
        bookmarks.iter().map(|bookmark| bookmark.title.as_str()).collect()
    }

    fn folder_edit(title: &str, parent: Option<i64>) -> BookmarkEdit {
        BookmarkEdit { parent, title: title.into(), ..Default::default() }
    }

    #[test]
    fn bookmarks_keep_their_order_and_folder() {
        let (storage, _) = memory();
        let folder = storage.add_bookmark_folder("Folder", None).unwrap();
        let tags = ["b".into(), " a ".into(), "b".into(), " ".into()];
        let id = storage.add_bookmark("https://u:p@z.example/", "Z", Some(folder), &tags).unwrap();
        storage.add_bookmark("https://a.example/", " ", Some(folder), &[]).unwrap();

        assert_eq!(titles(&storage.bookmarks(None).unwrap()), ["Folder"]);
        let inside = storage.bookmarks(Some(folder)).unwrap();
        assert_eq!(titles(&inside), ["Z", "https://a.example/"]);
        let expected = Bookmark {
            id,
            parent: Some(folder),
            position: 0,
            title: "Z".into(),
            url: Some("https://z.example/".into()),
            tags: vec!["b".into(), "a".into()],
            created_at: START,
        };
        assert_eq!(inside[0], expected);
    }

    #[test]
    fn an_address_can_be_looked_up() {
        let (storage, _) = memory();
        storage.add_bookmark("https://Example.com", "Example", None, &[]).unwrap();
        storage.add_bookmark("https://example.com/", "Again", None, &[]).unwrap();
        assert!(storage.is_bookmarked("https://example.com/").unwrap());
        assert_eq!(
            titles(&storage.bookmarks_of("https://example.com/").unwrap()),
            ["Example", "Again"]
        );
        assert!(!storage.is_bookmarked("https://example.com/other").unwrap());
        assert!(!storage.is_bookmarked("about:blank").unwrap());
    }

    #[test]
    fn a_bookmark_can_be_edited_and_found_by_its_new_words_only() {
        let (storage, _) = memory();
        let folder = storage.add_bookmark_folder("Folder", None).unwrap();
        storage.add_bookmark("https://x.example/", "X", Some(folder), &[]).unwrap();
        let id = storage.add_bookmark("https://old.example/", "Before", None, &[]).unwrap();
        let edit = BookmarkEdit {
            parent: Some(folder),
            title: "After".into(),
            url: Some("https://new.example/page".into()),
            tags: vec!["Reading list".into()],
        };
        storage.update_bookmark(id, &edit).unwrap();
        assert_eq!(titles(&storage.bookmarks(Some(folder)).unwrap()), ["X", "After"]);
        for (text, count) in [("before", 0), ("old", 0), ("aft", 1), ("new pag", 1), ("list", 1)] {
            assert_eq!(storage.search_bookmarks(text, 10).unwrap().len(), count, "{text}");
        }
    }

    #[test]
    fn deleting_a_folder_deletes_everything_inside() {
        let (storage, _) = memory();
        let outer = storage.add_bookmark_folder("Outer", None).unwrap();
        let inner = storage.add_bookmark_folder("Inner", Some(outer)).unwrap();
        storage.add_bookmark("https://a.example/", "Deep", Some(inner), &[]).unwrap();
        storage.add_bookmark("https://b.example/", "Other", None, &[]).unwrap();
        storage.delete_bookmark(outer).unwrap();
        storage.delete_bookmark(outer).unwrap();
        assert_eq!(titles(&storage.bookmarks(None).unwrap()), ["Other"]);
        assert!(!storage.is_bookmarked("https://a.example/").unwrap());
        assert!(storage.search_bookmarks("deep", 10).unwrap().is_empty());
    }

    #[test]
    fn very_deep_folders_can_be_deleted() {
        let (storage, _) = memory();
        let top = storage.add_bookmark_folder("Folder", None).unwrap();
        let mut parent = top;
        for _ in 0..3_000 {
            parent = storage.add_bookmark_folder("Folder", Some(parent)).unwrap();
        }
        let error = storage.update_bookmark(top, &folder_edit("Folder", Some(parent))).unwrap_err();
        assert!(matches!(error, StorageError::Cycle));
        storage.delete_bookmark(top).unwrap();
        assert!(storage.search_bookmarks("folder", 10).unwrap().is_empty());
    }

    #[test]
    fn folders_cannot_contain_themselves() {
        let (storage, _) = memory();
        let outer = storage.add_bookmark_folder("Outer", None).unwrap();
        let middle = storage.add_bookmark_folder("Middle", Some(outer)).unwrap();
        let inner = storage.add_bookmark_folder("Inner", Some(middle)).unwrap();
        for target in [outer, middle, inner] {
            let error = storage.update_bookmark(outer, &folder_edit("Outer", Some(target)));
            assert!(matches!(error, Err(StorageError::Cycle)), "{error:?}");
        }
        storage.update_bookmark(inner, &folder_edit("Inner", Some(outer))).unwrap();
        storage.update_bookmark(inner, &folder_edit("Inner", None)).unwrap();
        storage.update_bookmark(outer, &folder_edit("Outer", Some(inner))).unwrap();
        assert_eq!(titles(&storage.bookmarks(None).unwrap()), ["Inner"]);
    }

    #[test]
    fn impossible_requests_are_refused() {
        let (storage, _) = memory();
        let id = storage.add_bookmark("https://a.example/", "A", None, &[]).unwrap();
        let folder = storage.add_bookmark_folder("Folder", None).unwrap();
        let add = |url, parent| storage.add_bookmark(url, "", parent, &[]).unwrap_err();
        assert!(matches!(add("https://b.example/", Some(id)), StorageError::NotAFolder));
        assert!(matches!(add("https://b.example/", Some(99)), StorageError::NotFound));
        assert!(matches!(add("javascript:alert(1)", None), StorageError::InvalidUrl));
        assert!(matches!(
            storage.add_bookmark_folder("  ", None).unwrap_err(),
            StorageError::InvalidValue(_)
        ));
        assert!(matches!(
            storage.update_bookmark(99, &folder_edit("X", None)).unwrap_err(),
            StorageError::NotFound
        ));
        let with_url =
            BookmarkEdit { url: Some("https://c.example/".into()), ..Default::default() };
        for (id, edit) in [(folder, with_url), (id, folder_edit("X", None))] {
            let error = storage.update_bookmark(id, &edit).unwrap_err();
            assert!(matches!(error, StorageError::InvalidValue(_)));
        }
    }

    #[test]
    fn a_deleted_or_edited_bookmark_leaves_no_trace_on_disk() {
        let directory = tempfile::tempdir().unwrap();
        let storage = Storage::open(directory.path().join("browser.db")).unwrap();
        let add = |name: &str| {
            storage.add_bookmark(&format!("https://{name}.example/"), name, None, &[]).unwrap()
        };
        add("harmless");
        let (deleted, edited) = (add("zebrafish"), add("quokka"));
        assert!(on_disk(directory.path(), "zebrafish") && on_disk(directory.path(), "quokka"));
        storage.delete_bookmark(deleted).unwrap();
        let url = Some("https://new.example/".into());
        storage
            .update_bookmark(
                edited,
                &BookmarkEdit { url, title: "New".into(), ..Default::default() },
            )
            .unwrap();
        assert!(!on_disk(directory.path(), "zebrafish"));
        assert!(!on_disk(directory.path(), "quokka"));
        assert!(on_disk(directory.path(), "harmless"));
    }
}
