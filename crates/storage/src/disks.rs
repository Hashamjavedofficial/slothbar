//! Daily disk health and a separate timeline of counter changes.
use crate::{History, StorageError};
use rusqlite::{OptionalExtension, Transaction, params};
use slothbar_core::{
    SourceId,
    disk::{DiskDay, DiskHistory, DiskStatus, ErrorChange},
};
use slothbar_notifications::{Alert, AlertKey};
use std::collections::BTreeMap;

const DAY: i64 = 86_400_000;

pub(crate) fn write(tx: &Transaction<'_>, samples: &[DiskDay]) -> Result<(), StorageError> {
    let mut previous=tx.prepare_cached("SELECT reading,last_counts,worse_ms,heat_ms FROM disk_day WHERE disk=?1 AND day<=?2 ORDER BY day DESC LIMIT 1")?;
    for sample in samples {
        let id = sample.id.as_str();
        let day = sample.at.div_euclid(DAY);
        let last = previous
            .query_row(params![id, day], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            })
            .optional()?;
        let mut worse = None;
        let mut heat = None;
        let mut counts = BTreeMap::<String, u64>::new();
        if let Some((reading, known, warning, temperature)) = last {
            let old: DiskDay = serde_json::from_str(&reading).map_err(|_| StorageError::Damaged)?;
            // The service can return the same cached report for hours.
            if old.at >= sample.at {
                continue;
            }
            counts = serde_json::from_str(&known).map_err(|_| StorageError::Damaged)?;
            if old.status == sample.status {
                worse = warning;
            }
            if old.hot {
                heat = temperature;
            }
        }
        // Only an active incident carries its original notification key forward.
        if sample.status.is_some_and(|s| s > DiskStatus::Good) {
            worse.get_or_insert(sample.at);
        } else {
            worse = None;
        }
        if sample.hot {
            heat.get_or_insert(sample.at);
        } else {
            heat = None;
        }
        for (name, &n) in &sample.errors {
            if let Some(before) = counts.insert(name.clone(), n)
                && before != n
            {
                // Decimal strings round-trip unsigned counts larger than SQLite integers.
                tx.execute("INSERT INTO disk_error(disk,at_ms,counter,before_count,after_count) VALUES(?1,?2,?3,?4,?5)",params![id,sample.at,name,before.to_string(),n.to_string()])?;
            }
        }
        let reading = serde_json::to_string(sample).map_err(|_| StorageError::OutOfRange)?;
        let known = serde_json::to_string(&counts).map_err(|_| StorageError::OutOfRange)?;
        tx.execute("INSERT INTO disk_day(disk,day,at_ms,reading,last_counts,worse_ms,heat_ms)
                    VALUES(?1,?2,?3,?4,?5,?6,?7)
                    ON CONFLICT(disk,day) DO UPDATE SET at_ms=excluded.at_ms, reading=excluded.reading,
                    last_counts=excluded.last_counts, worse_ms=excluded.worse_ms, heat_ms=excluded.heat_ms",
                    params![id,day,sample.at,reading,known,worse,heat])?;
    }
    Ok(())
}

impl History {
    /// Daily readings and error changes in the half-open UTC millisecond interval.
    ///
    /// # Errors
    /// Returns an error when the history cannot be read.
    pub fn disk_history(&self, from: i64, to: i64) -> Result<DiskHistory, StorageError> {
        let mut history = DiskHistory::default();
        let mut days = self.connection.prepare(
            "SELECT reading FROM disk_day WHERE at_ms>=?1 AND at_ms<?2 ORDER BY at_ms,disk",
        )?;
        for row in days.query_map([from, to], |r| r.get::<_, String>(0))? {
            history
                .days
                .push(serde_json::from_str(&row?).map_err(|_| StorageError::Damaged)?);
        }
        let mut changes=self.connection.prepare("SELECT disk,at_ms,counter,before_count,after_count FROM disk_error WHERE at_ms>=?1 AND at_ms<?2 ORDER BY at_ms DESC,disk,counter")?;
        let mut rows = changes.query([from, to])?;
        while let Some(row) = rows.next()? {
            let count = |i: usize| {
                row.get::<_, String>(i)?
                    .parse()
                    .map_err(|_| StorageError::Damaged)
            };
            history.changes.push(ErrorChange {
                id: SourceId::new(row.get::<_, String>(0)?),
                at: row.get(1)?,
                counter: row.get(2)?,
                before: count(3)?,
                after: count(4)?,
            });
        }
        Ok(history)
    }

