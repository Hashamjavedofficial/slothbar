use std::fs;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, Transaction, params};
use slothbar_core::SourceId;
use slothbar_core::usage::Retention;

use crate::{History, StorageError, recovery};

const MINUTES_PER_DAY: i64 = 24 * 60;
const HOURS_PER_DAY: i64 = 24;
const DAY_MILLIS: i64 = 86_400_000;
/// Alerts belong to periods of at most a few years.
const ALERT_DAYS: i64 = 4 * 366;

/// What a deletion covers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeleteScope {
    /// All history, including the record of delivered alerts.
    Everything,
    /// Everything recorded before this moment, in UTC milliseconds. An older hour or day that
    /// contains the moment is deleted as a whole.
    Before(i64),
    /// The traffic of one adapter.
    Source(SourceId),
    /// The record of which applications were running.
    Applications,
}

/// What a deletion would remove. Show it to the user and ask before calling
/// [`crate::Recorder::delete`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletionPreview {
    /// The scope.
    pub scope: DeleteScope,
    /// Stored traffic entries.
    pub traffic_rows: u64,
    /// Bytes of traffic that those entries account for.
    pub traffic_bytes: u64,
    /// Stored entries for processor use, memory and other metrics.
    pub metric_rows: u64,
    /// Stored outages and speed tests.
    pub connection_rows: u64,
    /// Stored entries for applications.
    pub application_rows: u64,
}

/// Disk space used by history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StorageSize {
    /// The database, in bytes.
    pub database: u64,
    /// Backups and other copies, in bytes.
    pub copies: u64,
}

impl History {
    /// Moves history that is past its retention into the next level of detail, and deletes daily
    /// history that is past its own.
    ///
    /// Every byte is stored at exactly one level, and each move is one transaction, so an
    /// interruption can neither lose nor repeat traffic.
    ///
    /// # Errors
    ///
    /// Returns an error when a transaction fails. Finished steps stay.
    pub fn maintain(&mut self, now: i64, retention: Retention) -> Result<(), StorageError> {
        let retention = retention.limited();
        let today = now.div_euclid(DAY_MILLIS);
        let keep = |days: u32| today - i64::from(days);

        let transaction = self.connection.transaction()?;
        let minute = keep(retention.minute_days) * MINUTES_PER_DAY;
        roll_up(&transaction, "minute", "hour", 60, minute)?;
        transaction.commit()?;

        let transaction = self.connection.transaction()?;
        let hour = keep(retention.hour_days) * HOURS_PER_DAY;
        roll_up(&transaction, "hour", "day", HOURS_PER_DAY, hour)?;
        transaction.commit()?;

        let transaction = self.connection.transaction()?;
        let day = keep(retention.day_days);
        transaction.execute("DELETE FROM traffic_day WHERE day < ?1", [day])?;
        transaction.execute("DELETE FROM metric_day WHERE day < ?1", [day])?;
        transaction.execute("DELETE FROM span WHERE end_ms < ?1", [day * DAY_MILLIS])?;
        transaction.execute("DELETE FROM outage WHERE until_ms < ?1", [day * DAY_MILLIS])?;
        transaction.execute(
            "DELETE FROM speed_test WHERE finished_ms < ?1",
            [day * DAY_MILLIS],
        )?;
        transaction.execute(
            "DELETE FROM alert WHERE period_start < ?1",
            [(today - ALERT_DAYS) * DAY_MILLIS],
        )?;
        transaction.commit()?;
        self.expire_applications(now, retention)
    }

    /// Deletes application history that is past its retention, also from the copies made before a
    /// restore or an update. The daily backup is replaced soon, and a damaged file stays as it is.
    ///
    /// # Errors
    ///
    /// Returns an error when the transaction fails.
    pub(crate) fn expire_applications(
        &mut self,
        now: i64,
        retention: Retention,
    ) -> Result<(), StorageError> {
        let days = i64::from(retention.limited().application_days);
        let transaction = self.connection.transaction()?;
        let before = (now.div_euclid(DAY_MILLIS) - days) * MINUTES_PER_DAY;
        delete_applications(&transaction, before)?;
        transaction.commit()?;
        if let Some(path) = &self.path {
            for copy in recovery::intact_copies(path)? {
                // An unreadable copy must not stop the cleanup of the history itself.
                if let Err(error) = expire_applications_in_copy(&copy, before) {
                    tracing::warn!(%error, "a copy keeps old application history");
                }
            }
        }
        Ok(())
    }

