//! Local persistence: a SQLite history and the settings file.

mod disks;
mod history;
mod location;
mod maintenance;
mod query;
mod recorder;
mod recovery;
mod schema;
mod settings_file;
#[cfg(test)]
mod tests;

use thiserror::Error;

pub use disks::{DiskCondition, DiskIncident};
pub use history::{History, MetricKey, Span, SpanKind, TrafficMinute};
pub use location::{create_data_directory, data_directory};
pub use maintenance::{DeleteScope, DeletionPreview, StorageSize};
pub use query::{MetricPoint, ProgramDisk, Source, TrafficPoint, TrafficTotal};
pub use recorder::{Recorder, RecorderOptions, SessionTraffic};
pub use recovery::Recovery;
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
    /// The database was written by an older version and must be opened by the application first.
    #[error("the history database is from an older version, start SlothBar once to update it")]
    OlderSchema,
    /// The database failed its integrity check.
    #[error("the history database is damaged")]
    Damaged,
    /// There is no backup to restore.
    #[error("there is no backup")]
    NoBackup,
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
