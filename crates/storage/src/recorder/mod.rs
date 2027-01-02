mod applications;
mod programs;
mod spans;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use slothbar_core::activity::ActivitySample;
use slothbar_core::engine::metric_values;
use slothbar_core::sample::{InterfaceSample, Outage};
use slothbar_core::speed::SpeedTestResult;
use slothbar_core::units::bytes_per_second;
use slothbar_core::usage::Retention;
use slothbar_core::{
    CounterStep, ObservationSink, Payload, SessionId, SinkError, SourceId, Timestamp, Topic,
    Update, Uptime,
};
use slothbar_notifications::{AlertKey, Ledger};

use crate::history::{Batch, MetricKey, MetricMinute};
use crate::{DeleteScope, History, SpanKind, StorageError, StorageSize, TrafficMinute, recovery};
use applications::ApplicationMinute;
use programs::Programs;
use spans::{MAX_GAP, Seen, SpanTracker, off_between};

/// Unwritten traffic rows kept while the disk is failing: a day for ten adapters.
const MAX_PENDING: usize = 10 * 24 * 60;
/// Unwritten application minutes kept while the disk is failing.
const MAX_PENDING_ACTIVITY: usize = 60;
/// No adapter reaches this many bytes per second. A faster one is a driver error, and counting it
/// would spoil a plan for the rest of its period.
const MAX_PLAUSIBLE_RATE: f64 = 1e12;
/// How long recording must run before old history is moved or deleted, and how long between runs.
/// The delay keeps a clock that is briefly wrong after start from expiring everything.
const MAINTENANCE_DELAY: Duration = Duration::from_secs(10 * 60);
const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(60 * 60);
const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;
/// A clock this many milliseconds from the previous maintenance may be wrong. Traffic and metrics
/// are not moved or deleted until it was seen there on several days, each at most
/// [`PLAUSIBLE_BREAK`] days after the one before. Those are days of use and not hours, because some
/// computers are used for an hour a week.
const PLAUSIBLE_CLOCK_STEP: u64 = 3 * DAY_MILLIS.unsigned_abs();
const PLAUSIBLE_BREAK: i64 = 60;
const DAYS_UNTIL_TRUSTED: i64 = 3;

const LAST_SEEN: &str = "last_seen";
const LAST_AWAKE: &str = "last_awake";
const TRUSTED_CLOCK: &str = "trusted_clock";
const DOUBTED_CLOCK: &str = "doubted_clock";
const DOUBTED_DAYS: &str = "doubted_days";

/// What to record besides traffic totals, and for how long to keep it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecorderOptions {
    /// How long each level of detail is kept.
    pub retention: Retention,
    /// Whether to save the busiest applications of each minute. Only with the user's consent.
    pub applications: bool,
    /// Whether to add up what each program reads and writes. Only with the user's consent.
    pub disk_use: bool,
    /// Whether to retain health reports for disk history and warnings.
    pub disk_health: bool,
}

/// Traffic of one adapter since the application started.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionTraffic {
    /// Stable source identity.
    pub source: SourceId,
    /// Display name.
    pub name: String,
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
}

type ReadUptime = Box<dyn Fn() -> Option<Uptime> + Send>;

/// Records measurements in the history database, and writes once per minute.
///
/// Add one clone to the engine as a sink, and keep another to delete history, restore a backup or
/// change what is recorded. All changes to the database go through here.
///
/// An interval counts towards the minute in which it ended. The current minute is written at
/// shutdown and replaced by its final total if the same session continues.
#[derive(Clone)]
pub struct Recorder(Arc<Mutex<State>>);

struct Pending<T> {
    row: T,
    /// Whether the database does not have the latest version.
    dirty: bool,
}

type Rows<K, T> = BTreeMap<(i64, SessionId, K), Pending<T>>;

pub(crate) struct State {
    pub(crate) history: History,
    options: RecorderOptions,
    session: SessionId,
    uptime: ReadUptime,

