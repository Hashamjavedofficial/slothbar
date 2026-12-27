//! Local persistence: a SQLite history and the settings file.

mod recorder;
mod schema;
mod settings_file;

use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, params};
use thiserror::Error;

pub use recorder::TrafficRecorder;
pub use settings_file::{load_settings, save_settings};

/// A storage failure. The text never includes a path.
#[derive(Debug, Error)]
pub enum StorageError {
    /// SQLite reported an error.
    #[error("the history database failed: {0}")]
    Database(#[from] rusqlite::Error),
    /// The database was written by a newer version, which this one must not modify.
    #[error("the history database is version {found}, but this version supports up to {supported}")]
    NewerSchema {
        /// The version found.
        found: u32,
        /// The newest version this build understands.
        supported: u32,
    },
    /// A file could not be read or written.
    #[error("could not access the file: {0}")]
    Io(#[from] std::io::Error),
    /// The settings file is not valid. It is left untouched.
    #[error("the settings file is not valid: {0}")]
    InvalidSettings(String),
    /// A value does not fit the database's integer range.
    #[error("a measurement is out of range")]
    OutOfRange,
}

/// Traffic of one source during one minute of one session.
#[derive(Clone, Debug, PartialEq)]
pub struct TrafficMinute {
    /// The run that measured it.
    pub session: slothbar_core::SessionId,
    /// Stable source identity.
    pub source: slothbar_core::SourceId,
    /// Display name when it was measured.
    pub name: String,
    /// Minutes since the Unix epoch, in UTC.
    pub minute: i64,
    /// Bytes received.
    pub received: u64,
    /// Bytes transmitted.
    pub transmitted: u64,
    /// How much of the minute was measured.
    pub observed: Duration,
    /// Highest receive rate in bytes per second.
    pub peak_received: f64,
    /// Highest transmit rate in bytes per second.
    pub peak_transmitted: f64,
}

/// The history database.
pub struct History {
    connection: Connection,
}

impl History {
    /// Opens or creates the database and applies migrations.
    ///
    /// # Errors
    ///
    /// Returns an error when it cannot be opened, or was written by a newer version.
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        Self::prepare(Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?)
    }

    /// Creates a database that disappears when dropped.
    ///
    /// # Errors
    ///
    /// Returns an error when SQLite cannot allocate it.
    pub fn in_memory() -> Result<Self, StorageError> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut connection: Connection) -> Result<Self, StorageError> {
        connection.busy_timeout(Duration::from_secs(2))?;
        // Check the version before changing anything, including the journal mode.
        schema::check(&connection)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        schema::migrate(&mut connection)?;
        Ok(Self { connection })
    }

    /// Writes whole-minute totals in one transaction.
    ///
    /// Rows are keyed by source, minute and session and replace earlier rows with the same key,
    /// so writing the same minute again does not count it twice.
    ///
    /// # Errors
    ///
    /// Returns an error and writes nothing when any row fails.
    pub fn write_minutes(&mut self, minutes: &[TrafficMinute]) -> Result<(), StorageError> {
        let integer = |value: u64| i64::try_from(value).map_err(|_| StorageError::OutOfRange);
        let transaction = self.connection.transaction()?;
        {
            let mut source = transaction.prepare_cached(
                "INSERT INTO source (key, name) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET name = excluded.name
                 RETURNING id",
            )?;
            let mut minute = transaction.prepare_cached(
                "INSERT OR REPLACE INTO traffic_minute
                 (source_id, minute, session, received, transmitted, observed_ms,
                  peak_received, peak_transmitted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for row in minutes {
                let id: i64 = source
                    .query_row(params![row.source.as_str(), row.name], |result| {
                        result.get(0)
                    })?;
                minute.execute(params![
                    id,
                    row.minute,
                    row.session.0,
                    integer(row.received)?,
                    integer(row.transmitted)?,
                    integer(u64::try_from(row.observed.as_millis()).unwrap_or(u64::MAX))?,
                    row.peak_received,
                    row.peak_transmitted,
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Bytes received and transmitted by `source` in the half-open minute range `from..to`.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn traffic_total(
        &self,
        source: &slothbar_core::SourceId,
        from: i64,
        to: i64,
    ) -> Result<(u64, u64), StorageError> {
        let (received, transmitted): (i64, i64) = self.connection.query_row(
            "SELECT coalesce(sum(received), 0), coalesce(sum(transmitted), 0)
             FROM traffic_minute JOIN source ON source.id = source_id
             WHERE source.key = ?1 AND minute >= ?2 AND minute < ?3",
            params![source.as_str(), from, to],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let unsigned = |value: i64| u64::try_from(value).map_err(|_| StorageError::OutOfRange);
        Ok((unsigned(received)?, unsigned(transmitted)?))
    }
}
