//! Choices made in private tabs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::error::Result;
use crate::sites::SiteSettings;
use crate::storage::Storage;
use crate::text::key;

/// The per-site choices as private tabs see them. What is set here stays in
/// memory and is gone after [`PrivateOverlay::clear`] or with the last clone.
#[derive(Clone, Debug)]
pub struct PrivateOverlay {
    storage: Storage,
    choices: Arc<Mutex<Choices>>,
}

#[derive(Debug, Default)]
struct Choices {
    settings: HashMap<String, SiteSettings>,
    permissions: HashMap<(String, String), bool>,
}

impl PrivateOverlay {
    pub fn new(storage: Storage) -> Self {
        Self { storage, choices: Arc::default() }
    }

    /// The settings made in a private tab, or else the ones made in a normal tab.
    pub fn site_settings(&self, site: &str) -> Result<SiteSettings> {
        let site = key(site)?;
        // Looked up first, so that the lock is not held while reading the disk.
        let private = self.choices().settings.get(&site).copied();
        private.map_or_else(|| self.storage.site_settings(&site), Ok)
    }

    pub fn set_site_settings(&self, site: &str, settings: SiteSettings) -> Result<()> {
        self.choices().settings.insert(key(site)?, settings);
        Ok(())
    }

    /// The answer given in a private tab. Answers from normal tabs do not count:
    /// a site could otherwise recognise the user by what it is allowed to do.
    pub fn permission(&self, host: &str, permission: &str) -> Result<Option<bool>> {
        let wanted = (key(host)?, key(permission)?);
        Ok(self.choices().permissions.get(&wanted).copied())
    }

    pub fn set_permission(&self, host: &str, permission: &str, allowed: bool) -> Result<()> {
        self.choices().permissions.insert((key(host)?, key(permission)?), allowed);
        Ok(())
    }

    /// Forgets everything at once; to be called when the last private tab closes.
    pub fn clear(&self) {
        *self.choices() = Choices::default();
    }

    fn choices(&self) -> MutexGuard<'_, Choices> {
        self.choices.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::tests::{memory, on_disk};

    const DESKTOP: SiteSettings = SiteSettings {
        shield_exempt: false,
        blocking: None,
        https_upgrade: None,
        block_scripts: false,
        allow_scripts: false,
        allow_fingerprinting: false,
        block_notices: None,
        desktop_mode: true,
        zoom_percent: None,
    };

    #[test]
    fn private_settings_cover_the_normal_ones_until_cleared() {
        let (storage, _) = memory();
        let overlay = PrivateOverlay::new(storage.clone());
        storage.set_site_settings("a.example", DESKTOP).unwrap();
        assert_eq!(overlay.site_settings("a.example").unwrap(), DESKTOP);
        overlay.set_site_settings("A.example", SiteSettings::default()).unwrap();
        assert_eq!(overlay.clone().site_settings("a.example").unwrap(), SiteSettings::default());
        assert_eq!(storage.site_settings("a.example").unwrap(), DESKTOP);
        overlay.clear();
        assert_eq!(overlay.site_settings("a.example").unwrap(), DESKTOP);
    }

    #[test]
    fn private_tabs_start_without_permissions() {
        let (storage, _) = memory();
        let overlay = PrivateOverlay::new(storage.clone());
        storage.set_permission("a.example", "camera", true).unwrap();
        assert_eq!(overlay.permission("a.example", "camera").unwrap(), None);
        overlay.set_permission("a.example", "camera", false).unwrap();
        assert_eq!(overlay.permission("a.example", "camera").unwrap(), Some(false));
        assert_eq!(storage.permission("a.example", "camera").unwrap(), Some(true));
        overlay.clear();
        assert_eq!(overlay.permission("a.example", "camera").unwrap(), None);
    }

    #[test]
    fn nothing_private_reaches_the_disk() {
        let directory = tempfile::tempdir().unwrap();
        let storage = Storage::open(directory.path().join("browser.db")).unwrap();
        let overlay = PrivateOverlay::new(storage.clone());
        overlay.set_site_settings("zebrafish.example", DESKTOP).unwrap();
        overlay.set_permission("zebrafish.example", "quokka", true).unwrap();
        overlay.site_settings("zebrafish.example").unwrap();
        overlay.permission("zebrafish.example", "quokka").unwrap();
        // Normal use at the same time; also shows that the search would find it.
        storage.set_permission("harmless.example", "camera", true).unwrap();

        let check = || {
            assert!(on_disk(directory.path(), "harmless"));
            assert!(!on_disk(directory.path(), "zebrafish"));
            assert!(!on_disk(directory.path(), "quokka"));
        };
        let names: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        for name in ["browser.db", "browser.db-wal", "browser.db-shm"] {
            assert!(names.iter().any(|other| other == name), "{name}");
        }
        check();
        overlay.clear();
        drop((overlay, storage));
        check();
    }
}