    traffic: Rows<SourceId, TrafficMinute>,
    metrics: Rows<MetricKey, MetricMinute>,
    activity: Vec<(SessionId, ActivitySample)>,
    session_traffic: BTreeMap<SourceId, SessionTraffic>,

    applications: ApplicationMinute,
    programs: Programs,
    disks: Vec<slothbar_core::disk::DiskDay>,
    program_spans: SpanTracker,
    traffic_spans: SpanTracker,
    application_spans: SpanTracker,
    seen: Option<Seen>,
    metric_seen: BTreeMap<MetricKey, Timestamp>,
    quality_spans: SpanTracker,
    /// The latest outages, by when they started.
    outages: BTreeMap<i64, Pending<Outage>>,
    /// Outages that started earlier were deleted. The collector still lists them.
    outages_from: i64,
    /// Speed tests that are not written yet.
    speed_tests: Vec<SpeedTestResult>,

    minute: Option<i64>,
    /// Rows of earlier minutes have left memory. Writing to them again needs a new session key.
    closed_before: i64,
    first_update: Option<Duration>,
    maintained_at: Option<Duration>,
    /// Whether old history stays as it is, because the user's choice is not known.
    keeps_everything: bool,
    /// Why the latest write failed. Reported until one succeeds.
    failure: Option<String>,
}

impl Recorder {
    /// Creates a recorder that saves traffic and metrics. `session` must differ between runs.
    #[must_use]
    pub fn new(history: History, session: SessionId) -> Self {
        Self::with_options(history, session, RecorderOptions::default(), || None)
    }

