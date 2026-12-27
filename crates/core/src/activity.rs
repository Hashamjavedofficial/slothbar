//! A bounded in-memory record of the busiest processes, for "what was running then".
//!
//! Nothing is written to disk here, and nothing is recorded unless the application adds an
//! [`ActivityRecorder`] to the engine. Moments when processes were not measured are gaps: a past
//! moment is never explained with the processes that are running now.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clock::Timestamp;
use crate::collector::{Payload, Topic, Update};
use crate::engine::{ObservationSink, SinkError};
use crate::reading::Reading;
use crate::sample::{
    ProcessGpu, ProcessGpuTable, ProcessKey, ProcessNetworkTable, ProcessSample, ProcessTable,
};

/// GPU and network figures older than this do not belong to a process sample.
const MAX_JOIN_AGE: Duration = Duration::from_secs(10);

/// What one process was using at one moment. `None` means it was not measured, which is different
/// from zero.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActivityRow {
    /// Identity.
    pub process: ProcessKey,
    /// Start time in seconds since the Unix epoch, for display.
    #[serde(default)]
    pub started_at: Option<u64>,
    /// Parent process id. Check start stamps before treating it as a relationship.
    pub parent_pid: Option<u32>,
    /// Executable name.
    pub name: Arc<str>,
    /// Share of the whole machine's processor time, from 0 to 100.
    pub cpu: Option<f32>,
    /// Resident memory in bytes.
    pub memory: u64,
    /// Memory in bytes that no other process shares.
    #[serde(default)]
    pub private_memory: Option<u64>,
    /// Bytes per second read from disk.
    pub disk_read_rate: Option<f64>,
    /// Bytes per second written to disk.
    pub disk_write_rate: Option<f64>,
    /// Use of the busiest GPU engine, from 0 to 100.
    pub gpu: Option<f32>,
    /// Dedicated video memory in bytes, over all devices.
    pub gpu_memory: Option<u64>,
    /// Bytes per second received.
    pub received_rate: Option<f64>,
    /// Bytes per second transmitted.
    pub transmitted_rate: Option<f64>,
}

/// The processes that a sample does not list, because only the busiest are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Omitted {
    /// How many processes were left out. If this is not zero, a process that is not listed may
    /// still have been running.
    pub processes: usize,
    /// Their combined processor use, from 0 to 100. Processes without a reading are not included.
    pub cpu: f32,
}

/// The busiest processes at one moment, or on average over a period.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActivitySample {
    /// When the processes were measured.
    pub at: Timestamp,
    /// How long the figures are averaged over, ending at `at`. Zero for a single measurement.
    pub covers: Duration,
    /// The busiest processes by any measure, sorted by processor use.
    pub rows: Vec<ActivityRow>,
    /// Everything that is not in `rows`.
    pub omitted: Omitted,
}

/// How much an [`ActivityLog`] keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivityLimits {
    /// Samples before the oldest is discarded.
    pub samples: usize,
    /// The largest number of rows in one sample.
    pub rows: usize,
}

impl Default for ActivityLimits {
    /// One hour at the default interval of two seconds.
    fn default() -> Self {
        Self {
            samples: 1800,
            rows: 24,
        }
    }
}

/// Reads the record. Clones share the same record.
#[derive(Clone, Debug)]
pub struct ActivityLog {
    samples: Arc<Mutex<VecDeque<Arc<ActivitySample>>>>,
    limits: ActivityLimits,
}

impl ActivityLog {
    /// Creates an empty record.
    #[must_use]
    pub fn new(limits: ActivityLimits) -> Self {
        Self {
            samples: Arc::default(),
            limits: ActivityLimits {
                samples: limits.samples.max(1),
                rows: limits.rows.max(1),
            },
        }
    }

    /// The sink that fills this record. Add it to the engine once.
    #[must_use]
    pub fn recorder(&self) -> ActivityRecorder {
        ActivityRecorder {
            log: self.clone(),
            gpu: None,
            network: None,
        }
    }

    /// The sample closest to `at`, or `None` if processes were not measured within `tolerance`.
    #[must_use]
    pub fn nearest(&self, at: Timestamp, tolerance: Duration) -> Option<Arc<ActivitySample>> {
        let samples = self.lock();
        let after = samples.partition_point(|sample| sample.at.monotonic < at.monotonic);
        let distance = |sample: &ActivitySample| sample.at.monotonic.abs_diff(at.monotonic);
        [after.checked_sub(1), Some(after)]
            .into_iter()
            .flatten()
            .filter_map(|index| samples.get(index))
            .min_by_key(|sample| distance(sample))
            .filter(|sample| distance(sample) <= tolerance)
            .cloned()
    }

