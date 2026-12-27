//! Runs collectors and publishes snapshots.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, TryLockError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use thiserror::Error;

use crate::clock::{Clock, SystemClock};
use crate::collector::{Collector, Payload, Topic, Update};
use crate::demand::{Demand, DemandGuard, Next};
use crate::history::History;
use crate::layout::Metric;
use crate::reading::{Unavailable, UnavailableKind};
use crate::sampling::SamplingPolicy;
use crate::snapshot::Snapshot;
use crate::source::{SessionId, SourceId};

/// Updates that may wait for the aggregator. Collectors block when it is full, so nothing is lost.
const QUEUE_CAPACITY: usize = 32;

/// A consumer that must see every update, such as traffic accounting.
///
/// Sinks run before the snapshot is published, so a slow or closed window cannot lose counted
/// traffic. They run on the aggregator thread: batch the work and never write per sample.
pub trait ObservationSink: Send {
    /// Handles one update.
    ///
    /// # Errors
    ///
    /// Returns an error when recording fails. The error is shown to the user until a later call
    /// succeeds.
    fn observe(&mut self, update: &Update) -> Result<(), SinkError>;

    /// Writes anything still buffered. Called once at shutdown.
    ///
    /// # Errors
    ///
    /// Returns an error when the final write fails.
    fn flush(&mut self) -> Result<(), SinkError> {
        Ok(())
    }
}

/// A recording failure, in words a user can read.
#[derive(Clone, Debug, Error)]
#[error("{0}")]
pub struct SinkError(pub String);

type Listener = Box<dyn Fn() + Send>;
type PowerSource = dyn Fn() -> bool + Send + Sync;

/// How often to check whether the computer runs on its battery.
const POWER_CHECK_INTERVAL: Duration = Duration::from_secs(10);

/// Configures an [`Engine`].
pub struct EngineBuilder {
    clock: Arc<dyn Clock>,
    collectors: Vec<Box<dyn Collector>>,
    sinks: Vec<Box<dyn ObservationSink>>,
    policy: SamplingPolicy,
    on_change: Option<Listener>,
    on_battery: Option<Box<PowerSource>>,
    history_capacity: usize,
}

impl Default for EngineBuilder {
    fn default() -> Self {
        Self {
            clock: Arc::new(SystemClock::new()),
            collectors: Vec::new(),
            sinks: Vec::new(),
            policy: SamplingPolicy::default(),
            on_change: None,
            on_battery: None,
            history_capacity: 3600,
        }
    }
}

impl EngineBuilder {
    /// Replaces the clock that stamps measurements.
    #[must_use]
    pub fn clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// Adds a collector. If two share a topic, the latest result from either is shown.
    #[must_use]
    pub fn collector(mut self, collector: impl Collector + 'static) -> Self {
        self.collectors.push(Box::new(collector));
        self
    }

    /// Adds several collectors.
    #[must_use]
    pub fn collectors(mut self, collectors: Vec<Box<dyn Collector>>) -> Self {
        self.collectors.extend(collectors);
        self
    }

    /// Adds a consumer that sees every update.
    #[must_use]
    pub fn sink(mut self, sink: impl ObservationSink + 'static) -> Self {
        self.sinks.push(Box::new(sink));
        self
    }

    /// Sets the sampling intervals.
    #[must_use]
    pub fn sampling(mut self, policy: SamplingPolicy) -> Self {
        self.policy = policy;
        self
    }

    /// Sets how many points each metric keeps in memory.
    #[must_use]
    pub fn history_capacity(mut self, capacity: usize) -> Self {
        self.history_capacity = capacity;
        self
    }

    /// Sets a function to call after each new snapshot, typically a repaint request. It must
    /// return quickly.
    #[must_use]
    pub fn on_change(mut self, listener: impl Fn() + Send + 'static) -> Self {
        self.on_change = Some(Box::new(listener));
        self
    }

    /// Sets a function that says whether the computer runs on its battery. Without it, the engine
    /// assumes that it does not.
    ///
    /// Workers call it after a measurement and at most every ten seconds, so it causes no wakeups
    /// of its own. It must return quickly.
    #[must_use]
    pub fn on_battery(mut self, source: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.on_battery = Some(Box::new(source));
        self
    }

