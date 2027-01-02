use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use slothbar_core::activity::ActivitySample;
use slothbar_core::layout::Metric;
use slothbar_core::sample::{ConnectionState, InterfaceKind, Outage, OutageEnd};
use slothbar_core::speed::{SpeedTestResult, SpeedTestTrigger};
use slothbar_core::{SessionId, SourceId};
use slothbar_notifications::AlertKey;

use crate::{StorageError, recovery, schema};

/// Traffic of one source during one minute of one session.
#[derive(Clone, Debug, PartialEq)]
pub struct TrafficMinute {
    /// The run that measured it.
    pub session: SessionId,
    /// Stable source identity.
    pub source: SourceId,
    /// Display name when it was measured.
    pub name: String,
    /// What kind of adapter it was when it was measured.
    pub kind: InterfaceKind,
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

/// A measured value whose history is saved.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MetricKey {
    /// A headline metric.
    Metric(Metric),
    /// Utilization of one graphics processor.
    Gpu(SourceId),
}

impl MetricKey {
    /// The stored name. Never change one: saved history refers to it.
    pub(crate) fn name(&self) -> Cow<'static, str> {
        match self {
            Self::Metric(metric) => metric_name(*metric).into(),
            Self::Gpu(device) => format!("gpu {device}").into(),
        }
    }
}

impl From<Metric> for MetricKey {
    fn from(metric: Metric) -> Self {
        Self::Metric(metric)
    }
}

/// One metric during one minute of one session.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MetricMinute {
    pub session: SessionId,
    pub metric: MetricKey,
    pub minute: i64,
    /// Value multiplied by the milliseconds it was observed for.
    pub area: f64,
    pub observed: Duration,
    pub low: f64,
    pub high: f64,
}

/// What a program read and wrote in a part of a quarter of an hour. It is added to what is saved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProgramUse {
    /// Quarters of an hour since the Unix epoch.
    pub quarter: i64,
    pub name: Arc<str>,
    pub read: u64,
    pub written: u64,
}

/// What a recorded stretch of time means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpanKind {
    /// Network traffic was measured.
    Traffic,
    /// The computer was asleep or off, so there was no traffic.
    Off,
    /// The busiest applications were recorded.
    Applications,
    /// The internet connection was checked.
    Quality,
    /// Disk use per program was recorded.
    Programs,
}

impl SpanKind {
    pub(crate) const fn code(self) -> i64 {
        match self {
            Self::Traffic => 1,
            Self::Off => 2,
            Self::Applications => 3,
            Self::Quality => 4,
            Self::Programs => 5,
        }
    }
}

/// A half-open stretch of time in UTC milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    /// Its meaning.
    pub kind: SpanKind,
    /// The first millisecond.
    pub start: i64,
    /// The first millisecond after it.
    pub end: i64,
}

/// Everything written together.
#[derive(Debug, Default)]
pub(crate) struct Batch {
    pub traffic: Vec<TrafficMinute>,
    pub metrics: Vec<MetricMinute>,
    pub activity: Vec<(SessionId, ActivitySample)>,
    pub programs: Vec<ProgramUse>,
    pub disks: Vec<slothbar_core::disk::DiskDay>,
    pub spans: Vec<Span>,
    pub outages: Vec<Outage>,
    pub speed_tests: Vec<SpeedTestResult>,
    pub state: Vec<(&'static str, i64)>,
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.traffic.is_empty()
            && self.metrics.is_empty()
            && self.activity.is_empty()
            && self.programs.is_empty()
            && self.disks.is_empty()
            && self.spans.is_empty()
            && self.outages.is_empty()
            && self.speed_tests.is_empty()
    }
}

/// The history database.
pub struct History {
    pub(crate) connection: Connection,
    pub(crate) path: Option<PathBuf>,
}

