//! Numbers that only ever grow, such as how much was blocked since the installation.

use rusqlite::{OptionalExtension, params};

use crate::error::Result;
use crate::storage::Storage;

impl Storage {
    pub fn counter(&self, name: &str) -> Result<u64> {
        self.read(|db| {
            let value: Option<i64> = db
                .query_row("SELECT value FROM counters WHERE name = ?1", [name], |row| row.get(0))
                .optional()?;
            Ok(value.and_then(|value| u64::try_from(value).ok()).unwrap_or(0))
        })
    }

    pub fn add_to_counter(&self, name: &str, amount: u64) -> Result<()> {
        // Cannot overflow in practice, and SQLite would refuse rather than wrap.
        let amount = i64::try_from(amount).unwrap_or(0);
        self.write(|db| {
            db.execute(
                "INSERT INTO counters (name, value) VALUES (?1, ?2)
                 ON CONFLICT (name) DO UPDATE SET value = value + excluded.value",
                params![name, amount],
            )?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::storage::tests::memory;

    #[test]
    fn counters_start_at_zero_and_add_up() {
        let (storage, _) = memory();
        assert_eq!(storage.counter("blocked").unwrap(), 0);
        storage.add_to_counter("blocked", 3).unwrap();
        storage.add_to_counter("blocked", 4).unwrap();
        storage.add_to_counter("other", 1).unwrap();
        assert_eq!(storage.counter("blocked").unwrap(), 7);
    }
}