    /// Samples from `from` to `to`, both included, from oldest to newest.
    #[must_use]
    pub fn between(&self, from: Timestamp, to: Timestamp) -> Vec<Arc<ActivitySample>> {
        let samples = self.lock();
        let start = samples.partition_point(|sample| sample.at.monotonic < from.monotonic);
        samples
            .iter()
            .skip(start)
            .take_while(|sample| sample.at.monotonic <= to.monotonic)
            .cloned()
            .collect()
    }

    /// The number of samples held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// Whether nothing has been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forgets everything.
    pub fn clear(&self) {
        self.lock().clear();
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<Arc<ActivitySample>>> {
        self.samples.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Default for ActivityLog {
    fn default() -> Self {
        Self::new(ActivityLimits::default())
    }
}

/// Fills an [`ActivityLog`] from the engine.
#[derive(Debug)]
pub struct ActivityRecorder {
    log: ActivityLog,
    gpu: Option<(Timestamp, Arc<ProcessGpuTable>)>,
    network: Option<(Timestamp, Arc<ProcessNetworkTable>)>,
}

impl ObservationSink for ActivityRecorder {
    fn observe(&mut self, update: &Update) -> Result<(), SinkError> {
        match (&update.result, update.topic) {
            (Ok(Payload::ProcessGpu(table)), _) => self.gpu = Some((update.at, Arc::clone(table))),
            (Ok(Payload::ProcessNetwork(table)), _) => {
                self.network = Some((update.at, Arc::clone(table)));
            }
            (Err(_), Topic::ProcessGpu) => self.gpu = None,
            (Err(_), Topic::ProcessNetwork) => self.network = None,
            (Ok(Payload::Processes(table)), _) => {
                let sample = Arc::new(self.sample(update.at, table));
                let mut samples = self.log.lock();
                if samples.len() >= self.log.limits.samples {
                    samples.pop_front();
                }
                samples.push_back(sample);
            }
            _ => {}
        }
        Ok(())
    }
}

impl ActivityRecorder {
    fn sample(&self, at: Timestamp, table: &ProcessTable) -> ActivitySample {
        let recent = |then: Timestamp| at.elapsed_since(then) <= MAX_JOIN_AGE;
        let gpu = self.gpu.as_ref().filter(|(then, _)| recent(*then));
        let network = self.network.as_ref().filter(|(then, _)| recent(*then));

        let mut engines: HashMap<ProcessKey, Vec<&ProcessGpu>> = HashMap::new();
        for entry in gpu.iter().flat_map(|(_, table)| &table.entries) {
            engines.entry(entry.process).or_default().push(entry);
        }
        let rates: HashMap<ProcessKey, _> = network
            .iter()
            .flat_map(|(_, table)| &table.entries)
            .filter_map(|entry| Some((entry.process, *entry.rate.value()?)))
            .collect();

        let mut rows: Vec<ActivityRow> = table
            .processes
            .iter()
            .map(|process| {
                let entries = engines.get(&process.key).map_or(&[][..], Vec::as_slice);
                row(process, entries, rates.get(&process.key).copied())
            })
            .collect();
        rows.sort_by(|a, b| {
            descending(a.cpu, b.cpu)
                .then(b.memory.cmp(&a.memory))
                .then(a.process.cmp(&b.process))
        });
        let omitted = keep_busiest(&mut rows, self.log.limits.rows);
        // The record is kept for an hour, and the room for the other processes with it.
        rows.shrink_to_fit();
        ActivitySample {
            at,
            covers: Duration::ZERO,
            rows,
            omitted,
        }
    }
}

fn row(
    process: &ProcessSample,
    engines: &[&ProcessGpu],
    rate: Option<crate::sample::TransferRate>,
) -> ActivityRow {
    // Memory is reported once per device and repeated for each engine, so take one value per
    // device before adding devices up.
    let mut memory: HashMap<_, u64> = HashMap::new();
    for entry in engines {
        if let Some(bytes) = entry.dedicated_memory.value() {
            let device = memory.entry(&entry.device).or_default();
            *device = (*device).max(*bytes);
        }
    }
    ActivityRow {
        process: process.key,
        started_at: process.started_at,
        parent_pid: process.parent_pid,
        name: Arc::clone(&process.name),
        cpu: process.cpu.value().copied(),
        memory: process.memory,
        private_memory: process.private_memory.value().copied(),
        disk_read_rate: process.disk_read_rate.value().copied(),
        disk_write_rate: process.disk_write_rate.value().copied(),
        gpu: engines
            .iter()
            .filter_map(|entry| Reading::value(&entry.utilization).copied())
            .reduce(f32::max),
        gpu_memory: (!memory.is_empty()).then(|| memory.values().sum()),
        received_rate: rate.map(|rate| rate.received),
        transmitted_rate: rate.map(|rate| rate.transmitted),
    }
}

/// Larger first, and missing values last.
fn descending<T: PartialOrd>(a: Option<T>, b: Option<T>) -> Ordering {
    b.partial_cmp(&a).unwrap_or(Ordering::Equal)
}

type Measure<'a> = &'a dyn Fn(&ActivityRow) -> Option<f64>;

/// Keeps at most `limit` rows, taking turns between the measures so that a process that is busy
/// in only one of them is still listed.
pub fn keep_busiest(rows: &mut Vec<ActivityRow>, limit: usize) -> Omitted {
    if rows.len() <= limit {
        return Omitted::default();
    }
    let disk = |row: &ActivityRow| {
        (row.disk_read_rate.is_some() || row.disk_write_rate.is_some())
            .then(|| row.disk_read_rate.unwrap_or(0.0) + row.disk_write_rate.unwrap_or(0.0))
    };
    let network =
        |row: &ActivityRow| Some(row.received_rate? + row.transmitted_rate.unwrap_or(0.0));
    let measures: [Measure<'_>; 5] = [
        &|row| row.cpu.map(f64::from),
        &|row| Some(row.memory as f64),
        &disk,
        &|row| row.gpu.map(f64::from),
        &network,
    ];
    let rankings = measures.map(|measure| {
        let mut ranking: Vec<(usize, f64)> = rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| Some((index, measure(row)?)))
            .filter(|(_, value)| *value > 0.0)
            .collect();
        ranking.sort_by(|a, b| b.1.total_cmp(&a.1));
        ranking
    });
    let mut kept = HashSet::with_capacity(limit);
    for rank in 0..rows.len() {
        for ranking in &rankings {
            if kept.len() < limit
                && let Some((index, _)) = ranking.get(rank)
            {
                kept.insert(*index);
            }
        }
    }
    let mut omitted = Omitted::default();
    let mut index = 0;
    rows.retain(|row| {
        let keep = kept.contains(&index);
        index += 1;
        if !keep {
            omitted.processes += 1;
            omitted.cpu += row.cpu.unwrap_or(0.0);
        }
        keep
    });
    omitted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{Clock, ManualClock};
    use crate::reading::{Unavailable, UnavailableKind};
    use crate::sample::{GpuEngineKind, ProcessNetwork, TransferRate};
    use crate::source::SourceId;

    fn key(pid: u32) -> ProcessKey {
        ProcessKey { pid, start: 7 }
    }

    fn process(pid: u32, cpu: f32, memory: u64) -> ProcessSample {
        ProcessSample {
            key: key(pid),
            parent_pid: None,
            name: format!("program-{pid}").into(),
            cpu: Reading::Available(cpu),
            memory,
            ..ProcessSample::default()
        }
    }

    fn update(at: Timestamp, payload: impl Into<Payload>) -> Update {
        let payload = payload.into();
        Update {
            topic: payload.topic(),
            at,
            took: Duration::ZERO,
            result: Ok(payload),
        }
    }

    fn observe(recorder: &mut ActivityRecorder, at: Timestamp, processes: Vec<ProcessSample>) {
        recorder
            .observe(&update(at, ProcessTable { processes }))
            .expect("records");
    }

    #[test]
    fn both_limits_hold() {
        let log = ActivityLog::new(ActivityLimits {
            samples: 3,
            rows: 4,
        });
        let (clock, mut recorder) = (ManualClock::new(0), log.recorder());
        for _ in 0..10 {
            let processes = (0..50).map(|pid| process(pid, 1.0, 1)).collect();
            observe(&mut recorder, clock.now(), processes);
            clock.advance(Duration::from_secs(2));
        }
        assert_eq!(log.len(), 3);
        let latest = log
            .nearest(clock.now(), Duration::from_secs(5))
            .expect("has a sample");
        assert_eq!(latest.rows.len(), 4);
        assert_eq!(latest.omitted.processes, 46);
        assert!(latest.rows.capacity() < 2 * latest.rows.len());
        assert!((latest.omitted.cpu - 46.0).abs() < 0.01);
    }

    #[test]
    fn a_process_that_is_busy_in_one_way_is_kept() {
        let log = ActivityLog::new(ActivityLimits {
            samples: 1,
            rows: 3,
        });
        let mut processes: Vec<_> = (1..20).map(|pid| process(pid, 5.0, 10)).collect();
        processes.push(process(50, 0.0, 9_000));
        processes.push(ProcessSample {
            disk_write_rate: Reading::Available(1e6),
            ..process(51, 0.0, 1)
        });
        observe(&mut log.recorder(), ManualClock::new(0).now(), processes);
        let sample = log.nearest(ManualClock::new(0).now(), Duration::ZERO);
        let kept: Vec<u32> = sample
            .expect("has a sample")
            .rows
            .iter()
            .map(|row| row.process.pid)
            .collect();
        assert!(kept.contains(&50) && kept.contains(&51), "{kept:?}");
    }

    #[test]
    fn a_moment_without_measurements_stays_unexplained() {
        let log = ActivityLog::default();
        let (clock, mut recorder) = (ManualClock::new(0), log.recorder());
        let first = clock.now();
        observe(&mut recorder, first, vec![process(1, 50.0, 1)]);
        clock.advance(Duration::from_secs(60));
        let between = clock.now();
        clock.advance(Duration::from_secs(60));
        observe(&mut recorder, clock.now(), vec![process(2, 50.0, 1)]);

        let tolerance = Duration::from_secs(4);
        assert_eq!(log.nearest(between, tolerance), None);
        let past = log.nearest(first, tolerance).expect("was recorded");
        assert_eq!(past.rows[0].process.pid, 1);
        assert_eq!(log.between(first, clock.now()).len(), 2);
        assert_eq!(log.between(between, clock.now()).len(), 1);
        log.clear();
        assert!(log.is_empty());
    }

    #[test]
    fn gpu_and_network_figures_are_joined_and_missing_ones_are_not_zero() {
        let log = ActivityLog::default();
        let (clock, mut recorder) = (ManualClock::new(0), log.recorder());
        let engine = |device: &str, engine, use_percent, memory| ProcessGpu {
            process: key(1),
            device: SourceId::new(device),
            engine,
            utilization: Reading::Available(use_percent),
            dedicated_memory: Reading::Available(memory),
            shared_memory: Reading::unsupported(),
        };
        let gpu = ProcessGpuTable {
            entries: vec![
                engine("gpu:1", GpuEngineKind::ThreeD, 30.0, 500),
                engine("gpu:1", GpuEngineKind::Copy, 10.0, 500),
                engine("gpu:2", GpuEngineKind::Compute, 20.0, 100),
            ],
        };
        let network = ProcessNetworkTable {
            entries: vec![ProcessNetwork {
                process: key(1),
                rate: Reading::Available(TransferRate {
                    received: 5.0,
                    transmitted: 0.0,
                }),
                received: Reading::unsupported(),
                transmitted: Reading::unsupported(),
                connections: Reading::unsupported(),
            }],
            ..ProcessNetworkTable::default()
        };
        let at = clock.now();
        recorder.observe(&update(at, gpu)).expect("records");
        recorder.observe(&update(at, network)).expect("records");
        let processes = || vec![process(1, 5.0, 1), process(2, 4.0, 1)];
        observe(&mut recorder, at, processes());

        let sample = log.nearest(at, Duration::ZERO).expect("has a sample");
        let (first, second) = (&sample.rows[0], &sample.rows[1]);
        assert_eq!((first.gpu, first.gpu_memory), (Some(30.0), Some(600)));
        assert_eq!(first.received_rate, Some(5.0));
        assert_eq!(first.transmitted_rate, Some(0.0));
        assert_eq!(first.disk_read_rate, None);
        assert_eq!((second.gpu, second.received_rate), (None, None));

        // Neither a failed collector nor an old value describes the present.
        recorder
            .observe(&Update {
                topic: Topic::ProcessGpu,
                at,
                took: Duration::ZERO,
                result: Err(Unavailable::new(UnavailableKind::Error)),
            })
            .expect("records");
        clock.advance(MAX_JOIN_AGE * 2);
        observe(&mut recorder, clock.now(), processes());
        let later = log.nearest(clock.now(), Duration::ZERO).expect("sample");
        assert_eq!(
            (later.rows[0].gpu, later.rows[0].received_rate),
            (None, None)
        );
    }
}