    /// Creates a recorder.
    ///
    /// `uptime` returns how long the computer has been running, or `None` if that is unknown. It
    /// tells sleep apart from time when `SlothBar` was not running. It is called about once a
    /// second and must return at once.
    #[must_use]
    pub fn with_options(
        history: History,
        session: SessionId,
        options: RecorderOptions,
        uptime: impl Fn() -> Option<Uptime> + Send + 'static,
    ) -> Self {
        // They can contain what was meant to expire. Only the recorder's process writes copies, and
        // it starts here.
        if let Some(path) = &history.path
            && let Err(error) = recovery::remove_unfinished_copies(path)
        {
            tracing::warn!(%error, "an unfinished copy of the history stays");
        }
        if let Err(error) = history.close_outages() {
            tracing::warn!(%error, "outages of an earlier run stay open");
        }
        let number = |key| history.state(key).ok().flatten();
        let seen = number(LAST_SEEN).map(|at| Seen {
            at,
            awake: number(LAST_AWAKE)
                .and_then(|millis| u64::try_from(millis).ok())
                .map(Duration::from_millis),
            total: None,
        });
        Self(Arc::new(Mutex::new(State {
            history,
            options,
            session,
            uptime: Box::new(uptime),
            traffic: BTreeMap::new(),
            metrics: BTreeMap::new(),
            activity: Vec::new(),
            session_traffic: BTreeMap::new(),
            applications: ApplicationMinute::new(),
            programs: Programs::default(),
            disks: Vec::new(),
            program_spans: SpanTracker::default(),
            traffic_spans: SpanTracker::default(),
            application_spans: SpanTracker::default(),
            seen,
            metric_seen: BTreeMap::new(),
            quality_spans: SpanTracker::default(),
            outages: BTreeMap::new(),
            outages_from: i64::MIN,
            speed_tests: Vec::new(),
            minute: None,
            closed_before: i64::MIN,
            first_update: None,
            maintained_at: None,
            keeps_everything: false,
            failure: None,
        })))
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what is recorded from now on. History that is already saved stays until its
    /// retention ends.
    pub fn set_options(&self, options: RecorderOptions) {
        let mut state = self.state();
        if state.options.applications != options.applications {
            state.applications = ApplicationMinute::new();
        }
        if state.options.disk_use && !options.disk_use {
            // What was added up so far was measured with consent, so it is still saved.
            state.programs.pause();
        }
        state.options = options;
    }

    /// Whether to leave old history as it is, whatever [`RecorderOptions::retention`] says. Use it
    /// while the user's settings cannot be read, because the defaults may keep less than the user
    /// wants.
    pub fn keep_everything(&self, keep: bool) {
        self.state().keeps_everything = keep;
    }

    /// Writes all pending rows, including the current minute.
    ///
    /// # Errors
    ///
    /// Returns an error when the write fails. The rows stay pending.
    pub fn write(&self) -> Result<(), StorageError> {
        self.state().write_before(i64::MAX)
    }

    /// Saves the result of a speed test.
    ///
    /// # Errors
    ///
    /// Returns an error when the write fails. The result stays pending and is written with the
    /// next measurements.
    pub fn save_speed_test(&self, result: &SpeedTestResult) -> Result<(), StorageError> {
        let mut state = self.state();
        state.speed_tests.push(result.clone());
        let batch = Batch {
            speed_tests: state.speed_tests.clone(),
            ..Batch::default()
        };
        state.history.write(&batch)?;
        state.speed_tests.clear();
        Ok(())
    }

    /// Runs `query` on the database that is being written. Recording waits meanwhile, so use
    /// [`History::open_read_only`] for anything that takes long.
    pub fn with_history<R>(&self, query: impl FnOnce(&History) -> R) -> R {
        query(&self.state().history)
    }

    /// Traffic per adapter since the application started.
    #[must_use]
    pub fn session_traffic(&self) -> Vec<SessionTraffic> {
        self.state().session_traffic.values().cloned().collect()
    }

    /// Deletes history, including the part that is not written yet and every backup, because
    /// backups contain it too. This cannot be undone: show
    /// [`History::preview_deletion`] and ask first.
    ///
    /// # Errors
    ///
    /// Returns an error when the deletion fails.
    pub fn delete(&self, scope: &DeleteScope) -> Result<(), StorageError> {
        let mut state = self.state();
        state.history.delete(scope)?;
        state.forget(scope);
        Ok(())
    }

    /// Replaces the saved history with the last backup. Measurements that are not written yet
    /// are kept, and the replaced history stays available in a separate copy.
    ///
    /// # Errors
    ///
    /// Returns an error when there is no good backup. History is then unchanged.
    pub fn restore_backup(&self) -> Result<(), StorageError> {
        let mut state = self.state();
        state.history.restore()?;
        // Rows of the current session were replaced too, so write them again.
        for pending in state.traffic.values_mut() {
            pending.dirty = true;
        }
        for pending in state.metrics.values_mut() {
            pending.dirty = true;
        }
        for pending in state.outages.values_mut() {
            pending.dirty = true;
        }
        Ok(())
    }

    /// Remembers that scheduled reports were written for every period that ended by `until`.
    ///
    /// # Errors
    ///
    /// Returns an error when the write fails.
    pub fn set_reported_until(&self, until: i64) -> Result<(), StorageError> {
        self.state().history.set_reported_until(until)
    }

    /// The disk space in use.
    #[must_use]
    pub fn size(&self) -> StorageSize {
        self.state().history.size()
    }
}

impl Ledger for Recorder {
    fn contains(&self, key: &AlertKey) -> Result<bool, String> {
        self.state()
            .history
            .alert_delivered(key)
            .map_err(|error| error.to_string())
    }

    fn insert(&mut self, keys: &[AlertKey]) -> Result<(), String> {
        self.state()
            .history
            .remember_alerts(keys)
            .map_err(|error| error.to_string())
    }
}

impl ObservationSink for Recorder {
    fn observe(&mut self, update: &Update) -> Result<(), SinkError> {
        let mut state = self.state();
        state.observe(update);
        state
            .failure
            .clone()
            .map_or(Ok(()), |error| Err(SinkError(error)))
    }