    /// Counts what deleting `scope` would remove.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn preview_deletion(&self, scope: DeleteScope) -> Result<DeletionPreview, StorageError> {
        let mut preview = DeletionPreview {
            traffic_rows: 0,
            traffic_bytes: 0,
            metric_rows: 0,
            connection_rows: 0,
            application_rows: 0,
            scope,
        };
        let count = |sql: &str, bound: i64| -> Result<u64, StorageError> {
            let rows: i64 = self.connection.query_row(sql, [bound], |row| row.get(0))?;
            Ok(u64::try_from(rows).unwrap_or(0))
        };
        let (before, source) = match &preview.scope {
            DeleteScope::Everything => (i64::MAX, None),
            DeleteScope::Before(moment) => (*moment, None),
            DeleteScope::Source(source) => (i64::MAX, Some(source.as_str())),
            DeleteScope::Applications => (i64::MIN, None),
        };
        for (level, width) in LEVELS {
            let (rows, bytes): (i64, i64) = self.connection.query_row(
                &format!(
                    "SELECT count(*), coalesce(sum(received + transmitted), 0)
                     FROM traffic_{level} JOIN source ON source.id = source_id
                     WHERE {level} < ?1 AND (?2 IS NULL OR source.key = ?2)"
                ),
                params![divide_up(before, width), source],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            preview.traffic_rows += u64::try_from(rows).unwrap_or(0);
            preview.traffic_bytes += u64::try_from(bytes).unwrap_or(0);
            if source.is_none() {
                preview.metric_rows += count(
                    &format!("SELECT count(*) FROM metric_{level} WHERE {level} < ?1"),
                    divide_up(before, width),
                )?;
            }
        }
        if source.is_none() {
            preview.connection_rows = count(
                "SELECT (SELECT count(*) FROM outage WHERE started_ms < ?1)
                      + (SELECT count(*) FROM speed_test WHERE finished_ms < ?1)",
                before,
            )?;
            let before = match preview.scope {
                DeleteScope::Applications => i64::MAX,
                _ => divide_up(before, 60_000),
            };
            preview.application_rows = count(
                "SELECT count(*) FROM process_minute WHERE minute < ?1",
                before,
            )?;
        }
        Ok(preview)
    }

    /// Deletes `scope` from the database and removes the copies that still contain it.
    pub(crate) fn delete(&mut self, scope: &DeleteScope) -> Result<(), StorageError> {
        // Overwrite deleted content, so that it cannot be read back from the file.
        self.connection.pragma_update(None, "secure_delete", true)?;
        let deleted = self.delete_rows(scope);
        self.connection
            .pragma_update(None, "secure_delete", false)?;
        deleted?;
        if let Some(path) = &self.path {
            recovery::remove_copies(path)?;
        }
        // The rows are gone already. Failing to shrink the file, as on a full disk, is harmless.
        if let Err(error) = self
            .connection
            .execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
        {
            tracing::warn!(%error, "the history file could not be shrunk");
        }
        Ok(())
    }

