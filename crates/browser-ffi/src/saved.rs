//! Pages kept for reading offline: a file for each, and a list in the database.

use std::path::PathBuf;
use std::{fs, io};

use browser_core::write_atomically;
use browser_storage::{SavedPage, Storage};

use crate::types::BrowserError;

pub(crate) struct SavedPages {
    directory: PathBuf,
    storage: Storage,
}

impl SavedPages {
    pub fn new(directory: PathBuf, storage: Storage) -> Self {
        Self { directory, storage }
    }

    pub fn add(&self, url: &str, title: &str, html: &str) -> Result<(), BrowserError> {
        // The next number, which is free unless a file was left behind.
        let latest = self.storage.saved_pages()?.iter().map(|page| page.id).max().unwrap_or(0);
        let name = (latest + 1..)
            .map(|number| format!("{number}.html"))
            .find(|name| !self.directory.join(name).exists())
            .ok_or_else(|| BrowserError::Storage("no name left".to_owned()))?;
        let path = self.directory.join(&name);
        write_atomically(&path, html.as_bytes()).map_err(storage_error)?;
        let size = html.len() as u64;
        if let Err(error) = self.storage.add_saved_page(url, title, &name, size) {
            let _ = fs::remove_file(path);
            return Err(error.into());
        }
        Ok(())
    }

    pub fn open(&self, id: i64) -> Result<(SavedPage, String), BrowserError> {
        let page = self
            .storage
            .saved_page(id)?
            .ok_or_else(|| BrowserError::Invalid("This page is no longer saved.".to_owned()))?;
        let html = fs::read_to_string(self.directory.join(&page.file)).map_err(storage_error)?;
        Ok((page, html))
    }

    pub fn remove(&self, id: i64) -> Result<(), BrowserError> {
        if let Some(page) = self.storage.saved_page(id)? {
            match fs::remove_file(self.directory.join(page.file)) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(storage_error(error));
                }
                _ => {}
            }
        }
        Ok(self.storage.remove_saved_page(id)?)
    }

    pub fn clear(&self) -> Result<(), BrowserError> {
        match fs::remove_dir_all(&self.directory) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(storage_error(error));
            }
            _ => {}
        }
        Ok(self.storage.clear_saved_pages()?)
    }
}

fn storage_error(error: io::Error) -> BrowserError {
    BrowserError::Storage(error.to_string())
}

#[cfg(test)]
#[expect(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn files_and_records_come_and_go_together() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("saved");
        let storage = Storage::in_memory().unwrap();
        let saved = SavedPages::new(path.clone(), storage.clone());
        let files = || fs::read_dir(&path).map_or(0, Iterator::count);
        saved.add("https://a.example/", "A", "<p>a").unwrap();
        saved.add("https://b.example/", "B", "<p>bé").unwrap();
        assert!(saved.add("about:blank", "no", "x").is_err());
        assert_eq!(files(), 2);
        let first = storage.saved_pages().unwrap().iter().map(|page| page.id).min().unwrap();
        let (page, html) = saved.open(first).unwrap();
        assert_eq!((page.title.as_str(), page.size, html.as_str()), ("A", 4, "<p>a"));
        saved.remove(first).unwrap();
        assert!(saved.open(first).is_err());
        assert_eq!(files(), 1);
        saved.clear().unwrap();
        saved.clear().unwrap();
        assert!(storage.saved_pages().unwrap().is_empty());
        assert_eq!(files(), 0);
        saved.add("https://c.example/", "C", "c").unwrap();
    }
}
