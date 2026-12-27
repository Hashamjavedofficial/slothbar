use rusqlite::Connection;

use crate::StorageError;

/// Each entry upgrades the database by one version. Never edit a released entry: add another.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE source (
        id INTEGER PRIMARY KEY,
        key TEXT NOT NULL UNIQUE,
        name TEXT NOT NULL
    ) STRICT;
    CREATE TABLE traffic_minute (
        source_id INTEGER NOT NULL REFERENCES source (id),
        minute INTEGER NOT NULL,
        session INTEGER NOT NULL,
        received INTEGER NOT NULL CHECK (received >= 0),
        transmitted INTEGER NOT NULL CHECK (transmitted >= 0),
        observed_ms INTEGER NOT NULL CHECK (observed_ms >= 0),
        peak_received REAL NOT NULL,
        peak_transmitted REAL NOT NULL,
        PRIMARY KEY (source_id, minute, session)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX traffic_minute_by_time ON traffic_minute (minute);
"];

fn version(connection: &Connection) -> Result<u32, StorageError> {
    Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

fn supported() -> u32 {
    u32::try_from(MIGRATIONS.len()).unwrap_or(u32::MAX)
}

/// Refuses a database from a newer version.
pub(crate) fn check(connection: &Connection) -> Result<(), StorageError> {
    let found = version(connection)?;
    if found > supported() {
        return Err(StorageError::NewerSchema {
            found,
            supported: supported(),
        });
    }
    Ok(())
}

/// Applies each missing migration in its own transaction.
pub(crate) fn migrate(connection: &mut Connection) -> Result<(), StorageError> {
    let current = version(connection)?;
    for (target, sql) in (1_u32..).zip(MIGRATIONS) {
        if target > current {
            let transaction = connection.transaction()?;
            transaction.execute_batch(sql)?;
            transaction.pragma_update(None, "user_version", target)?;
            transaction.commit()?;
        }
    }
    Ok(())
}
