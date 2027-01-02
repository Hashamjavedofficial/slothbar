use rusqlite::Connection;

use crate::StorageError;

/// Each entry upgrades the database by one version. Never edit a released entry: add another.
const MIGRATIONS: &[&str] = &[
    "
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
",
    // Every query names its sources, so the primary key serves it and the index only cost space.
    "
    DROP INDEX traffic_minute_by_time;
    ALTER TABLE source ADD COLUMN kind TEXT NOT NULL DEFAULT 'unknown';
    CREATE TABLE traffic_hour (
        source_id INTEGER NOT NULL REFERENCES source (id),
        hour INTEGER NOT NULL,
        received INTEGER NOT NULL CHECK (received >= 0),
        transmitted INTEGER NOT NULL CHECK (transmitted >= 0),
        observed_ms INTEGER NOT NULL CHECK (observed_ms >= 0),
        peak_received REAL NOT NULL,
        peak_transmitted REAL NOT NULL,
        PRIMARY KEY (source_id, hour)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE traffic_day (
        source_id INTEGER NOT NULL REFERENCES source (id),
        day INTEGER NOT NULL,
        received INTEGER NOT NULL CHECK (received >= 0),
        transmitted INTEGER NOT NULL CHECK (transmitted >= 0),
        observed_ms INTEGER NOT NULL CHECK (observed_ms >= 0),
        peak_received REAL NOT NULL,
        peak_transmitted REAL NOT NULL,
        PRIMARY KEY (source_id, day)
    ) STRICT, WITHOUT ROWID;

    -- `area` is the value multiplied by the milliseconds it was observed for, so averages stay
    -- weighted by time when rows are added up.
    CREATE TABLE metric_minute (
        metric TEXT NOT NULL,
        minute INTEGER NOT NULL,
        session INTEGER NOT NULL,
        area REAL NOT NULL,
        observed_ms INTEGER NOT NULL CHECK (observed_ms > 0),
        low REAL NOT NULL,
        high REAL NOT NULL,
        PRIMARY KEY (metric, minute, session)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE metric_hour (
        metric TEXT NOT NULL,
        hour INTEGER NOT NULL,
        area REAL NOT NULL,
        observed_ms INTEGER NOT NULL CHECK (observed_ms > 0),
        low REAL NOT NULL,
        high REAL NOT NULL,
        PRIMARY KEY (metric, hour)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE metric_day (
        metric TEXT NOT NULL,
        day INTEGER NOT NULL,
        area REAL NOT NULL,
        observed_ms INTEGER NOT NULL CHECK (observed_ms > 0),
        low REAL NOT NULL,
        high REAL NOT NULL,
        PRIMARY KEY (metric, day)
    ) STRICT, WITHOUT ROWID;

    -- When something was measured, or when the computer was off.
    CREATE TABLE span (
        kind INTEGER NOT NULL,
        start_ms INTEGER NOT NULL,
        end_ms INTEGER NOT NULL CHECK (end_ms > start_ms),
        PRIMARY KEY (kind, start_ms)
    ) STRICT, WITHOUT ROWID;

    -- `start` is the system's own stamp, which on Linux begins again with every restart of the
    -- computer. `started_at` is the time of day in seconds, or 0 if it is unknown.
    CREATE TABLE process (
        id INTEGER PRIMARY KEY,
        pid INTEGER NOT NULL,
        start INTEGER NOT NULL,
        started_at INTEGER NOT NULL,
        name TEXT NOT NULL,
        parent_pid INTEGER,
        UNIQUE (pid, start, started_at, name)
    ) STRICT;
    CREATE TABLE process_minute (
        minute INTEGER NOT NULL,
        session INTEGER NOT NULL,
        process_id INTEGER NOT NULL REFERENCES process (id),
        cpu REAL,
        memory INTEGER NOT NULL CHECK (memory >= 0),
        private_memory INTEGER,
        disk_read REAL,
        disk_write REAL,
        gpu REAL,
        gpu_memory INTEGER,
        received REAL,
        transmitted REAL,
        PRIMARY KEY (minute, session, process_id)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX process_minute_by_process ON process_minute (process_id);
    CREATE TABLE process_minute_summary (
        minute INTEGER NOT NULL,
        session INTEGER NOT NULL,
        at_ms INTEGER NOT NULL,
        covers_ms INTEGER NOT NULL CHECK (covers_ms >= 0),
        omitted INTEGER NOT NULL CHECK (omitted >= 0),
        omitted_cpu REAL NOT NULL,
        PRIMARY KEY (minute, session)
    ) STRICT, WITHOUT ROWID;

    -- `until_ms` is the recovery, or the last failed check if the recovery was not seen.
    CREATE TABLE outage (
        started_ms INTEGER PRIMARY KEY,
        until_ms INTEGER NOT NULL,
        cause TEXT NOT NULL,
        ending TEXT NOT NULL
    ) STRICT;

    CREATE TABLE alert (
        rule TEXT NOT NULL,
        source TEXT NOT NULL,
        period_start INTEGER NOT NULL,
        threshold INTEGER NOT NULL,
        PRIMARY KEY (rule, source, period_start, threshold)
    ) STRICT, WITHOUT ROWID;
    CREATE TABLE state (
        key TEXT PRIMARY KEY,
        value INTEGER NOT NULL
    ) STRICT, WITHOUT ROWID;
",
    // Speeds are bits per second. NULL means that there was no measurement.
    "
    CREATE TABLE speed_test (
        finished_ms INTEGER PRIMARY KEY,
        scheduled INTEGER NOT NULL,
        server TEXT NOT NULL,
        download REAL,
        upload REAL,
        latency_ms REAL,
        received INTEGER NOT NULL CHECK (received >= 0),
        transmitted INTEGER NOT NULL CHECK (transmitted >= 0),
        limited INTEGER NOT NULL
    ) STRICT;
",
    // What programs read from and wrote to disks. Every time zone's days start with a quarter of
    // an hour, so recent days are exact.
    "
    CREATE TABLE program (
        id INTEGER PRIMARY KEY,
        name TEXT NOT NULL UNIQUE
    ) STRICT;
    CREATE TABLE program_disk_quarter (
        quarter INTEGER NOT NULL,
        program_id INTEGER NOT NULL REFERENCES program (id),
        read INTEGER NOT NULL CHECK (read >= 0),
        written INTEGER NOT NULL CHECK (written >= 0),
        PRIMARY KEY (quarter, program_id)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX program_disk_quarter_by_program ON program_disk_quarter (program_id);
    CREATE TABLE program_disk_day (
        day INTEGER NOT NULL,
        program_id INTEGER NOT NULL REFERENCES program (id),
        read INTEGER NOT NULL CHECK (read >= 0),
        written INTEGER NOT NULL CHECK (written >= 0),
        PRIMARY KEY (day, program_id)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX program_disk_day_by_program ON program_disk_day (program_id);
",
    // 5. One last measurement per UTC day, plus changes between any two reports.
    "
    CREATE TABLE disk_day (
        disk TEXT NOT NULL,
        day INTEGER NOT NULL,
        at_ms INTEGER NOT NULL,
        reading TEXT NOT NULL,
        last_counts TEXT NOT NULL,
        worse_ms INTEGER,
        heat_ms INTEGER,
        PRIMARY KEY (disk, day)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX disk_day_by_time ON disk_day (at_ms);
    CREATE TABLE disk_error (
        disk TEXT NOT NULL,
        at_ms INTEGER NOT NULL,
        counter TEXT NOT NULL,
        before_count TEXT NOT NULL,
        after_count TEXT NOT NULL,
        PRIMARY KEY (disk, at_ms, counter)
    ) STRICT, WITHOUT ROWID;
    CREATE INDEX disk_error_by_time ON disk_error (at_ms);
",
];

pub(crate) fn version(connection: &Connection) -> Result<u32, StorageError> {
    Ok(connection.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

pub(crate) fn supported() -> u32 {
    u32::try_from(MIGRATIONS.len()).unwrap_or(u32::MAX)
}

/// Refuses a database from a newer version, and returns the version found.
pub(crate) fn check(connection: &Connection) -> Result<u32, StorageError> {
    let found = version(connection)?;
    if found > supported() {
        return Err(StorageError::NewerSchema {
            found,
            supported: supported(),
        });
    }
    Ok(found)
}

/// Applies each missing migration in its own transaction.
pub(crate) fn migrate(connection: &mut Connection) -> Result<(), StorageError> {
    migrate_to(connection, supported())
}

pub(crate) fn migrate_to(connection: &mut Connection, last: u32) -> Result<(), StorageError> {
    let current = version(connection)?;
    for (target, sql) in (1_u32..=last).zip(MIGRATIONS) {
        if target > current {
            let transaction = connection.transaction()?;
            transaction.execute_batch(sql)?;
            transaction.pragma_update(None, "user_version", target)?;
            transaction.commit()?;
        }
    }
    Ok(())
}