    fn delete_rows(&mut self, scope: &DeleteScope) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        match scope {
            DeleteScope::Everything => transaction.execute_batch(
                "DELETE FROM traffic_minute; DELETE FROM traffic_hour; DELETE FROM traffic_day;
                 DELETE FROM source;
                 DELETE FROM metric_minute; DELETE FROM metric_hour; DELETE FROM metric_day;
                 DELETE FROM span; DELETE FROM alert; DELETE FROM outage;
                 DELETE FROM speed_test;
                 DELETE FROM process_minute; DELETE FROM process_minute_summary;
                 DELETE FROM process;",
            )?,
            DeleteScope::Before(moment) => {
                for (level, width) in LEVELS {
                    for table in ["traffic", "metric"] {
                        transaction.execute(
                            &format!("DELETE FROM {table}_{level} WHERE {level} < ?1"),
                            [divide_up(*moment, width)],
                        )?;
                    }
                }
                delete_applications(&transaction, divide_up(*moment, 60_000))?;
                // Stretches overlap if the clock was set back. Keep the longest rest of each kind.
                transaction.execute(
                    "INSERT INTO span (kind, start_ms, end_ms)
                     SELECT kind, ?1, max(end_ms) FROM span
                     WHERE start_ms < ?1 AND end_ms > ?1 GROUP BY kind
                     ON CONFLICT DO UPDATE SET end_ms = max(end_ms, excluded.end_ms)",
                    [moment],
                )?;
                transaction.execute("DELETE FROM span WHERE start_ms < ?1", [moment])?;
                transaction.execute("DELETE FROM outage WHERE started_ms < ?1", [moment])?;
                transaction.execute("DELETE FROM speed_test WHERE finished_ms < ?1", [moment])?;
            }
            DeleteScope::Source(source) => {
                for (level, _) in LEVELS {
                    transaction.execute(
                        &format!(
                            "DELETE FROM traffic_{level}
                             WHERE source_id = (SELECT id FROM source WHERE key = ?1)"
                        ),
                        [source.as_str()],
                    )?;
                }
                transaction.execute("DELETE FROM source WHERE key = ?1", [source.as_str()])?;
            }
            DeleteScope::Applications => {
                delete_applications(&transaction, i64::MAX)?;
                transaction.execute(
                    "DELETE FROM span WHERE kind = ?1",
                    [crate::SpanKind::Applications.code()],
                )?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// The disk space in use. Zero for a database in memory.
    #[must_use]
    pub fn size(&self) -> StorageSize {
        let Some(path) = &self.path else {
            return StorageSize::default();
        };
        let length = |path| fs::metadata(path).map_or(0, |file| file.len());
        StorageSize {
            database: length(path.clone()) + length(recovery::with_suffix(path, "-wal")),
            copies: recovery::copies(path)
                .unwrap_or_default()
                .into_iter()
                .map(length)
                .sum(),
        }
    }
}

const LEVELS: [(&str, i64); 3] = [("minute", 60_000), ("hour", 3_600_000), ("day", DAY_MILLIS)];

fn divide_up(value: i64, width: i64) -> i64 {
    value.div_euclid(width) + i64::from(value.rem_euclid(width) != 0)
}

/// Adds rows of level `from` before `cutoff` to level `to`, and removes them from `from`.
fn roll_up(
    transaction: &Transaction<'_>,
    from: &str,
    to: &str,
    per: i64,
    cutoff: i64,
) -> Result<(), StorageError> {
    // Rows can arrive after their hour was moved, for example when the disk was full for a
    // while. Adding to the existing row keeps them.
    transaction.execute(
        &format!(
            "INSERT INTO traffic_{to}
             (source_id, {to}, received, transmitted, observed_ms, peak_received, peak_transmitted)
             SELECT source_id, {from} / ?1, sum(received), sum(transmitted), sum(observed_ms),
                    max(peak_received), max(peak_transmitted)
             FROM traffic_{from} WHERE {from} < ?2 GROUP BY source_id, {from} / ?1
             ON CONFLICT DO UPDATE SET
                received = received + excluded.received,
                transmitted = transmitted + excluded.transmitted,
                observed_ms = observed_ms + excluded.observed_ms,
                peak_received = max(peak_received, excluded.peak_received),
                peak_transmitted = max(peak_transmitted, excluded.peak_transmitted)"
        ),
        [per, cutoff],
    )?;
    transaction.execute(
        &format!(
            "INSERT INTO metric_{to} (metric, {to}, area, observed_ms, low, high)
             SELECT metric, {from} / ?1, sum(area), sum(observed_ms), min(low), max(high)
             FROM metric_{from} WHERE {from} < ?2 GROUP BY metric, {from} / ?1
             ON CONFLICT DO UPDATE SET
                area = area + excluded.area,
                observed_ms = observed_ms + excluded.observed_ms,
                low = min(low, excluded.low),
                high = max(high, excluded.high)"
        ),
        [per, cutoff],
    )?;
    for table in ["traffic", "metric"] {
        transaction.execute(
            &format!("DELETE FROM {table}_{from} WHERE {from} < ?1"),
            [cutoff],
        )?;
    }
    Ok(())
}

fn expire_applications_in_copy(copy: &Path, before: i64) -> Result<(), StorageError> {
    // Copies hardly ever have something to delete, so look without changing the file.
    let has_old = {
        let connection = recovery::open_copy(copy)?;
        // The first version of the database had no application history.
        connection.table_exists(None, "process_minute")?
            && connection
                .prepare("SELECT 1 FROM process_minute WHERE minute < ?1 LIMIT 1")?
                .exists([before])?
    };
    if has_old {
        let mut connection = Connection::open_with_flags(copy, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        // Overwrite deleted content, so that it cannot be read back from the file.
        connection.pragma_update(None, "secure_delete", true)?;
        let transaction = connection.transaction()?;
        delete_applications(&transaction, before)?;
        transaction.commit()?;
    }
    Ok(())
}

fn delete_applications(transaction: &Transaction<'_>, before: i64) -> Result<(), StorageError> {
    let removed = transaction.execute("DELETE FROM process_minute WHERE minute < ?1", [before])?;
    transaction.execute(
        "DELETE FROM process_minute_summary WHERE minute < ?1",
        [before],
    )?;
    if removed > 0 {
        transaction.execute(
            "DELETE FROM process WHERE NOT EXISTS
             (SELECT 1 FROM process_minute WHERE process_id = process.id)",
            [],
        )?;
    }
    Ok(())
}