    fn flush(&mut self) -> Result<(), SinkError> {
        self.write().map_err(|error| SinkError(error.to_string()))
    }
}

impl State {
    fn observe(&mut self, update: &Update) {
        let minute = update.at.unix_millis.div_euclid(60_000);
        // A slow collector can be one minute behind, but not more.
        let behind = |current: i64| minute < current.saturating_sub(1);
        if minute < self.closed_before || self.minute.is_some_and(behind) {
            // The wall clock moved back. A new key stops this minute from replacing one that was
            // already written. Nothing more is added under the old key, so all of it is written
            // with the next minute.
            self.session.0 += 1;
            self.closed_before = i64::MIN;
            self.minute = None;
        }
        // Finish the previous minute before anything is added to the new one. Collectors run in
        // parallel, so a slow one can still add to the previous minute afterwards.
        if self.minute.is_none_or(|current| minute > current)
            && self.minute.replace(minute).is_some()
        {
            let result = self
                .write_before(minute)
                .and_then(|()| self.maintain(update.at));
            self.limit_pending();
            self.failure = result.err().map(|error| error.to_string());
        }
        self.first_update.get_or_insert(update.at.monotonic);

        if let Ok(Payload::Network(network)) = &update.result {
            self.see(update.at);
            for interface in &network.interfaces {
                self.add_traffic(minute, interface);
            }
        }
        if let Ok(payload) = &update.result {
            let mut add = |key, value| {
                add_metric(
                    &mut self.metrics,
                    &mut self.metric_seen,
                    (minute, self.session, key),
                    update.at,
                    value,
                );
            };
            metric_values(payload, |metric, value| add(metric.into(), value));
            if let Payload::Gpu(gpu) = payload {
                for device in &gpu.devices {
                    if let Some(value) = device.utilization.value() {
                        add(MetricKey::Gpu(device.id.clone()), f64::from(*value));
                    }
                }
            }
        }
        if let Ok(Payload::Quality(quality)) = &update.result {
            self.quality_spans
                .observe(SpanKind::Quality, update.at.unix_millis);
            self.note_outages(&quality.outages);
        }
        if self.options.disk_health
            && let Ok(Payload::DiskHealth(sample)) = &update.result
        {
            self.disks.extend(
                sample
                    .disks
                    .iter()
                    .filter_map(|d| d.daily(update.at.unix_millis)),
            );
        }
        if self.options.disk_use && self.programs.observe(update) {
            self.program_spans
                .observe(SpanKind::Programs, update.at.unix_millis);
        }
        if self.options.applications {
            if update.topic == Topic::Processes && self.applications.is_over(update.at) {
                self.finish_applications();
            }
            if self.applications.observe(update) {
                self.application_spans
                    .observe(SpanKind::Applications, update.at.unix_millis);
            }
        }
    }

    /// Keeps the outages that are new or changed, to write them with the next minute.
    fn note_outages(&mut self, latest: &[Outage]) {
        self.outages.retain(|start, pending| {
            pending.dirty || latest.iter().any(|outage| outage.started_at == *start)
        });
        for outage in latest {
            if outage.started_at < self.outages_from
                || self
                    .outages
                    .get(&outage.started_at)
                    .is_some_and(|known| known.row == *outage)
            {
                continue;
            }
            self.outages.insert(
                outage.started_at,
                Pending {
                    row: *outage,
                    dirty: true,
                },
            );
        }
    }

    /// Notes that traffic was measured, and whether the computer was off before.
    fn see(&mut self, now: Timestamp) {
        let at = now.unix_millis;
        let uptime = (self.uptime)();
        if let Some(seen) = self.seen
            && at.saturating_sub(seen.at) > i64::try_from(MAX_GAP.as_millis()).unwrap_or(i64::MAX)
            && let Some(off) = off_between(seen, now, uptime)
        {
            self.traffic_spans.add(off);
        }
        self.traffic_spans.observe(SpanKind::Traffic, at);
        self.seen = Some(Seen {
            at,
            awake: uptime.map(|uptime| uptime.awake),
            total: uptime.map(|uptime| uptime.total),
        });
    }

