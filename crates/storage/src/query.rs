use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{OptionalExtension, Row, params};
use slothbar_core::activity::{ActivityRow, ActivitySample, Omitted};
use slothbar_core::sample::{InterfaceKind, Outage, ProcessKey};
use slothbar_core::speed::{SpeedTestResult, SpeedTestTrigger};
use slothbar_core::{Reading, SourceId, Timestamp, Unavailable, UnavailableKind};

use crate::history::{MetricKey, parse_cause, parse_ending, parse_kind};
use crate::{History, Span, SpanKind, StorageError};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// The finest step of disk use per program.
pub(crate) const QUARTER: i64 = 15 * MINUTE;

/// Each level of detail: suffix of its table, its time column and its width in milliseconds.
const LEVELS: [(&str, i64); 3] = [("minute", MINUTE), ("hour", HOUR), ("day", DAY)];

/// Traffic of one source over a range.
#[derive(Clone, Debug, PartialEq)]
pub struct TrafficTotal {
    /// Stable source identity.
    pub source: SourceId,
    /// Its latest display name.
    pub name: String,
    /// Its latest kind.
    pub kind: InterfaceKind,
    /// Bytes received.
    pub received: u64,
    /// Bytes transmitted.
    pub transmitted: u64,
    /// How long it was measured.
    pub observed: Duration,
    /// Highest receive rate in bytes per second.
    pub peak_received: f64,
    /// Highest transmit rate in bytes per second.
    pub peak_transmitted: f64,
    /// Bytes in hours or days that lie partly outside the range. Each such hour or day counts
    /// towards the range that contains its start, so neighbouring ranges never share a byte.
    pub uncertain: u64,
}

/// Traffic in one step of a chart.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TrafficPoint {
    /// Start in UTC milliseconds.
    pub start: i64,
    /// Length in milliseconds. Old history can be coarser than the step that was asked for.
    pub width: i64,
    /// Bytes received.
    pub received: u64,
    /// Bytes transmitted.
    pub transmitted: u64,
    /// How long the most-observed adapter was measured.
    pub observed: Duration,
    /// Highest receive rate of one adapter in bytes per second.
    pub peak_received: f64,
    /// Highest transmit rate of one adapter in bytes per second.
    pub peak_transmitted: f64,
}

/// A metric in one step of a chart, in the metric's own unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MetricPoint {
    /// Start in UTC milliseconds.
    pub start: i64,
    /// Length in milliseconds. Old history can be coarser than the step that was asked for.
    pub width: i64,
    /// Average, weighted by time.
    pub average: f64,
    /// Lowest value.
    pub low: f64,
    /// Highest value.
    pub high: f64,
    /// How long it was measured.
    pub observed: Duration,
}

/// What a program read and wrote over a range.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgramDisk {
    /// The name of its executable. Different programs with the same name count together.
    pub name: String,
    /// Bytes read.
    pub read: u64,
    /// Bytes written.
    pub written: u64,
}

/// The step that a stored row belongs to: its start and width.
fn step_of(start: i64, width: i64, step: i64) -> (i64, i64) {
    if width >= step {
        (start, width)
    } else {
        (start.div_euclid(step) * step, step)
    }
}

fn divide_up(value: i64, width: i64) -> i64 {
    value.div_euclid(width) + i64::from(value.rem_euclid(width) != 0)
}

fn unsigned(value: i64) -> u64 {
    // The tables only accept values from zero up.
    u64::try_from(value).unwrap_or(0)
}

fn duration(millis: i64) -> Duration {
    Duration::from_millis(unsigned(millis))
}

/// An adapter with stored traffic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Stable identity.
    pub id: SourceId,
    /// Its latest display name.
    pub name: String,
    /// Its latest kind.
    pub kind: InterfaceKind,
}