    /// Starts the worker threads. Nothing is measured until a topic is requested.
    ///
    /// # Errors
    ///
    /// Returns an error if the operating system cannot create a thread.
    pub fn start(self) -> std::io::Result<Engine> {
        let session = SessionId(self.clock.now().unix_millis);
        let shared = Arc::new(Published {
            snapshot: Mutex::new(Arc::new(Snapshot {
                session,
                ..Snapshot::default()
            })),
            history: Mutex::new(MetricHistory::new(self.history_capacity)),
        });
        let demand = Demand::default();
        demand.set_policy(self.policy);
        let power = self
            .on_battery
            .map(|source| Arc::new(PowerWatch::new(source, &demand)));
        let (sender, receiver) = sync_channel(QUEUE_CAPACITY);

        let mut engine = Engine {
            demand,
            view: EngineView {
                published: Arc::clone(&shared),
            },
            workers: Vec::new(),
            aggregator: None,
        };
        for collector in self.collectors {
            let topic = collector.topic();
            let (demand, clock, sender) = (
                engine.demand.clone(),
                Arc::clone(&self.clock),
                sender.clone(),
            );
            let power = power.clone();
            // On failure, dropping `engine` stops the workers already started.
            let worker = thread::Builder::new()
                .name(format!("collect-{topic:?}").to_lowercase())
                .spawn(move || {
                    run_worker(collector, &demand, &*clock, &sender, power.as_deref())
                })?;
            engine.workers.push((topic, worker));
        }
        let (sinks, on_change) = (self.sinks, self.on_change);
        let aggregator = thread::Builder::new()
            .name("aggregate".to_owned())
            .spawn(move || run_aggregator(&receiver, &shared, sinks, on_change.as_ref()))?;
        engine.aggregator = Some((sender, aggregator));
        Ok(engine)
    }
}

/// Recent values of each metric, for charts.
#[derive(Debug)]
pub struct MetricHistory {
    capacity: usize,
    series: Vec<(Metric, History<f64>)>,
    gpus: Vec<(SourceId, History<f64>)>,
}

impl MetricHistory {
    fn new(capacity: usize) -> Self {
        Self {
            capacity,
            series: Vec::new(),
            gpus: Vec::new(),
        }
    }

    /// The series for `metric`, or `None` if it has never been measured. A missing measurement
    /// leaves no point, so it shows as a gap and never as zero.
    ///
    /// - CPU, GPU, memory and battery charge are percentages from 0 to 100.
    /// - Download and upload are in bytes per second.
    /// - Disk is reads plus writes over all devices, in bytes per second.
    /// - Temperature is that of the processor package, in degrees Celsius.
    /// - Latency is in milliseconds.
    ///
    /// A computer with several batteries has no battery series, because their combined charge is
    /// unknown without their capacities. Quota and clock have no series.
    #[must_use]
    pub fn series(&self, metric: Metric) -> Option<&History<f64>> {
        self.series
            .iter()
            .find(|(key, _)| *key == metric)
            .map(|(_, series)| series)
    }

    /// The utilization of one graphics processor, or `None` if it has never been measured. The
    /// series for [`Metric::Gpu`] follows whichever device is busiest.
    #[must_use]
    pub fn gpu(&self, device: &SourceId) -> Option<&History<f64>> {
        self.gpus
            .iter()
            .find(|(key, _)| key == device)
            .map(|(_, series)| series)
    }

    fn record(&mut self, update: &Update) {
        let Ok(payload) = &update.result else { return };
        metric_values(payload, |metric, value| {
            let index = self.series.iter().position(|(key, _)| *key == metric);
            let index = index.unwrap_or_else(|| {
                self.series.push((metric, History::new(self.capacity)));
                self.series.len() - 1
            });
            self.series[index].1.push(update.at, value);
        });
        let Payload::Gpu(gpu) = payload else { return };
        for device in &gpu.devices {
            let Some(value) = device.utilization.value() else {
                continue;
            };
            let index = self.gpus.iter().position(|(key, _)| *key == device.id);
            let index = index.unwrap_or_else(|| {
                self.gpus
                    .push((device.id.clone(), History::new(self.capacity)));
                self.gpus.len() - 1
            });
            self.gpus[index].1.push(update.at, f64::from(*value));
        }
    }
}