    fn add_traffic(&mut self, minute: i64, interface: &InterfaceSample) {
        let count = |step| match step {
            CounterStep::Delta { amount, elapsed }
                if bytes_per_second(amount, elapsed)
                    .is_some_and(|rate| rate <= MAX_PLAUSIBLE_RATE) =>
            {
                Some((amount, elapsed))
            }
            _ => None,
        };
        let (received, transmitted) = (count(interface.received), count(interface.transmitted));
        let moved = |step: Option<(u64, Duration)>| step.is_some_and(|(amount, _)| amount > 0);
        if received.is_none() && transmitted.is_none() {
            return;
        }
        // Windows lists many adapters that are never connected. They would fill the database.
        if interface.connected.value() == Some(&false) && !moved(received) && !moved(transmitted) {
            return;
        }
        let pending = self
            .traffic
            .entry((minute, self.session, interface.id.clone()))
            .or_insert_with(|| Pending {
                row: TrafficMinute {
                    session: self.session,
                    source: interface.id.clone(),
                    name: interface.name.clone(),
                    kind: interface.kind,
                    minute,
                    received: 0,
                    transmitted: 0,
                    observed: Duration::ZERO,
                    peak_received: 0.0,
                    peak_transmitted: 0.0,
                },
                dirty: true,
            });
        pending.dirty = true;
        let row = &mut pending.row;
        row.name.clone_from(&interface.name);
        row.kind = interface.kind;
        let total = self
            .session_traffic
            .entry(interface.id.clone())
            .or_insert_with(|| SessionTraffic {
                source: interface.id.clone(),
                name: String::new(),
                received: 0,
                transmitted: 0,
                observed: Duration::ZERO,
                peak_received: 0.0,
                peak_transmitted: 0.0,
            });
        total.name.clone_from(&interface.name);

        let mut observed = Duration::ZERO;
        for (step, bytes, session_bytes, peak, session_peak) in [
            (
                received,
                &mut row.received,
                &mut total.received,
                &mut row.peak_received,
                &mut total.peak_received,
            ),
            (
                transmitted,
                &mut row.transmitted,
                &mut total.transmitted,
                &mut row.peak_transmitted,
                &mut total.peak_transmitted,
            ),
        ] {
            if let Some((amount, elapsed)) = step {
                *bytes = bytes.saturating_add(amount);
                *session_bytes = session_bytes.saturating_add(amount);
                let rate = bytes_per_second(amount, elapsed).unwrap_or(0.0);
                *peak = peak.max(rate);
                *session_peak = session_peak.max(rate);
                observed = observed.max(elapsed);
            }
        }
        row.observed += observed;
        total.observed += observed;
    }

    /// Moves what is left of the finished minute to the rows to write.
    fn finish_applications(&mut self) {
        if let Some(sample) = self.applications.unwritten() {
            self.activity.push((self.session, sample));
        }
        self.applications.restart();
    }

    fn write_before(&mut self, minute: i64) -> Result<(), StorageError> {
        fn rows<K, T: Clone>(rows: &Rows<K, T>, before: i64, current: SessionId) -> Vec<T> {
            rows.iter()
                .filter(|((minute, session, _), pending)| {
                    pending.dirty && (*minute < before || *session != current)
                })
                .map(|(_, pending)| pending.row.clone())
                .collect()
        }
        let mut activity = self.activity.clone();
        activity.extend(
            self.applications
                .unwritten()
                .map(|sample| (self.session, sample)),
        );
        let mut batch = Batch {
            traffic: rows(&self.traffic, minute, self.session),
            metrics: rows(&self.metrics, minute, self.session),
            activity,
            programs: self.programs.unwritten(),
            disks: self.disks.clone(),
            spans: self.traffic_spans.to_write(),
            outages: self
                .outages
                .values()
                .filter(|pending| pending.dirty)
                .map(|pending| pending.row)
                .collect(),
            speed_tests: self.speed_tests.clone(),
            state: Vec::new(),
        };
        batch.spans.extend(self.application_spans.to_write());
        batch.spans.extend(self.quality_spans.to_write());
        batch.spans.extend(self.program_spans.to_write());
        if batch.is_empty() {
            return Ok(());
        }
        if let Some(seen) = self.seen {
            batch.state.push((LAST_SEEN, seen.at));
            let awake = seen
                .awake
                .and_then(|awake| i64::try_from(awake.as_millis()).ok());
            // A negative number stands for unknown.
            batch.state.push((LAST_AWAKE, awake.unwrap_or(-1)));
        }
        self.history.write(&batch)?;
        self.disks.clear();

        self.activity.clear();
        self.applications.written();
        self.traffic_spans.written();
        self.application_spans.written();
        self.quality_spans.written();
        self.programs.written();
        self.program_spans.written();
        self.speed_tests.clear();
        for pending in self.outages.values_mut() {
            pending.dirty = false;
        }
        // Keep the previous minute too, because a slow collector can still add to it.
        let keep_from = self.minute.unwrap_or(minute).saturating_sub(1);
        let session = self.session;
        self.closed_before = self.closed_before.max(keep_from);
        clean(&mut self.traffic, minute, keep_from, session);
        clean(&mut self.metrics, minute, keep_from, session);
        Ok(())
    }