impl History {
    /// Every adapter with stored traffic, by name.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn sources(&self) -> Result<Vec<Source>, StorageError> {
        let mut statement = self
            .connection
            .prepare_cached("SELECT key, name, kind FROM source ORDER BY name, key")?;
        let rows = statement.query_map([], |row| {
            Ok(Source {
                id: SourceId::new(row.get_ref(0)?.as_str()?),
                name: row.get(1)?,
                kind: parse_kind(row.get_ref(2)?.as_str()?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Totals per source for the half-open range `from..to` in UTC milliseconds, whatever level
    /// of detail each part is stored in. Sources without history in the range are left out.
    ///
    /// Bounds are exact to the minute for recent history. See [`TrafficTotal::uncertain`] for
    /// older history.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn traffic_totals(&self, from: i64, to: i64) -> Result<Vec<TrafficTotal>, StorageError> {
        let mut totals: BTreeMap<SourceId, TrafficTotal> = BTreeMap::new();
        for (level, width) in LEVELS {
            // CROSS JOIN keeps `source` outermost, so the primary key serves the range.
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT source.key, source.name, source.kind,
                        coalesce(sum(received) FILTER (WHERE {level} >= ?3), 0),
                        coalesce(sum(transmitted) FILTER (WHERE {level} >= ?3), 0),
                        coalesce(sum(observed_ms) FILTER (WHERE {level} >= ?3), 0),
                        coalesce(max(peak_received) FILTER (WHERE {level} >= ?3), 0.0),
                        coalesce(max(peak_transmitted) FILTER (WHERE {level} >= ?3), 0.0),
                        coalesce(sum(received + transmitted) FILTER
                                 (WHERE {level} < ?3 OR {level} >= ?4), 0)
                 FROM source CROSS JOIN traffic_{level}
                 WHERE source_id = source.id AND {level} >= ?1 AND {level} < ?2
                 GROUP BY source.id"
            ))?;
            let (first, end) = (divide_up(from, width), divide_up(to, width));
            let (first_touched, end_inside) = if width == MINUTE {
                (first, end)
            } else {
                (from.div_euclid(width), to.div_euclid(width))
            };
            let rows =
                statement.query_map(params![first_touched, end, first, end_inside], |row| {
                    Ok(TrafficTotal {
                        source: SourceId::new(row.get_ref(0)?.as_str()?),
                        name: row.get(1)?,
                        kind: parse_kind(row.get_ref(2)?.as_str()?),
                        received: unsigned(row.get(3)?),
                        transmitted: unsigned(row.get(4)?),
                        observed: duration(row.get(5)?),
                        peak_received: row.get(6)?,
                        peak_transmitted: row.get(7)?,
                        uncertain: unsigned(row.get(8)?),
                    })
                })?;
            for row in rows {
                let row = row?;
                match totals.get_mut(&row.source) {
                    None => {
                        totals.insert(row.source.clone(), row);
                    }
                    Some(total) => {
                        total.received = total.received.saturating_add(row.received);
                        total.transmitted = total.transmitted.saturating_add(row.transmitted);
                        total.observed += row.observed;
                        total.peak_received = total.peak_received.max(row.peak_received);
                        total.peak_transmitted = total.peak_transmitted.max(row.peak_transmitted);
                        total.uncertain = total.uncertain.saturating_add(row.uncertain);
                    }
                }
            }
        }
        Ok(totals.into_values().collect())
    }

    /// Bytes received and transmitted by `source` in the half-open minute range `from..to`.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn traffic_total(
        &self,
        source: &SourceId,
        from: i64,
        to: i64,
    ) -> Result<(u64, u64), StorageError> {
        let totals = self.traffic_totals(from.saturating_mul(MINUTE), to.saturating_mul(MINUTE))?;
        Ok(totals
            .iter()
            .find(|total| total.source == *source)
            .map_or((0, 0), |total| (total.received, total.transmitted)))
    }

    /// Combined traffic of `sources` in steps of `step` milliseconds, oldest first. Steps start
    /// at multiples of `step` since the Unix epoch, and steps without measurements are left out.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn traffic_series(
        &self,
        sources: &[SourceId],
        from: i64,
        to: i64,
        step: i64,
    ) -> Result<Vec<TrafficPoint>, StorageError> {
        let step = step.max(MINUTE);
        let mut points: BTreeMap<(i64, i64), TrafficPoint> = BTreeMap::new();
        for source in sources {
            let mut observed: BTreeMap<(i64, i64), Duration> = BTreeMap::new();
            for (level, width) in LEVELS {
                let mut statement = self.connection.prepare_cached(&format!(
                    "SELECT {level}, sum(received), sum(transmitted), sum(observed_ms),
                            max(peak_received), max(peak_transmitted)
                     FROM traffic_{level}
                     WHERE source_id = (SELECT id FROM source WHERE key = ?1)
                       AND {level} >= ?2 AND {level} < ?3
                     GROUP BY {level}"
                ))?;
                let mut rows = statement.query(params![
                    source.as_str(),
                    divide_up(from, width),
                    divide_up(to, width)
                ])?;
                while let Some(row) = rows.next()? {
                    let key = step_of(row.get::<_, i64>(0)? * width, width, step);
                    let point = points.entry(key).or_insert(TrafficPoint {
                        start: key.0,
                        width: key.1,
                        ..TrafficPoint::default()
                    });
                    point.received = point.received.saturating_add(unsigned(row.get(1)?));
                    point.transmitted = point.transmitted.saturating_add(unsigned(row.get(2)?));
                    *observed.entry(key).or_default() += duration(row.get(3)?);
                    point.peak_received = point.peak_received.max(row.get(4)?);
                    point.peak_transmitted = point.peak_transmitted.max(row.get(5)?);
                }
            }
            for (key, observed) in observed {
                if let Some(point) = points.get_mut(&key) {
                    point.observed = point.observed.max(observed);
                }
            }
        }
        Ok(points.into_values().collect())
    }