/// Calls `push` with every metric that `payload` has a value for, in the units described at
/// [`MetricHistory::series`]. Charts in memory and saved history both use it, so they agree.
pub fn metric_values(payload: &Payload, mut push: impl FnMut(Metric, f64)) {
    match payload {
        Payload::Cpu(cpu) => {
            if let Some(value) = cpu.utilization.value() {
                push(Metric::Cpu, f64::from(*value));
            }
            if let Some(value) = cpu.temperature_celsius.value() {
                push(Metric::Temperature, f64::from(*value));
            }
        }
        Payload::Memory(memory) => {
            if let Some(value) = memory.used_percent().value() {
                push(Metric::Memory, f64::from(*value));
            }
        }
        Payload::Network(network) => {
            if let Some(rate) = network.selected_rate().value() {
                push(Metric::Download, rate.received);
                push(Metric::Upload, rate.transmitted);
            }
        }
        Payload::Quality(quality) => {
            if let Some(value) = quality.latency_millis.value() {
                push(Metric::Latency, *value);
            }
        }
        Payload::Gpu(gpu) => {
            let busiest = gpu
                .devices
                .iter()
                .filter_map(|device| device.utilization.value().copied())
                .reduce(f32::max);
            if let Some(value) = busiest {
                push(Metric::Gpu, f64::from(value));
            }
        }
        Payload::DiskActivity(disks) => {
            if let Some(rate) = disks.total_rate().value() {
                push(Metric::Disk, rate.read + rate.written);
            }
        }
        Payload::Battery(sample) => {
            if let [battery] = sample.batteries.as_slice()
                && let Some(value) = battery.charge_percent.value()
            {
                push(Metric::Battery, f64::from(*value));
            }
        }
        _ => {}
    }
}

struct Published {
    snapshot: Mutex<Arc<Snapshot>>,
    history: Mutex<MetricHistory>,
}

enum Message {
    Update(Update),
    Finish,
}

/// Reads the published measurements from any thread. It does not keep the engine running.
#[derive(Clone)]
pub struct EngineView {
    published: Arc<Published>,
}

impl EngineView {
    /// The latest snapshot. Never blocks on collection.
    #[must_use]
    pub fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(
            &self
                .published
                .snapshot
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Reads recent metric values. Copy what you need: recording waits while `read` runs.
    pub fn with_history<R>(&self, read: impl FnOnce(&MetricHistory) -> R) -> R {
        read(
            &self
                .published
                .history
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }
}

/// Runs collectors on their own threads and publishes one shared [`Snapshot`].
pub struct Engine {
    demand: Demand,
    view: EngineView,
    workers: Vec<(Topic, JoinHandle<()>)>,
    aggregator: Option<(SyncSender<Message>, JoinHandle<()>)>,
}

impl Engine {
    /// Starts configuring an engine.
    #[must_use]
    pub fn builder() -> EngineBuilder {
        EngineBuilder::default()
    }

    /// The latest snapshot. Never blocks on collection.
    #[must_use]
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.view.snapshot()
    }

    /// Reads recent metric values. Copy what you need: recording waits while `read` runs.
    pub fn with_history<R>(&self, read: impl FnOnce(&MetricHistory) -> R) -> R {
        self.view.with_history(read)
    }

    /// A handle for reading measurements from other threads.
    #[must_use]
    pub fn view(&self) -> EngineView {
        self.view.clone()
    }

    /// Keeps `topic` measured until the guard is dropped.
    pub fn request(&self, topic: Topic) -> DemandGuard {
        self.demand.request(topic)
    }

    /// A handle for requesting topics from other threads.
    #[must_use]
    pub fn demand(&self) -> Demand {
        self.demand.clone()
    }

    /// Changes the sampling intervals at once.
    pub fn set_sampling(&self, policy: SamplingPolicy) {
        self.demand.set_policy(policy);
    }

    /// Pauses or resumes all collection.
    pub fn set_paused(&self, paused: bool) {
        self.demand.set_paused(paused);
    }

    /// Stops every worker, flushes the sinks and returns topics whose collector did not stop
    /// within `timeout`. Dropping the engine does the same with a two-second timeout.
    pub fn shutdown(mut self, timeout: Duration) -> Vec<Topic> {
        self.finish(timeout)
    }

    /// Does the same as [`Self::shutdown`] when the engine cannot be moved. It measures nothing
    /// afterwards.
    pub fn finish(&mut self, timeout: Duration) -> Vec<Topic> {
        self.demand.stop();
        let deadline = Instant::now() + timeout;
        let mut stuck = Vec::new();
        for (topic, worker) in self.workers.drain(..) {
            while !worker.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(2));
            }
            if worker.is_finished() {
                // Collector panics are caught inside the worker.
                let _ = worker.join();
            } else {
                tracing::warn!(?topic, "collector did not stop in time");
                stuck.push(topic);
            }
        }
        if let Some((sender, aggregator)) = self.aggregator.take() {
            let _ = sender.send(Message::Finish);
            let _ = aggregator.join();
        }
        stuck
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.finish(Duration::from_secs(2));
    }
}

