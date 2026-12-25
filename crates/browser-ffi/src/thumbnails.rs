//! Pictures of the tabs. Those of normal tabs are also on disk, for the next launch.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use browser_core::{Tab, TabId, Url};

pub(crate) struct Thumbnails {
    directory: PathBuf,
    pictures: Mutex<HashMap<TabId, Arc<[u8]>>>,
}

impl Thumbnails {
    pub fn new(directory: PathBuf) -> Self {
        Self { directory, pictures: Mutex::default() }
    }

    pub fn get(&self, tab: TabId) -> Option<Vec<u8>> {
        self.pictures().get(&tab).map(|jpeg| jpeg.to_vec())
    }

    pub fn put(&self, tab: &Tab, jpeg: Vec<u8>) {
        if let (Some(url), false) = (tab.url(), tab.is_private()) {
            let written =
                fs::create_dir_all(&self.directory).and_then(|()| fs::write(self.file(url), &jpeg));
            if let Err(error) = written {
                tracing::warn!(%error, "could not store a thumbnail");
            }
        }
        self.pictures().insert(tab.id(), jpeg.into());
    }

    /// Looks for the picture of a tab from the last launch.
    pub fn restore(&self, tab: TabId, url: &Url) -> bool {
        let found = fs::read(self.file(url)).ok();
        let found = found.map(|jpeg| self.pictures().insert(tab, jpeg.into()));
        found.is_some()
    }

    /// Deletes the pictures of all other tabs.
    pub fn keep_only(&self, tabs: &[Tab]) {
        self.pictures().retain(|id, _| tabs.iter().any(|tab| tab.id() == *id));
        let wanted: HashSet<PathBuf> = tabs
            .iter()
            .filter(|tab| !tab.is_private())
            .filter_map(|tab| Some(self.file(tab.url()?)))
            .collect();
        if let Err(error) = self.delete_files_except(&wanted)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "could not delete old thumbnails");
        }
    }

    fn delete_files_except(&self, wanted: &HashSet<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(&self.directory)? {
            let path = entry?.path();
            if !wanted.contains(&path) {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    /// Named after the address, because tabs get new ids at every launch.
    fn file(&self, url: &Url) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        url.as_str().hash(&mut hasher);
        self.directory.join(format!("{:016x}.jpg", hasher.finish()))
    }

    fn pictures(&self) -> MutexGuard<'_, HashMap<TabId, Arc<[u8]>>> {
        self.pictures.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