    /// Bounds memory while the disk is failing, by dropping the oldest rows.
    fn limit_pending(&mut self) {
        while self.traffic.len() > MAX_PENDING {
            if let Some(((minute, ..), _)) = self.traffic.pop_first() {
                self.closed_before = self.closed_before.max(minute + 1);
            }
        }
        while self.metrics.len() > MAX_PENDING {
            if let Some(((minute, ..), _)) = self.metrics.pop_first() {
                self.closed_before = self.closed_before.max(minute + 1);
            }
        }
        while self.outages.len() > MAX_PENDING {
            self.outages.pop_first();
        }
        let excess = self.disks.len().saturating_sub(MAX_PENDING);
        self.disks.drain(..excess);
        let excess = self.speed_tests.len().saturating_sub(MAX_PENDING);
        self.speed_tests.drain(..excess);
        let excess = self.activity.len().saturating_sub(MAX_PENDING_ACTIVITY);
        self.activity.drain(..excess);
    }

    fn maintain(&mut self, now: Timestamp) -> Result<(), StorageError> {
        let since = |then: Option<Duration>| then.map(|then| now.monotonic.saturating_sub(then));
        let due = match since(self.maintained_at) {
            Some(passed) => passed >= MAINTENANCE_INTERVAL,
            None => since(self.first_update).is_some_and(|passed| passed >= MAINTENANCE_DELAY),
        };
        if due && !self.keeps_everything {
            self.maintained_at = Some(now.monotonic);
            // Which programs ran is private, so it goes on time even if the clock may be wrong.
            self.history
                .expire_applications(now.unix_millis, self.options.retention)?;
            if self.trusts_clock(now.unix_millis)? {
                self.history
                    .maintain(now.unix_millis, self.options.retention)?;
            }
        }
        Ok(())
    }

    /// Whether the clock is near the time of the previous maintenance, or was seen elsewhere on
    /// enough days. A clock that is years ahead for an hour would otherwise expire all history.
    fn trusts_clock(&self, now: i64) -> Result<bool, StorageError> {
        // Nothing is known about the clock at first, so a new history begins with a doubt too.
        let known = self.history.state(TRUSTED_CLOCK)?;
        if known.is_none_or(|known| known.abs_diff(now) > PLAUSIBLE_CLOCK_STEP) {
            let day = |millis: i64| millis.div_euclid(DAY_MILLIS);
            let earlier = self
                .history
                .state(DOUBTED_CLOCK)?
                .zip(self.history.state(DOUBTED_DAYS)?)
                .filter(|(doubted, _)| (0..=PLAUSIBLE_BREAK).contains(&(day(now) - day(*doubted))));
            let days = earlier.map_or(1, |(doubted, days)| {
                days + i64::from(day(now) > day(doubted))
            });
            if days < DAYS_UNTIL_TRUSTED {
                tracing::info!(days, "old history is kept while the clock may be wrong");
                self.history.remember(DOUBTED_CLOCK, now)?;
                self.history.remember(DOUBTED_DAYS, days)?;
                return Ok(false);
            }
        }
        self.history.remember(TRUSTED_CLOCK, now)?;
        self.history.remember(DOUBTED_DAYS, 0)?;
        Ok(true)
    }