/// Runs one collector once, turning errors and panics into an explained gap.
pub fn collect_once(collector: &mut dyn Collector, clock: &dyn Clock) -> Update {
    let (topic, at, started) = (collector.topic(), clock.now(), Instant::now());
    let result = match catch_unwind(AssertUnwindSafe(|| collector.collect(at))) {
        Ok(result) => result.map_err(Unavailable::from),
        Err(panic) => {
            tracing::error!(
                ?topic,
                message = panic_message(&*panic),
                "collector panicked"
            );
            Err(Unavailable::new(UnavailableKind::Error).with_detail("The collector failed"))
        }
    };
    Update {
        topic,
        at,
        took: started.elapsed(),
        result,
    }
}

fn panic_message(panic: &(dyn Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown")
}

/// Checks the power source now and then, on whichever worker happens to be awake.
struct PowerWatch {
    source: Box<PowerSource>,
    checked: Mutex<Instant>,
}

impl PowerWatch {
    fn new(source: Box<PowerSource>, demand: &Demand) -> Self {
        demand.set_on_battery(source());
        Self {
            source,
            checked: Mutex::new(Instant::now()),
        }
    }

    fn refresh(&self, demand: &Demand) {
        // Whoever holds the lock is already checking.
        let mut checked = match self.checked.try_lock() {
            Ok(checked) => checked,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        if checked.elapsed() >= POWER_CHECK_INTERVAL {
            *checked = Instant::now();
            demand.set_on_battery((self.source)());
        }
    }
}

/// Runs a hook, logging a panic instead of passing it on.
fn guarded<R>(topic: Topic, hook: impl FnOnce() -> R) -> Option<R> {
    catch_unwind(AssertUnwindSafe(hook))
        .map_err(|panic| {
            tracing::error!(
                ?topic,
                message = panic_message(&*panic),
                "a collector hook panicked"
            );
        })
        .ok()
}

fn run_worker(
    mut collector: Box<dyn Collector>,
    demand: &Demand,
    clock: &dyn Clock,
    sender: &SyncSender<Message>,
    power: Option<&PowerWatch>,
) {
    let topic = collector.topic();
    let mut last_start = None;
    let mut active = false;
    let mut warm_up = None;
    loop {
        match demand.wait(topic, last_start, active, warm_up) {
            Next::Stop => break,
            Next::Suspend => {
                active = false;
                warm_up = None;
                guarded(topic, || collector.suspend());
            }
            Next::Collect => {
                active = true;
                last_start = Some(Instant::now());
                let update = collect_once(&mut *collector, clock);
                // Neither call may end the worker, which would silently freeze the topic.
                warm_up = if update.result.is_ok() {
                    guarded(topic, || collector.warm_up()).flatten()
                } else {
                    None
                };
                if let Some(power) = power {
                    guarded(topic, || power.refresh(demand));
                }
                if sender.send(Message::Update(update)).is_err() {
                    break;
                }
            }
        }
    }
}

fn run_aggregator(
    receiver: &Receiver<Message>,
    published: &Published,
    mut sinks: Vec<Box<dyn ObservationSink>>,
    on_change: Option<&Listener>,
) {
    while let Ok(Message::Update(update)) = receiver.recv() {
        // Account first: publishing may be skipped or coalesced by a slow reader.
        let mut error = None;
        for sink in &mut sinks {
            let outcome = catch_unwind(AssertUnwindSafe(|| sink.observe(&update)))
                .unwrap_or_else(|_| Err(SinkError("Recording failed unexpectedly".to_owned())));
            if let Err(failure) = outcome {
                tracing::error!(%failure, "could not record an update");
                error = Some(failure.0);
            }
        }
        published
            .history
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .record(&update);
        {
            let mut current = published
                .snapshot
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let mut next = Snapshot::clone(&current);
            next.apply(&update);
            next.recording_error = error;
            *current = Arc::new(next);
        }
        if let Some(notify) = on_change {
            notify();
        }
    }
    for sink in &mut sinks {
        if let Err(failure) = sink.flush() {
            tracing::error!(%failure, "could not write the final updates");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::clock::{ManualClock, Timestamp};
    use crate::collector::CollectorError;
    use crate::reading::Reading;
    use crate::sample::{DiskActivity, DiskActivitySample, MemorySample, StorageCapacitySample};
    use crate::sampling::SamplingMode;

    fn memory(used: u64) -> MemorySample {
        MemorySample {
            total: 100,
            used,
            available: 100 - used,
            ..MemorySample::default()
        }
    }

    struct Memory(Arc<AtomicUsize>);
    impl Collector for Memory {
        fn topic(&self) -> Topic {
            Topic::Memory
        }
        fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(memory(50).into())
        }
    }

    struct Broken;
    impl Collector for Broken {
        fn topic(&self) -> Topic {
            Topic::Cpu
        }
        fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
            panic!("driver bug");
        }
    }

    struct Denied;
    impl Collector for Denied {
        fn topic(&self) -> Topic {
            Topic::StorageCapacity
        }
        fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
            Err(CollectorError::PermissionDenied("volumes".to_owned()))
        }
    }

    struct Counting(Arc<AtomicUsize>, Arc<AtomicUsize>);
    impl ObservationSink for Counting {
        fn observe(&mut self, _: &Update) -> Result<(), SinkError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn flush(&mut self) -> Result<(), SinkError> {
            self.1.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn disk_history_leaves_a_gap_until_every_device_has_a_rate() {
        let device = |name: &str, read_rate, write_rate| DiskActivity {
            id: SourceId::new(name),
            name: name.to_owned(),
            read_rate,
            write_rate,
            read_ops: Reading::unsupported(),
            write_ops: Reading::unsupported(),
            busy_percent: Reading::unsupported(),
        };
        let known = || device("a", Reading::Available(300.0), Reading::Available(200.0));
        let mut history = MetricHistory::new(8);
        for devices in [
            vec![known(), device("b", Reading::pending(), Reading::pending())],
            vec![known()],
            // A device that can never report does not hide the others.
            vec![
                known(),
                device("c", Reading::unsupported(), Reading::unsupported()),
            ],
            vec![],
        ] {
            history.record(&Update {
                topic: Topic::DiskActivity,
                at: ManualClock::new(0).now(),
                took: Duration::ZERO,
                result: Ok(DiskActivitySample { devices }.into()),
            });
        }
        let values: Vec<f64> = history
            .series(Metric::Disk)
            .expect("has points")
            .iter()
            .map(|(_, value)| *value)
            .collect();
        assert_eq!(values, [500.0, 500.0]);
    }

    fn eventually(what: &str, mut check: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !check() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn fast() -> SamplingPolicy {
        SamplingPolicy {
            mode: SamplingMode::Custom,
            custom_millis: Topic::ALL.iter().map(|topic| (*topic, 1)).collect(),
            ..SamplingPolicy::default()
        }
    }

    #[test]
    fn failing_collectors_do_not_stop_the_others() {
        let runs = Arc::new(AtomicUsize::new(0));
        let engine = Engine::builder()
            .collector(Memory(Arc::clone(&runs)))
            .collector(Broken)
            .collector(Denied)
            .sampling(fast())
            .start()
            .expect("starts");
        let _guards =
            [Topic::Memory, Topic::Cpu, Topic::StorageCapacity].map(|topic| engine.request(topic));
        eventually("two memory samples and both failures", || {
            let snapshot = engine.snapshot();
            runs.load(Ordering::SeqCst) >= 2
                && snapshot
                    .cpu
                    .reading
                    .reason()
                    .is_some_and(|r| r.kind == UnavailableKind::Error)
                && snapshot
                    .storage_capacity
                    .reading
                    .reason()
                    .is_some_and(|r| r.kind == UnavailableKind::PermissionDenied)
        });
        eventually("a memory reading", || {
            engine.snapshot().memory.reading.value().is_some()
        });
        assert_eq!(engine.shutdown(Duration::from_secs(5)), []);
    }

    #[test]
    fn collection_follows_demand_and_pause() {
        let runs = Arc::new(AtomicUsize::new(0));
        let engine = Engine::builder()
            .collector(Memory(Arc::clone(&runs)))
            .sampling(fast())
            .start()
            .expect("starts");
        thread::sleep(Duration::from_millis(50));
        assert_eq!(runs.load(Ordering::SeqCst), 0, "nothing requested it yet");

        let guard = engine.request(Topic::Memory);
        eventually("the first run", || runs.load(Ordering::SeqCst) >= 1);
        engine.set_paused(true);
        thread::sleep(Duration::from_millis(50));
        let paused_at = runs.load(Ordering::SeqCst);
        thread::sleep(Duration::from_millis(600));
        assert_eq!(runs.load(Ordering::SeqCst), paused_at);
        engine.set_paused(false);
        eventually("a run after resuming", || {
            runs.load(Ordering::SeqCst) > paused_at
        });

        drop(guard);
        thread::sleep(Duration::from_millis(50));
        let released_at = runs.load(Ordering::SeqCst);
        thread::sleep(Duration::from_millis(600));
        assert_eq!(runs.load(Ordering::SeqCst), released_at);
        assert!(
            engine.snapshot().memory.last_good.is_some(),
            "the cached value stays"
        );
    }

    struct Rates(Arc<AtomicUsize>);
    impl Collector for Rates {
        fn topic(&self) -> Topic {
            Topic::Memory
        }
        fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(memory(50).into())
        }
        fn warm_up(&self) -> Option<Duration> {
            (self.0.load(Ordering::SeqCst) == 1).then_some(Duration::from_millis(20))
        }
    }

    #[test]
    fn a_baseline_is_followed_up_early_and_only_once() {
        let runs = Arc::new(AtomicUsize::new(0));
        let engine = Engine::builder()
            .collector(Rates(Arc::clone(&runs)))
            .sampling(SamplingPolicy {
                mode: SamplingMode::Custom,
                custom_millis: [(Topic::Memory, 60_000)].into(),
                ..SamplingPolicy::default()
            })
            .start()
            .expect("starts");
        let _guard = engine.request(Topic::Memory);
        eventually("the second run", || runs.load(Ordering::SeqCst) >= 2);
        thread::sleep(Duration::from_millis(200));
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_view_that_opens_again_gets_a_new_value_soon() {
        let runs = Arc::new(AtomicUsize::new(0));
        let engine = Engine::builder()
            .collector(Memory(Arc::clone(&runs)))
            .sampling(SamplingPolicy {
                mode: SamplingMode::Custom,
                custom_millis: [(Topic::Memory, 60_000)].into(),
                ..SamplingPolicy::default()
            })
            .start()
            .expect("starts");
        let guard = engine.request(Topic::Memory);
        eventually("the first run", || runs.load(Ordering::SeqCst) == 1);
        drop(guard);
        thread::sleep(Duration::from_millis(50));
        let _guard = engine.request(Topic::Memory);
        eventually("a run after opening again", || {
            runs.load(Ordering::SeqCst) == 2
        });
    }

    struct BadHooks(Arc<AtomicUsize>);
    impl Collector for BadHooks {
        fn topic(&self) -> Topic {
            Topic::Memory
        }
        fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(memory(50).into())
        }
        fn warm_up(&self) -> Option<Duration> {
            panic!("bad hook")
        }
        fn suspend(&mut self) {
            panic!("bad hook")
        }
    }

    #[test]
    fn a_panic_in_a_hook_does_not_freeze_the_topic() {
        let runs = Arc::new(AtomicUsize::new(0));
        let engine = Engine::builder()
            .collector(BadHooks(Arc::clone(&runs)))
            .sampling(fast())
            .start()
            .expect("starts");
        let guard = engine.request(Topic::Memory);
        eventually("a second run", || runs.load(Ordering::SeqCst) >= 2);
        drop(guard);
        thread::sleep(Duration::from_millis(50));
        let released_at = runs.load(Ordering::SeqCst);
        let _guard = engine.request(Topic::Memory);
        eventually("a run after suspending", || {
            runs.load(Ordering::SeqCst) > released_at
        });
    }

    #[test]
    fn a_battery_slows_collection() {
        let runs = Arc::new(AtomicUsize::new(0));
        let engine = Engine::builder()
            .collector(Memory(Arc::clone(&runs)))
            .sampling(SamplingPolicy {
                mode: SamplingMode::RealTime,
                ..SamplingPolicy::default()
            })
            .on_battery(|| true)
            .start()
            .expect("starts");
        let _guard = engine.request(Topic::Memory);
        eventually("the first run", || runs.load(Ordering::SeqCst) == 1);
        // Real-time mode would run again after half a second.
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn sinks_see_every_update_and_are_flushed_at_shutdown() {
        let (runs, seen, flushed) = <(Arc<_>, Arc<_>, Arc<_>)>::default();
        let engine = Engine::builder()
            .collector(Memory(Arc::clone(&runs)))
            .sink(Counting(Arc::clone(&seen), Arc::clone(&flushed)))
            .sampling(fast())
            .start()
            .expect("starts");
        let _guard = engine.request(Topic::Memory);
        eventually("two runs", || runs.load(Ordering::SeqCst) >= 2);
        engine.shutdown(Duration::from_secs(5));
        assert_eq!(seen.load(Ordering::SeqCst), runs.load(Ordering::SeqCst));
        assert_eq!(flushed.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn old_values_become_stale_and_failures_keep_the_last_good_value() {
        let clock = ManualClock::new(0);
        let mut snapshot = Snapshot::default();
        snapshot.apply(&collect_once(&mut Memory(Arc::default()), &clock));
        let max_age = Duration::from_secs(3);
        assert!(
            snapshot
                .memory
                .fresh(clock.now(), max_age)
                .value()
                .is_some()
        );

        clock.advance(Duration::from_secs(4));
        let stale = snapshot.memory.fresh(clock.now(), max_age);
        assert_eq!(stale.reason().map(|r| r.kind), Some(UnavailableKind::Stale));

        snapshot.apply(&Update {
            topic: Topic::Memory,
            at: clock.now(),
            took: Duration::ZERO,
            result: Err(Unavailable::new(UnavailableKind::Error)),
        });
        assert!(snapshot.memory.reading.value().is_none());
        assert!(snapshot.memory.last_good.is_some());
        assert_eq!(snapshot.health[&Topic::Memory].consecutive_failures, 1);
    }

    #[test]
    fn a_payload_for_the_wrong_topic_is_rejected() {
        let mut snapshot = Snapshot::default();
        snapshot.apply(&Update {
            topic: Topic::Memory,
            at: ManualClock::new(0).now(),
            took: Duration::ZERO,
            result: Ok(StorageCapacitySample::default().into()),
        });
        assert!(snapshot.memory.reading.value().is_none());
        assert!(snapshot.storage_capacity.reading.value().is_none());
    }
}