    /// Only the most recent report for each present incident can raise a warning.
    ///
    /// # Errors
    /// Returns an error when the database is unreadable.
    pub fn disk_alerts(&self, now: i64) -> Result<Vec<Alert>, StorageError> {
        let mut stmt=self.connection.prepare("SELECT reading,worse_ms,heat_ms FROM disk_day d
            WHERE at_ms BETWEEN ?1 AND ?2 AND (worse_ms IS NOT NULL OR heat_ms IS NOT NULL)
            AND NOT EXISTS (SELECT 1 FROM disk_day WHERE disk=d.disk AND at_ms>d.at_ms AND at_ms<=?2)")?;
        let mut rows = stmt.query([now.saturating_sub(3_600_000), now])?;
        let mut alerts = Vec::new();
        while let Some(row) = rows.next()? {
            let d: DiskDay = serde_json::from_str(&row.get::<_, String>(0)?)
                .map_err(|_| StorageError::Damaged)?;
            let mut add = |rule: &str, period_start, title: &str, body: &str| {
                alerts.push(Alert {
                    key: AlertKey {
                        rule: rule.into(),
                        source: Some(d.id.clone()),
                        period_start,
                        threshold: 1,
                    },
                    title: title.into(),
                    body: body.into(),
                })
            };
            if let Some(start) = row.get::<_, Option<i64>>(2)? {
                add(
                    "disk.temperature",
                    start,
                    "Disk temperature warning",
                    "A disk is outside its temperature range. Check Disks for details.",
                );
            }
            if let Some(start) = row.get::<_, Option<i64>>(1)? {
                match d.status {
                    Some(DiskStatus::Bad) => add(
                        "disk.bad",
                        start,
                        "Bad disk health",
                        "Check Disks and back up your data on another drive now.",
                    ),
                    Some(DiskStatus::Caution) if !d.hot => add(
                        "disk.caution",
                        start,
                        "Disk health needs attention",
                        "Check the findings in Disks and make sure you have a backup.",
                    ),
                    _ => {}
                }
            }
        }
        Ok(alerts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeleteScope, history::Batch, schema};
    use slothbar_core::{Reading, disk::DiskHealth};

    fn sample(at: i64, n: u64) -> DiskDay {
        DiskHealth {
            id: SourceId::new("one"),
            serial: Reading::Available("never-save".into()),
            media_errors: Reading::Available(n),
            failure_predicted: Reading::Available(false),
            ..Default::default()
        }
        .daily(at)
        .expect("reading")
    }

    #[test]
    fn migration_five_keeps_programs_and_records_only_observed_changes() {
        let mut db = rusqlite::Connection::open_in_memory().expect("memory");
        schema::migrate_to(&mut db, 4).expect("version 4");
        db.execute("INSERT INTO program(name) VALUES ('demo')", [])
            .expect("old data");
        schema::migrate(&mut db).expect("migrate");
        assert_eq!(
            db.query_row("SELECT name FROM program", [], |row| row
                .get::<_, String>(0))
                .expect("preserved"),
            "demo"
        );
        let mut h = History {
            connection: db,
            path: None,
        };
        let mut gap = sample(4, 1);
        gap.errors.clear();
        let disks = vec![
            sample(1, 0),
            sample(2, 1),
            sample(3, 1),
            gap,
            sample(5, 3),
            sample(DAY, 0),
        ];
        let batch = Batch {
            disks,
            ..Default::default()
        };
        h.write(&batch).expect("first");
        h.write(&batch).expect("retry");
        let list = h.disk_history(0, DAY + 1).expect("reads");
        assert_eq!(list.days.len(), 2);
        assert_eq!(list.days[0].at, 5);
        assert_eq!(
            list.changes
                .iter()
                .map(|e| (e.before, e.after))
                .collect::<Vec<_>>(),
            [(3, 0), (1, 3), (0, 1)]
        );
        assert!(
            !serde_json::to_string(&list)
                .expect("export")
                .contains("never-save")
        );
        assert_eq!(h.disk_history(0, DAY).expect("range").days.len(), 1);
        h.delete(&DeleteScope::Everything).expect("deletes");
        assert_eq!(
            h.disk_history(0, DAY + 1).expect("empty"),
            DiskHistory::default()
        );
    }

    #[test]
    fn an_incident_has_one_key_until_recovery_even_across_midnight() {
        let mut h = History::in_memory().expect("opens");
        let mut save = |row: DiskDay| {
            let now = row.at;
            h.write(&Batch {
                disks: vec![row],
                ..Default::default()
            })
            .expect("save");
            h.disk_alerts(now).expect("alerts")
        };
        assert!(save(sample(DAY - 3, 0)).is_empty());
        let first = save(sample(DAY - 2, 1));
        assert_eq!(first.len(), 1);
        assert_eq!(first, save(sample(DAY, 2)));
        assert!(save(sample(DAY + 1, 0)).is_empty());
        assert_ne!(first, save(sample(DAY + 2, 3)));
        let mut bad = sample(DAY + 3, 3);
        bad.hot = true;
        bad.status = Some(DiskStatus::Bad);
        assert_eq!(save(bad).len(), 2);
    }
}