    /// A metric in steps of `step` milliseconds, oldest first. Steps without measurements are
    /// left out, so they appear as gaps.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn metric_series(
        &self,
        metric: impl Into<MetricKey>,
        from: i64,
        to: i64,
        step: i64,
    ) -> Result<Vec<MetricPoint>, StorageError> {
        let step = step.max(MINUTE);
        let metric = metric.into().name();
        // The average holds the area until every row was added.
        let mut points: BTreeMap<(i64, i64), MetricPoint> = BTreeMap::new();
        for (level, width) in LEVELS {
            let mut statement = self.connection.prepare_cached(&format!(
                "SELECT {level}, area, observed_ms, low, high FROM metric_{level}
                 WHERE metric = ?1 AND {level} >= ?2 AND {level} < ?3"
            ))?;
            let mut rows = statement.query(params![
                metric,
                divide_up(from, width),
                divide_up(to, width)
            ])?;
            while let Some(row) = rows.next()? {
                let key = step_of(row.get::<_, i64>(0)? * width, width, step);
                let point = points.entry(key).or_insert(MetricPoint {
                    start: key.0,
                    width: key.1,
                    average: 0.0,
                    low: f64::INFINITY,
                    high: f64::NEG_INFINITY,
                    observed: Duration::ZERO,
                });
                point.average += row.get::<_, f64>(1)?;
                point.observed += duration(row.get(2)?);
                point.low = point.low.min(row.get(3)?);
                point.high = point.high.max(row.get(4)?);
            }
        }
        Ok(points
            .into_values()
            .map(|mut point| {
                point.average /= point.observed.as_secs_f64() * 1000.0;
                point
            })
            .collect())
    }

    /// Losses of the internet connection that touch `from..to`, oldest first. The time between an
    /// outage's start and `until` was checked, and nothing is known about the time after it unless
    /// it ended with a recovery.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn outages(&self, from: i64, to: i64) -> Result<Vec<Outage>, StorageError> {
        self.connection
            .prepare_cached(
                "SELECT started_ms, until_ms, cause, ending FROM outage
                 WHERE started_ms < ?2 AND until_ms >= ?1 ORDER BY started_ms",
            )?
            .query_map([from, to], |row| {
                Ok(Outage {
                    started_at: row.get(0)?,
                    until: row.get(1)?,
                    cause: parse_cause(row.get_ref(2)?.as_str()?),
                    end: parse_ending(row.get_ref(3)?.as_str()?),
                })
            })?
            .collect::<Result<_, _>>()
            .map_err(StorageError::from)
    }

    /// Speed tests that finished during `from..to`, oldest first.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn speed_tests(&self, from: i64, to: i64) -> Result<Vec<SpeedTestResult>, StorageError> {
        let measured = |value: Option<f64>| {
            value.map_or_else(
                || {
                    Unavailable::new(UnavailableKind::Error)
                        .with_detail("This test did not measure it")
                        .into()
                },
                Reading::Available,
            )
        };
        self.connection
            .prepare_cached(
                "SELECT finished_ms, scheduled, server, download, upload, latency_ms,
                        received, transmitted, limited
                 FROM speed_test WHERE finished_ms >= ?1 AND finished_ms < ?2
                 ORDER BY finished_ms",
            )?
            .query_map([from, to], |row| {
                Ok(SpeedTestResult {
                    finished_at: row.get(0)?,
                    trigger: if row.get(1)? {
                        SpeedTestTrigger::Scheduled
                    } else {
                        SpeedTestTrigger::Manual
                    },
                    server: row.get(2)?,
                    download: measured(row.get(3)?),
                    upload: measured(row.get(4)?),
                    latency_millis: measured(row.get(5)?),
                    received: unsigned(row.get(6)?),
                    transmitted: unsigned(row.get(7)?),
                    limited: row.get(8)?,
                })
            })?
            .collect::<Result<_, _>>()
            .map_err(StorageError::from)
    }

    /// What each program read from and wrote to disks during `from..to` in UTC milliseconds, the
    /// busiest first.
    ///
    /// A quarter of an hour counts towards the range that contains its start, and so does a day of
    /// history that is older than the quarters are kept.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn program_disk_use(&self, from: i64, to: i64) -> Result<Vec<ProgramDisk>, StorageError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT program.name, sum(read), sum(written) FROM (
                 SELECT program_id, read, written FROM program_disk_quarter
                 WHERE quarter >= ?1 AND quarter < ?2
                 UNION ALL
                 SELECT program_id, read, written FROM program_disk_day
                 WHERE day >= ?3 AND day < ?4
             ) JOIN program ON program.id = program_id
             GROUP BY program.id ORDER BY sum(read) + sum(written) DESC, program.name",
        )?;
        let bounds = params![
            divide_up(from, QUARTER),
            divide_up(to, QUARTER),
            divide_up(from, DAY),
            divide_up(to, DAY)
        ];
        let rows = statement.query_map(bounds, |row| {
            Ok(ProgramDisk {
                name: row.get(0)?,
                read: unsigned(row.get(1)?),
                written: unsigned(row.get(2)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The recorded stretches of one kind that touch `from..to`, oldest first. They can overlap
    /// if the clock was set back.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn spans(&self, kind: SpanKind, from: i64, to: i64) -> Result<Vec<Span>, StorageError> {
        let mut statement = self.connection.prepare_cached(
            "SELECT start_ms, end_ms FROM span
             WHERE kind = ?1 AND start_ms < ?3 AND end_ms > ?2 ORDER BY start_ms",
        )?;
        let rows = statement.query_map(params![kind.code(), from, to], |row| {
            Ok(Span {
                kind,
                start: row.get(0)?,
                end: row.get(1)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The applications recorded in the minute that contains `at`, averaged over that minute.
    ///
    /// `None` means that nothing was recorded then. Never fill that gap with the processes that
    /// run now. The sample's monotonic time is zero, because it belongs to another run.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn activity_at(&self, at: i64) -> Result<Option<ActivitySample>, StorageError> {
        let minute = at.div_euclid(MINUTE);
        // Two runs can share a minute. Take the one that measured closest to the moment.
        let found = self
            .connection
            .prepare_cached(
                "SELECT session, at_ms, covers_ms, omitted, omitted_cpu
                 FROM process_minute_summary WHERE minute = ?1
                 ORDER BY max(?2 - at_ms, at_ms - covers_ms - ?2, 0), session DESC LIMIT 1",
            )?
            .query_row(params![minute, at], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    ActivitySample {
                        at: Timestamp {
                            unix_millis: row.get(1)?,
                            monotonic: Duration::ZERO,
                        },
                        covers: duration(row.get(2)?),
                        rows: Vec::new(),
                        omitted: Omitted {
                            processes: usize::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                            cpu: row.get(4)?,
                        },
                    },
                ))
            })
            .optional()?;
        let Some((session, mut sample)) = found else {
            return Ok(None);
        };
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {ROW_COLUMNS} FROM process_minute JOIN process ON process.id = process_id
             WHERE minute = ?1 AND session = ?2
             ORDER BY cpu DESC NULLS LAST, memory DESC, pid"
        ))?;
        sample.rows = statement
            .query_map(params![minute, session], activity_row)?
            .collect::<Result<_, _>>()?;
        Ok(Some(sample))
    }

    /// Every recorded minute of the processes called `name`, oldest first: the end of the minute's
    /// measurements in UTC milliseconds, and one process. Several processes can share a minute.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn process_history(
        &self,
        name: &str,
        from: i64,
        to: i64,
    ) -> Result<Vec<(i64, ActivityRow)>, StorageError> {
        let mut statement = self.connection.prepare_cached(&format!(
            "SELECT {ROW_COLUMNS}, at_ms
             FROM process_minute JOIN process ON process.id = process_id
             JOIN process_minute_summary USING (minute, session)
             WHERE minute >= ?2 AND minute < ?3 AND name = ?1
             ORDER BY at_ms, pid"
        ))?;
        let rows = statement.query_map(
            params![name, divide_up(from, MINUTE), divide_up(to, MINUTE)],
            |row| Ok((row.get(14)?, activity_row(row)?)),
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

const ROW_COLUMNS: &str = "pid, start, parent_pid, name, cpu, memory, private_memory, disk_read, disk_write, \
                           gpu, gpu_memory, received, transmitted, started_at";

fn activity_row(row: &Row<'_>) -> rusqlite::Result<ActivityRow> {
    Ok(ActivityRow {
        process: ProcessKey {
            pid: row.get(0)?,
            start: unsigned(row.get(1)?),
        },
        started_at: Some(unsigned(row.get(13)?)).filter(|seconds| *seconds > 0),
        parent_pid: row.get(2)?,
        name: Arc::from(row.get_ref(3)?.as_str()?),
        cpu: row.get(4)?,
        memory: unsigned(row.get(5)?),
        private_memory: row.get::<_, Option<i64>>(6)?.map(unsigned),
        disk_read_rate: row.get(7)?,
        disk_write_rate: row.get(8)?,
        gpu: row.get(9)?,
        gpu_memory: row.get::<_, Option<i64>>(10)?.map(unsigned),
        received_rate: row.get(11)?,
        transmitted_rate: row.get(12)?,
    })
}
