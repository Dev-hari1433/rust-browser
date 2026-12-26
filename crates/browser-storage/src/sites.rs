//! Choices that apply to one website.

use rusqlite::{OptionalExtension, Row, params};

use crate::error::Result;
use crate::storage::Storage;
use crate::text::key;

/// How much is blocked on a site. The numbers are what the database holds and must never
/// change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SiteBlocking {
    Off = 0,
    Standard = 1,
    Aggressive = 2,
}

impl SiteBlocking {
    fn from_number(number: i64) -> Option<Self> {
        [Self::Off, Self::Standard, Self::Aggressive].into_iter().find(|it| *it as i64 == number)
    }
}

/// What the user changed for a site; the default is an unchanged one. Sites are
/// identified by `browser_core::site_of`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SiteSettings {
    /// The shield is down: nothing of what follows is blocked here.
    pub shield_exempt: bool,
    /// `None` here and below for what applies to all sites.
    pub blocking: Option<SiteBlocking>,
    pub https_upgrade: Option<bool>,
    pub block_scripts: bool,
    /// The reverse, for when scripts are blocked everywhere else.
    pub allow_scripts: bool,
    /// Give exact answers about this device, as some games need them.
    pub allow_fingerprinting: bool,
    pub block_notices: Option<bool>,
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
                    "SELECT shield_exempt, desktop_mode, zoom_percent, blocking, https_upgrade,
                         block_scripts, allow_fingerprinting, block_notices, allow_scripts
                     FROM site_settings WHERE site = ?1",
                )?
                .query_row([site], settings_in)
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
                     (site, shield_exempt, desktop_mode, zoom_percent, blocking, https_upgrade,
                      block_scripts, allow_fingerprinting, block_notices, allow_scripts)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    site,
                    settings.shield_exempt,
                    settings.desktop_mode,
                    settings.zoom_percent,
                    settings.blocking.map(|blocking| blocking as i64),
                    settings.https_upgrade,
                    settings.block_scripts,
                    settings.allow_fingerprinting,
                    settings.block_notices,
                    settings.allow_scripts,
                ],
            )?;
            Ok(())
        })
    }

    /// All sites with choices, for the content blocker.
    pub fn changed_sites(&self) -> Result<Vec<(String, SiteSettings)>> {
        self.read(|db| {
            let mut statement = db.prepare(
                "SELECT shield_exempt, desktop_mode, zoom_percent, blocking, https_upgrade,
                     block_scripts, allow_fingerprinting, block_notices, allow_scripts, site
                 FROM site_settings ORDER BY site",
            )?;
            let rows = statement.query_map([], |row| Ok((row.get(9)?, settings_in(row)?)))?;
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

/// Reads the columns in the order in which both queries name them.
fn settings_in(row: &Row<'_>) -> rusqlite::Result<SiteSettings> {
    Ok(SiteSettings {
        shield_exempt: row.get(0)?,
        desktop_mode: row.get(1)?,
        zoom_percent: row.get(2)?,
        blocking: row.get::<_, Option<i64>>(3)?.and_then(SiteBlocking::from_number),
        https_upgrade: row.get(4)?,
        block_scripts: row.get(5)?,
        allow_fingerprinting: row.get(6)?,
        block_notices: row.get(7)?,
        allow_scripts: row.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::StorageError;
    use crate::storage::tests::{memory, on_disk};

    #[test]
    fn settings_are_kept_per_site() {
        let (storage, _) = memory();
        let settings = SiteSettings {
            shield_exempt: true,
            zoom_percent: Some(150),
            blocking: Some(SiteBlocking::Aggressive),
            https_upgrade: Some(false),
            block_scripts: true,
            allow_scripts: true,
            allow_fingerprinting: true,
            block_notices: Some(true),
            ..Default::default()
        };
        storage.set_site_settings("Example.com", settings).unwrap();
        storage
            .set_site_settings("b.example", SiteSettings { desktop_mode: true, ..settings })
            .unwrap();
        let zoomed = SiteSettings { zoom_percent: Some(80), ..Default::default() };
        storage.set_site_settings("c.example", zoomed).unwrap();
        assert_eq!(storage.site_settings("example.com").unwrap(), settings);
        assert_eq!(storage.site_settings("c.example").unwrap(), zoomed);
        assert_eq!(storage.site_settings("other.example").unwrap(), SiteSettings::default());
        let sites = storage.changed_sites().unwrap();
        let names: Vec<_> = sites.iter().map(|(site, _)| site.as_str()).collect();
        assert_eq!(names, ["b.example", "c.example", "example.com"]);
        assert_eq!((sites[1].1, sites[2].1), (zoomed, settings));
        for blocking in [SiteBlocking::Off, SiteBlocking::Standard] {
            let settings = SiteSettings { blocking: Some(blocking), ..settings };
            storage.set_site_settings("c.example", settings).unwrap();
            assert_eq!(storage.site_settings("c.example").unwrap(), settings);
        }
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