impl History {
    /// Opens or creates the database and applies migrations. A database from an earlier version
    /// is backed up first.
    ///
    /// # Errors
    ///
    /// Returns an error when it cannot be opened, or was written by a newer version.
    pub fn open(path: &Path) -> Result<Self, StorageError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        Self::prepare(connection, Some(path.to_owned()))
    }

    /// Opens an existing database for queries. It can be used while another connection records,
    /// and never changes the file.
    ///
    /// # Errors
    ///
    /// Returns an error when it does not exist or was written by another version.
    pub fn open_read_only(path: &Path) -> Result<Self, StorageError> {
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        connection.busy_timeout(Duration::from_secs(2))?;
        let found = schema::check(&connection)?;
        if found < schema::supported() {
            return Err(StorageError::OlderSchema);
        }
        Ok(Self {
            connection,
            path: Some(path.to_owned()),
        })
    }

    /// Creates a database that disappears when dropped.
    ///
    /// # Errors
    ///
    /// Returns an error when SQLite cannot allocate it.
    pub fn in_memory() -> Result<Self, StorageError> {
        Self::prepare(Connection::open_in_memory()?, None)
    }

    fn prepare(mut connection: Connection, path: Option<PathBuf>) -> Result<Self, StorageError> {
        connection.busy_timeout(Duration::from_secs(2))?;
        // Check the version before changing anything, including the journal mode.
        let found = schema::check(&connection)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        connection.pragma_update(None, "foreign_keys", true)?;
        // Return the space of a large transaction instead of keeping it in the log file.
        connection.pragma_update(None, "journal_size_limit", 1 << 20)?;
        if let Some(path) = &path
            && found > 0
            && found < schema::supported()
        {
            recovery::back_up_to(&connection, &recovery::migration_backup(path, found))?;
        }
        schema::migrate(&mut connection)?;
        Ok(Self { connection, path })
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
        self.write(&Batch {
            traffic: minutes.to_vec(),
            ..Batch::default()
        })
    }

    /// Writes everything or nothing.
    pub(crate) fn write(&mut self, batch: &Batch) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        write_traffic(&transaction, &batch.traffic)?;
        write_metrics(&transaction, &batch.metrics)?;
        write_activity(&transaction, &batch.activity)?;
        write_programs(&transaction, &batch.programs)?;
        crate::disks::write(&transaction, &batch.disks)?;
        {
            let mut span = transaction.prepare_cached(
                // A stretch only grows. One that was cut short by a deletion can start where a
                // longer one does.
                "INSERT INTO span (kind, start_ms, end_ms) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO UPDATE SET end_ms = max(end_ms, excluded.end_ms)",
            )?;
            for row in &batch.spans {
                span.execute(params![row.kind.code(), row.start, row.end])?;
            }
            let mut outage = transaction.prepare_cached(
                "INSERT OR REPLACE INTO outage (started_ms, until_ms, cause, ending)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for row in &batch.outages {
                outage.execute(params![
                    row.started_at,
                    row.until,
                    cause_name(row.cause),
                    ending_name(row.end)
                ])?;
            }
            let mut speed_test = transaction.prepare_cached(
                "INSERT OR REPLACE INTO speed_test
                 (finished_ms, scheduled, server, download, upload, latency_ms,
                  received, transmitted, limited)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for row in &batch.speed_tests {
                speed_test.execute(params![
                    row.finished_at,
                    row.trigger == SpeedTestTrigger::Scheduled,
                    row.server,
                    row.download.value(),
                    row.upload.value(),
                    row.latency_millis.value(),
                    integer(row.received)?,
                    integer(row.transmitted)?,
                    row.limited,
                ])?;
            }
        }
        for (key, value) in &batch.state {
            set_state(&transaction, key, *value)?;
        }
        transaction.commit()?;
        Ok(())
    }

    /// Notes that nobody saw the end of outages that an earlier run left open.
    pub(crate) fn close_outages(&self) -> Result<(), StorageError> {
        self.connection.execute(
            "UPDATE outage SET ending = ?1 WHERE ending = ?2",
            [
                ending_name(OutageEnd::Unknown),
                ending_name(OutageEnd::Ongoing),
            ],
        )?;
        Ok(())
    }

    /// Reads a remembered number.
    pub(crate) fn state(&self, key: &str) -> Result<Option<i64>, StorageError> {
        Ok(self
            .connection
            .prepare_cached("SELECT value FROM state WHERE key = ?1")?
            .query_row([key], |row| row.get(0))
            .optional()?)
    }

    pub(crate) fn remember(&self, key: &str, value: i64) -> Result<(), StorageError> {
        set_state(&self.connection, key, value)
    }

    /// The end of the last period for which scheduled reports were written, in UTC milliseconds.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn reported_until(&self) -> Result<Option<i64>, StorageError> {
        self.state("reported_until")
    }

    /// Whether an alert was already delivered.
    ///
    /// # Errors
    ///
    /// Returns an error when the query fails.
    pub fn alert_delivered(&self, key: &AlertKey) -> Result<bool, StorageError> {
        Ok(self
            .connection
            .prepare_cached(
                "SELECT 1 FROM alert
                 WHERE rule = ?1 AND source = ?2 AND period_start = ?3 AND threshold = ?4",
            )?
            .exists(params![
                key.rule,
                key.source.as_ref().map_or("", SourceId::as_str),
                key.period_start,
                key.threshold
            ])?)
    }

    pub(crate) fn set_reported_until(&self, until: i64) -> Result<(), StorageError> {
        self.remember("reported_until", until)
    }

    /// Every alert that was delivered.
    pub(crate) fn alerts(&self) -> Result<Vec<AlertKey>, StorageError> {
        self.connection
            .prepare("SELECT rule, source, period_start, threshold FROM alert")?
            .query_map([], |row| {
                let source: String = row.get(1)?;
                Ok(AlertKey {
                    rule: row.get(0)?,
                    source: (!source.is_empty()).then(|| SourceId::new(source)),
                    period_start: row.get(2)?,
                    threshold: row.get(3)?,
                })
            })?
            .map(|key| Ok(key?))
            .collect()
    }

    pub(crate) fn remember_alerts(&mut self, keys: &[AlertKey]) -> Result<(), StorageError> {
        let transaction = self.connection.transaction()?;
        {
            let mut insert = transaction.prepare_cached(
                "INSERT OR IGNORE INTO alert (rule, source, period_start, threshold)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for key in keys {
                insert.execute(params![
                    key.rule,
                    key.source.as_ref().map_or("", SourceId::as_str),
                    key.period_start,
                    key.threshold
                ])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }
}

fn set_state(connection: &Connection, key: &str, value: i64) -> Result<(), StorageError> {
    connection
        .prepare_cached("INSERT OR REPLACE INTO state (key, value) VALUES (?1, ?2)")?
        .execute(params![key, value])?;
    Ok(())
}

fn integer(value: u64) -> Result<i64, StorageError> {
    i64::try_from(value).map_err(|_| StorageError::OutOfRange)
}

fn duration_millis(value: Duration) -> Result<i64, StorageError> {
    i64::try_from(value.as_millis()).map_err(|_| StorageError::OutOfRange)
}

fn write_traffic(
    transaction: &Transaction<'_>,
    rows: &[TrafficMinute],
) -> Result<(), StorageError> {
    let mut source = transaction.prepare_cached(
        "INSERT INTO source (key, name, kind) VALUES (?1, ?2, ?3)
         ON CONFLICT (key) DO UPDATE SET name = excluded.name, kind = excluded.kind
         RETURNING id",
    )?;
    let mut minute = transaction.prepare_cached(
        "INSERT OR REPLACE INTO traffic_minute
         (source_id, minute, session, received, transmitted, observed_ms,
          peak_received, peak_transmitted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    )?;
    for row in rows {
        let id: i64 = source.query_row(
            params![row.source.as_str(), row.name, kind_name(row.kind)],
            |result| result.get(0),
        )?;
        minute.execute(params![
            id,
            row.minute,
            row.session.0,
            integer(row.received)?,
            integer(row.transmitted)?,
            duration_millis(row.observed)?,
            row.peak_received,
            row.peak_transmitted,
        ])?;
    }
    Ok(())
}

fn write_metrics(transaction: &Transaction<'_>, rows: &[MetricMinute]) -> Result<(), StorageError> {
    let mut insert = transaction.prepare_cached(
        "INSERT OR REPLACE INTO metric_minute
         (metric, minute, session, area, observed_ms, low, high)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?;
    for row in rows {
        insert.execute(params![
            row.metric.name(),
            row.minute,
            row.session.0,
            row.area,
            duration_millis(row.observed)?,
            row.low,
            row.high,
        ])?;
    }
    Ok(())
}

fn write_activity(
    transaction: &Transaction<'_>,
    samples: &[(SessionId, ActivitySample)],
) -> Result<(), StorageError> {
    let mut clear = transaction
        .prepare_cached("DELETE FROM process_minute WHERE minute = ?1 AND session = ?2")?;
    let mut summary = transaction.prepare_cached(
        "INSERT OR REPLACE INTO process_minute_summary
         (minute, session, at_ms, covers_ms, omitted, omitted_cpu)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    let mut process = transaction.prepare_cached(
        "INSERT INTO process (pid, start, started_at, name, parent_pid)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (pid, start, started_at, name) DO UPDATE SET parent_pid = excluded.parent_pid
         RETURNING id",
    )?;
    let mut insert = transaction.prepare_cached(
        "INSERT INTO process_minute
         (minute, session, process_id, cpu, memory, private_memory, disk_read, disk_write, gpu, gpu_memory,
          received, transmitted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;
    for (session, sample) in samples {
        let minute = sample.at.unix_millis.div_euclid(60_000);
        // The busiest processes can differ from those written earlier for the same minute.
        clear.execute(params![minute, session.0])?;
        summary.execute(params![
            minute,
            session.0,
            sample.at.unix_millis,
            duration_millis(sample.covers)?,
            i64::try_from(sample.omitted.processes).unwrap_or(i64::MAX),
            f64::from(sample.omitted.cpu),
        ])?;
        for row in &sample.rows {
            let id: i64 = process.query_row(
                params![
                    row.process.pid,
                    integer(row.process.start)?,
                    integer(row.started_at.unwrap_or(0))?,
                    &*row.name,
                    row.parent_pid
                ],
                |result| result.get(0),
            )?;
            insert.execute(params![
                minute,
                session.0,
                id,
                row.cpu,
                integer(row.memory)?,
                row.private_memory.map(integer).transpose()?,
                row.disk_read_rate,
                row.disk_write_rate,
                row.gpu,
                row.gpu_memory.map(integer).transpose()?,
                row.received_rate,
                row.transmitted_rate,
            ])?;
        }
    }
    Ok(())
}

fn write_programs(transaction: &Transaction<'_>, rows: &[ProgramUse]) -> Result<(), StorageError> {
    let mut program = transaction.prepare_cached(
        "INSERT INTO program (name) VALUES (?1)
         ON CONFLICT (name) DO UPDATE SET name = excluded.name RETURNING id",
    )?;
    let mut add = transaction.prepare_cached(
        "INSERT INTO program_disk_quarter (quarter, program_id, read, written)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO UPDATE SET
            read = read + excluded.read, written = written + excluded.written",
    )?;
    for row in rows {
        let id: i64 = program.query_row([&*row.name], |result| result.get(0))?;
        add.execute(params![
            row.quarter,
            id,
            integer(row.read)?,
            integer(row.written)?
        ])?;
    }
    Ok(())
}

const fn metric_name(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "cpu",
        Metric::Gpu => "gpu",
        Metric::Memory => "memory",
        Metric::Download => "download",
        Metric::Upload => "upload",
        Metric::Disk => "disk",
        Metric::Temperature => "temperature",
        Metric::Battery => "battery",
        Metric::Latency => "latency",
        Metric::Quota => "quota",
        Metric::Clock => "clock",
    }
}

const KINDS: [(InterfaceKind, &str); 7] = [
    (InterfaceKind::Ethernet, "ethernet"),
    (InterfaceKind::WiFi, "wifi"),
    (InterfaceKind::Mobile, "mobile"),
    (InterfaceKind::Vpn, "vpn"),
    (InterfaceKind::Virtual, "virtual"),
    (InterfaceKind::Loopback, "loopback"),
    (InterfaceKind::Unknown, "unknown"),
];

fn kind_name(kind: InterfaceKind) -> &'static str {
    KINDS
        .iter()
        .find(|(known, _)| *known == kind)
        .map_or("unknown", |(_, name)| name)
}

pub(crate) fn parse_kind(name: &str) -> InterfaceKind {
    KINDS
        .iter()
        .find(|(_, known)| *known == name)
        .map_or(InterfaceKind::Unknown, |(kind, _)| *kind)
}

const CAUSES: [(ConnectionState, &str); 7] = [
    (ConnectionState::Online, "online"),
    (ConnectionState::LocalDown, "local_down"),
    (ConnectionState::GatewayUnreachable, "gateway_unreachable"),
    (ConnectionState::DnsFailure, "dns_failure"),
    (ConnectionState::EndpointFailure, "endpoint_failure"),
    (ConnectionState::Offline, "offline"),
    (ConnectionState::Uncertain, "uncertain"),
];

fn cause_name(cause: ConnectionState) -> &'static str {
    CAUSES
        .iter()
        .find(|(known, _)| *known == cause)
        .map_or("uncertain", |(_, name)| name)
}

pub(crate) fn parse_cause(name: &str) -> ConnectionState {
    CAUSES
        .iter()
        .find(|(_, known)| *known == name)
        .map_or(ConnectionState::Uncertain, |(cause, _)| *cause)
}

const fn ending_name(end: OutageEnd) -> &'static str {
    match end {
        OutageEnd::Ongoing => "ongoing",
        OutageEnd::Recovered => "recovered",
        OutageEnd::Unknown => "unknown",
    }
}

pub(crate) fn parse_ending(name: &str) -> OutageEnd {
    match name {
        "ongoing" => OutageEnd::Ongoing,
        "recovered" => OutageEnd::Recovered,
        _ => OutageEnd::Unknown,
    }
}
