use std::collections::HashMap;
use std::time::Duration;

use slothbar_core::activity::{
    ActivityLimits, ActivityLog, ActivityRecorder, ActivityRow, ActivitySample, keep_busiest,
};
use slothbar_core::sample::ProcessKey;
use slothbar_core::{ObservationSink, Timestamp, Topic, Update};

use super::spans::MAX_GAP;

/// Processes saved per minute. Together with retention this bounds the size of the database.
const ROWS_PER_MINUTE: usize = 24;

/// A value averaged over the time it was known.
#[derive(Clone, Copy, Debug, Default)]
struct Average {
    area: f64,
    seconds: f64,
}

impl Average {
    fn add(&mut self, value: Option<f64>, elapsed: Duration) {
        if let Some(value) = value.filter(|value| value.is_finite()) {
            self.area += value * elapsed.as_secs_f64();
            self.seconds += elapsed.as_secs_f64();
        }
    }

    /// The average over `seconds`, during which a process that had not started or had already
    /// ended used nothing.
    fn over(self, seconds: f64) -> Option<f64> {
        (self.seconds > 0.0).then(|| self.area / seconds.max(self.seconds))
    }
}

#[derive(Debug)]
struct Totals {
    latest: ActivityRow,
    cpu: Average,
    memory: Average,
    private_memory: Average,
    disk_read: Average,
    disk_write: Average,
    gpu: Average,
    gpu_memory: Average,
    received: Average,
    transmitted: Average,
}

/// Averages the use of each process over a minute.
///
/// It sees every process in every sample and picks the busiest at the end, so a process that is
/// near the limit is not measured for only part of the minute.
pub(super) struct ApplicationMinute {
    /// Joins processes with their GPU and network use.
    joined: ActivityLog,
    joiner: ActivityRecorder,
    processes: HashMap<ProcessKey, Totals>,
    previous: Option<Timestamp>,
    covers: Duration,
    ended: Option<Timestamp>,
    /// Whether something was added since the minute was last written.
    dirty: bool,
}

impl ApplicationMinute {
    pub fn new() -> Self {
        let joined = ActivityLog::new(ActivityLimits {
            samples: 1,
            rows: usize::MAX,
        });
        Self {
            joiner: joined.recorder(),
            joined,
            processes: HashMap::new(),
            previous: None,
            covers: Duration::ZERO,
            ended: None,
            dirty: false,
        }
    }

    /// Whether measurements at `at` belong to a later or earlier minute than those held.
    pub fn is_over(&self, at: Timestamp) -> bool {
        let minute = |at: Timestamp| at.unix_millis.div_euclid(60_000);
        self.ended.is_some_and(|ended| minute(ended) != minute(at))
    }

    /// Adds an update. Returns whether it measured processes.
    pub fn observe(&mut self, update: &Update) -> bool {
        // This sink keeps its record in memory and cannot fail.
        let _ = self.joiner.observe(update);
        if update.topic != Topic::Processes || update.result.is_err() {
            return false;
        }
        let Some(sample) = self.joined.nearest(update.at, Duration::ZERO) else {
            return false;
        };
        let elapsed = self
            .previous
            .replace(update.at)
            .map(|previous| update.at.elapsed_since(previous))
            .filter(|elapsed| !elapsed.is_zero() && *elapsed <= MAX_GAP);
        // Rates describe the time since the previous sample, which is unknown for the first.
        let Some(elapsed) = elapsed else {
            return true;
        };
        self.dirty = true;
        self.covers += elapsed;
        self.ended = Some(update.at);
        for row in &sample.rows {
            let totals = self.processes.entry(row.process).or_insert_with(|| Totals {
                latest: row.clone(),
                cpu: Average::default(),
                memory: Average::default(),
                private_memory: Average::default(),
                disk_read: Average::default(),
                disk_write: Average::default(),
                gpu: Average::default(),
                gpu_memory: Average::default(),
                received: Average::default(),
                transmitted: Average::default(),
            });
            totals.cpu.add(row.cpu.map(f64::from), elapsed);
            totals.memory.add(Some(row.memory as f64), elapsed);
            totals
                .private_memory
                .add(row.private_memory.map(|bytes| bytes as f64), elapsed);
            totals.disk_read.add(row.disk_read_rate, elapsed);
            totals.disk_write.add(row.disk_write_rate, elapsed);
            totals.gpu.add(row.gpu.map(f64::from), elapsed);
            totals
                .gpu_memory
                .add(row.gpu_memory.map(|bytes| bytes as f64), elapsed);
            totals.received.add(row.received_rate, elapsed);
            totals.transmitted.add(row.transmitted_rate, elapsed);
            totals.latest.name.clone_from(&row.name);
            totals.latest.parent_pid = row.parent_pid;
        }
        true
    }

    /// The minute so far, or `None` if nothing was measured since it was last written.
    pub fn unwritten(&self) -> Option<ActivitySample> {
        let at = self.ended.filter(|_| self.dirty)?;
        let seconds = self.covers.as_secs_f64();
        let mut rows: Vec<ActivityRow> = self
            .processes
            .values()
            .map(|totals| ActivityRow {
                process: totals.latest.process,
                started_at: totals.latest.started_at,
                parent_pid: totals.latest.parent_pid,
                name: totals.latest.name.clone(),
                cpu: totals.cpu.over(seconds).map(|value| value as f32),
                // Memory is a level, so its average covers only the process's own life.
                memory: totals.memory.over(0.0).map_or(0, |bytes| bytes as u64),
                private_memory: totals.private_memory.over(0.0).map(|bytes| bytes as u64),
                disk_read_rate: totals.disk_read.over(seconds),
                disk_write_rate: totals.disk_write.over(seconds),
                gpu: totals.gpu.over(seconds).map(|value| value as f32),
                gpu_memory: totals.gpu_memory.over(0.0).map(|bytes| bytes as u64),
                received_rate: totals.received.over(seconds),
                transmitted_rate: totals.transmitted.over(seconds),
            })
            .collect();
        rows.sort_by(|a, b| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(b.memory.cmp(&a.memory))
                .then(a.process.cmp(&b.process))
        });
        let omitted = keep_busiest(&mut rows, ROWS_PER_MINUTE);
        Some(ActivitySample {
            at,
            covers: self.covers,
            rows,
            omitted,
        })
    }

    /// Notes that the minute so far was saved.
    pub fn written(&mut self) {
        self.dirty = false;
    }

    /// Starts the next minute.
    pub fn restart(&mut self) {
        self.processes.clear();
        self.covers = Duration::ZERO;
        self.ended = None;
        self.dirty = false;
    }
}
