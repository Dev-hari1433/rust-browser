//! Choices that apply to one website.

use rusqlite::{OptionalExtension, params};

use crate::error::Result;
use crate::storage::Storage;
use crate::text::key;

/// What the user changed for a site; the default is an unchanged one. Sites are
/// identified by `browser_core::site_of`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SiteSettings {
    /// Do not block ads and trackers here.
    pub shield_exempt: bool,
    pub desktop_mode: bool,
    /// `None` for the browser's normal zoom.
    pub zoom_percent: Option<u32>,
}

/// An answer to a website asking for something, e.g. the location.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SitePermission {
    pub host: String,
    pub permission: String,
    pub allowed: bool,
}

impl Storage {
    pub fn site_settings(&self, site: &str) -> Result<SiteSettings> {
        let site = key(site)?;
        self.read(|db| {
            let settings = db
                .prepare_cached(
                    "SELECT shield_exempt, desktop_mode, zoom_percent FROM site_settings
                     WHERE site = ?1",
                )?
                .query_row([site], |row| {
                    Ok(SiteSettings {
                        shield_exempt: row.get(0)?,
                        desktop_mode: row.get(1)?,
                        zoom_percent: row.get(2)?,
                    })
                })
                .optional()?;
            Ok(settings.unwrap_or_default())
        })
    }

    /// Saves the settings of a site. Nothing is kept about a site with the
    /// default ones, as that would only record that it was visited.
    pub fn set_site_settings(&self, site: &str, settings: SiteSettings) -> Result<()> {
        let site = key(site)?;
        if settings == SiteSettings::default() {
            return self.erase(|db| {
                db.execute("DELETE FROM site_settings WHERE site = ?1", [site])?;
                Ok(())
            });
        }
        self.write(|db| {
            db.execute(
                "INSERT OR REPLACE INTO site_settings
                     (site, shield_exempt, desktop_mode, zoom_percent)
                 VALUES (?1, ?2, ?3, ?4)",
                params![site, settings.shield_exempt, settings.desktop_mode, settings.zoom_percent],
            )?;
            Ok(())
        })
    }

    /// The sites on which nothing is blocked, for the content blocker.
    pub fn exempt_sites(&self) -> Result<Vec<String>> {
        self.read(|db| {
            let mut statement =
                db.prepare("SELECT site FROM site_settings WHERE shield_exempt ORDER BY site")?;
            let rows = statement.query_map([], |row| row.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// The remembered answer, or `None` if the user has to be asked.
    pub fn permission(&self, host: &str, permission: &str) -> Result<Option<bool>> {
        let (host, permission) = (key(host)?, key(permission)?);
        self.read(|db| {
            Ok(db
                .prepare_cached(
                    "SELECT allowed FROM permissions WHERE host = ?1 AND permission = ?2",
                )?
                .query_row([host, permission], |row| row.get(0))
                .optional()?)
        })
    }

    pub fn set_permission(&self, host: &str, permission: &str, allowed: bool) -> Result<()> {
        let (host, permission) = (key(host)?, key(permission)?);
        self.write(|db| {
            db.execute(
                "INSERT OR REPLACE INTO permissions (host, permission, allowed)
                 VALUES (?1, ?2, ?3)",
                params![host, permission, allowed],
            )?;
            Ok(())
        })
    }

    pub fn permissions(&self) -> Result<Vec<SitePermission>> {
        self.read(|db| {
            let mut statement = db.prepare(
                "SELECT host, permission, allowed FROM permissions ORDER BY host, permission",
            )?;
            let rows = statement.query_map([], |row| {
                Ok(SitePermission {
                    host: row.get(0)?,
                    permission: row.get(1)?,
                    allowed: row.get(2)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// Forgets an answer, so that the site has to ask again.
    pub fn forget_permission(&self, host: &str, permission: &str) -> Result<()> {
        let (host, permission) = (key(host)?, key(permission)?);
        self.erase(|db| {
            db.execute(
                "DELETE FROM permissions WHERE host = ?1 AND permission = ?2",
                [host, permission],
            )?;
            Ok(())
        })
    }

    pub fn clear_permissions(&self) -> Result<()> {
        self.erase(|db| {
            db.execute("DELETE FROM permissions", [])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::StorageError;
    use crate::storage::tests::{memory, on_disk};

    #[test]
    fn settings_are_kept_per_site() {
        let (storage, _) = memory();
        let settings =
            SiteSettings { shield_exempt: true, desktop_mode: false, zoom_percent: Some(150) };
        storage.set_site_settings("Example.com", settings).unwrap();
        storage
            .set_site_settings("b.example", SiteSettings { desktop_mode: true, ..settings })
            .unwrap();
        let zoomed = SiteSettings { zoom_percent: Some(80), ..Default::default() };
        storage.set_site_settings("c.example", zoomed).unwrap();
        assert_eq!(storage.site_settings("example.com").unwrap(), settings);
        assert_eq!(storage.site_settings("c.example").unwrap(), zoomed);
        assert_eq!(storage.site_settings("other.example").unwrap(), SiteSettings::default());
        assert_eq!(storage.exempt_sites().unwrap(), ["b.example", "example.com"]);
    }

    #[test]
    fn a_site_back_to_the_defaults_leaves_no_trace() {
        let directory = tempfile::tempdir().unwrap();
        let storage = Storage::open(directory.path().join("browser.db")).unwrap();
        let settings = SiteSettings { desktop_mode: true, ..Default::default() };
        storage.set_site_settings("zebrafish.example", settings).unwrap();
        assert!(on_disk(directory.path(), "zebrafish"));
        storage.set_site_settings("zebrafish.example", SiteSettings::default()).unwrap();
        assert!(!on_disk(directory.path(), "zebrafish"));
    }

    #[test]
    fn permissions_are_remembered_until_forgotten() {
        let (storage, _) = memory();
        assert_eq!(storage.permission("a.example", "camera").unwrap(), None);
        storage.set_permission("a.example", "camera", true).unwrap();
        storage.set_permission("a.example", "camera", false).unwrap();
        storage.set_permission("A.example", "geolocation", true).unwrap();
        storage.set_permission("b.example", "camera", true).unwrap();
        assert_eq!(storage.permission("a.example", "camera").unwrap(), Some(false));
        let all = storage.permissions().unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(
            (all[1].host.as_str(), all[1].permission.as_str()),
            ("a.example", "geolocation")
        );
        storage.forget_permission("a.example", "camera").unwrap();
        assert_eq!(storage.permission("a.example", "camera").unwrap(), None);
        assert_eq!(storage.permission("a.example", "geolocation").unwrap(), Some(true));
        storage.clear_permissions().unwrap();
        assert!(storage.permissions().unwrap().is_empty());
    }

    #[test]
    fn unusable_names_are_refused() {
        let (storage, _) = memory();
        for name in ["", "  ", &"a".repeat(10_000)] {
            assert!(matches!(
                storage.set_permission(name, "camera", true),
                Err(StorageError::InvalidValue(_))
            ));
            assert!(storage.set_site_settings(name, SiteSettings::default()).is_err());
        }
    }
}