    /// Drops deleted history from memory, so that the next write does not bring it back.
    fn forget(&mut self, scope: &DeleteScope) {
        // Rows that were already written this minute are gone from the database. Later traffic in
        // the same minute starts from zero.
        match scope {
            DeleteScope::Everything => {
                self.traffic.clear();
                self.metrics.clear();
                self.disks.clear();
                self.session_traffic.clear();
                self.forget_applications();
                self.traffic_spans.clear();
                self.quality_spans.clear();
                self.speed_tests.clear();
                self.forget_outages(i64::MAX);
            }
            DeleteScope::Before(moment) => {
                self.traffic
                    .retain(|(minute, ..), _| minute.saturating_mul(60_000) >= *moment);
                self.metrics
                    .retain(|(minute, ..), _| minute.saturating_mul(60_000) >= *moment);
                self.activity
                    .retain(|(_, sample)| sample.at.unix_millis >= *moment);
                self.disks.retain(|disk| disk.at >= *moment);
                self.traffic_spans.start_at(*moment);
                self.application_spans.start_at(*moment);
                self.programs.start_at(*moment);
                self.program_spans.start_at(*moment);
                self.quality_spans.start_at(*moment);
                self.speed_tests
                    .retain(|result| result.finished_at >= *moment);
                self.forget_outages(*moment);
            }
            DeleteScope::Source(source) => {
                self.traffic.retain(|(_, _, key), _| key != source);
                self.session_traffic.remove(source);
            }
            DeleteScope::Applications => self.forget_applications(),
        }
    }

    /// Forgets outages that started before `moment`, or everything known so far if that is less.
    fn forget_outages(&mut self, moment: i64) {
        let known = self
            .outages
            .last_key_value()
            .map_or(i64::MIN, |(start, _)| start.saturating_add(1));
        self.outages_from = self.outages_from.max(moment.min(known));
        self.outages = self.outages.split_off(&self.outages_from);
    }

    fn forget_applications(&mut self) {
        self.activity.clear();
        self.applications = ApplicationMinute::new();
        self.application_spans.clear();
        self.programs.written();
        self.program_spans.clear();
    }
}

/// Marks rows before `written` as saved, and drops those that can no longer change.
fn clean<K: Ord, T>(rows: &mut Rows<K, T>, written: i64, keep_from: i64, current: SessionId) {
    rows.retain(|(minute, session, _), pending| {
        if *minute < written || *session != current {
            pending.dirty = false;
        }
        pending.dirty || (*minute >= keep_from && *session == current)
    });
}

fn add_metric(
    rows: &mut Rows<MetricKey, MetricMinute>,
    seen: &mut BTreeMap<MetricKey, Timestamp>,
    key: (i64, SessionId, MetricKey),
    at: Timestamp,
    value: f64,
) {
    // A value describes the time since the previous one. The first has nothing to describe.
    let Some(elapsed) = seen
        .insert(key.2.clone(), at)
        .map(|previous| at.elapsed_since(previous))
        .filter(|elapsed| elapsed.as_millis() > 0 && *elapsed <= MAX_GAP)
    else {
        return;
    };
    if !value.is_finite() {
        return;
    }
    let (minute, session, metric) = key.clone();
    let pending = rows.entry(key).or_insert_with(|| Pending {
        row: MetricMinute {
            session,
            metric,
            minute,
            area: 0.0,
            observed: Duration::ZERO,
            low: value,
            high: value,
        },
        dirty: true,
    });
    pending.dirty = true;
    let row = &mut pending.row;
    row.area += value * elapsed.as_secs_f64() * 1000.0;
    row.observed += elapsed;
    row.low = row.low.min(value);
    row.high = row.high.max(value);
}
