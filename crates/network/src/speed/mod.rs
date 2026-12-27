//! Speed tests, started by the user or a schedule.
//!
//! Nothing is sent until the user has chosen a server. A test uses the whole connection for about
//! twenty seconds, so it is not a collector with a fixed interval: [`SpeedTester`] owns a thread
//! that sleeps until a test is wanted.

mod control;
mod librespeed;
mod ndt7;
mod schedule;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use slothbar_core::settings::{SpeedTestServer, SpeedTestSettings};
use slothbar_core::speed::{SpeedTestProgress, SpeedTestResult, SpeedTestStatus, SpeedTestTrigger};
use slothbar_core::{Clock, Reading, Unavailable, UnavailableKind};

use control::{Control, Direction};
use schedule::Schedule;

/// The longest sleep. A computer that was suspended may not count that time, so a later look at
/// the clock is needed.
const LONGEST_SLEEP: Duration = Duration::from_secs(600);

/// The numbers of one test.
struct Measured {
    download: Reading<f64>,
    upload: Reading<f64>,
    latency_millis: Reading<f64>,
    limited: bool,
}

fn failed(detail: &'static str) -> Unavailable {
    Unavailable::new(UnavailableKind::Error).with_detail(detail)
}

/// Whether a speed test is using the connection right now. Other checks would only measure the
/// test.
#[derive(Clone, Debug, Default)]
pub struct TestRunning(Arc<AtomicBool>);

impl TestRunning {
    pub(crate) fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub(crate) fn set(&self, running: bool) {
        self.0.store(running, Ordering::Relaxed);
    }
}

/// Runs a test against a server.
type Run = dyn Fn(&SpeedTestServer, &Control) -> Result<Measured, Unavailable> + Send + Sync;
/// Whether an automatic test may use the connection now.
type MayRun = dyn Fn() -> bool + Send + Sync;

/// Runs speed tests in the background, one at a time. Dropping it cancels a running test.
pub struct SpeedTester {
    shared: Arc<Shared>,
}

struct Shared {
    clock: Arc<dyn Clock>,
    running: TestRunning,
    on_change: Arc<dyn Fn() + Send + Sync>,
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    settings: SpeedTestSettings,
    schedule: Schedule,
    /// The user asked for a test that has not started.
    requested: bool,
    test: Option<(SpeedTestTrigger, Arc<Control>)>,
    latest: Option<SpeedTestResult>,
    problem: Option<Unavailable>,
    closing: bool,
}

impl SpeedTester {
    /// Starts the background thread. `previous` are stored results, oldest first.
    ///
    /// `on_change` is called when [`Self::status`] changes, several times a second during a test.
    /// `on_result` receives every completed test, to store it. Both run on the test's threads.
    #[must_use]
    pub fn new(
        clock: Arc<dyn Clock>,
        running: TestRunning,
        previous: &[SpeedTestResult],
        on_change: impl Fn() + Send + Sync + 'static,
        on_result: impl FnMut(&SpeedTestResult) + Send + 'static,
    ) -> Self {
        Self::with(
            clock,
            running,
            previous,
            Arc::new(on_change),
            Box::new(on_result),
            Box::new(run),
            Box::new(may_run_unasked),
        )
    }

    fn with(
        clock: Arc<dyn Clock>,
        running: TestRunning,
        previous: &[SpeedTestResult],
        on_change: Arc<dyn Fn() + Send + Sync>,
        on_result: Box<dyn FnMut(&SpeedTestResult) + Send>,
        run: Box<Run>,
        may_run: Box<MayRun>,
    ) -> Self {
        let scheduled = previous
            .iter()
            .filter(|result| result.trigger == SpeedTestTrigger::Scheduled)
            .map(|result| result.finished_at)
            .collect();
        let shared = Arc::new(Shared {
            clock,
            running,
            on_change,
            state: Mutex::new(State {
                schedule: Schedule::new(scheduled),
                latest: previous.last().cloned(),
                ..State::default()
            }),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        let spawned = thread::Builder::new()
            .name("speed-test".to_owned())
            .spawn(move || worker.work(on_result, &*run, &*may_run));
        if spawned.is_err() {
            let mut state = shared.lock();
            state.closing = true;
            state.problem = Some(failed("The system has no room for another thread"));
        }
        Self { shared }
    }

    /// Applies changed settings. A running test ends if its server was replaced or removed.
    pub fn set(&self, mut settings: SpeedTestSettings) {
        settings.normalize();
        let now = self.shared.now();
        let mut state = self.shared.lock();
        if settings.server != state.settings.server {
            state.requested = false;
            state.problem = None;
            if let Some((_, control)) = &state.test {
                control.cancel();
            }
        }
        let per_day = if settings.server.is_some() {
            settings.per_day
        } else {
            0
        };
        state.schedule.set(per_day, now);
        state.settings = settings;
        drop(state);
        self.shared.changed();
    }

    /// Starts a test now. A test that is already running continues.
    ///
    /// # Errors
    ///
    /// Returns the reason if the user has not chosen a server.
    pub fn start(&self) -> Result<(), Unavailable> {
        let mut state = self.shared.lock();
        if state.settings.server.is_none() {
            return Err(Unavailable::new(UnavailableKind::Disabled)
                .with_detail("No speed test server is chosen")
                .with_recovery("Choose one in Settings"));
        }
        if state.closing {
            return Err(state
                .problem
                .clone()
                .unwrap_or_else(|| failed("Speed tests have stopped")));
        }
        state.requested |= state.test.is_none();
        drop(state);
        self.shared.changed();
        Ok(())
    }

    /// Ends the running test without a result.
    pub fn cancel(&self) {
        let mut state = self.shared.lock();
        state.requested = false;
        if let Some((_, control)) = &state.test {
            control.cancel();
        }
        drop(state);
        self.shared.changed();
    }

    /// Forgets the latest result, after the user deleted what was saved.
    pub fn forget(&self) {
        self.shared.lock().latest = None;
        self.shared.changed();
    }

    /// What to show.
    #[must_use]
    pub fn status(&self) -> SpeedTestStatus {
        let state = self.shared.lock();
        SpeedTestStatus {
            running: state.test.as_ref().map(|(trigger, control)| {
                let (phase, bits_per_second) = control.view();
                SpeedTestProgress {
                    trigger: *trigger,
                    phase,
                    bits_per_second,
                    received: control.bytes(Direction::Download),
                    transmitted: control.bytes(Direction::Upload),
                }
            }),
            latest: state.latest.clone(),
            problem: state.problem.clone(),
            next_scheduled: state.schedule.next(),
        }
    }
}

impl Drop for SpeedTester {
    fn drop(&mut self) {
        // The thread is not joined: a server that hangs must not delay quitting.
        let mut state = self.shared.lock();
        state.closing = true;
        if let Some((_, control)) = &state.test {
            control.cancel();
        }
        drop(state);
        self.shared.wake.notify_all();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn now(&self) -> i64 {
        self.clock.now().unix_millis
    }

    fn changed(&self) {
        self.wake.notify_all();
        (self.on_change)();
    }

    fn work(
        &self,
        mut on_result: Box<dyn FnMut(&SpeedTestResult) + Send>,
        run: &Run,
        may_run: &MayRun,
    ) {
        while let Some((trigger, server, control)) = self.next_test(may_run) {
            self.running.set(true);
            (self.on_change)();
            let measured = run(&server, &control);
            self.running.set(false);

            let mut state = self.lock();
            state.test = None;
            let mut result = None;
            match measured {
                _ if control.is_cancelled() => {}
                Ok(measured) => {
                    let completed = SpeedTestResult {
                        finished_at: self.now(),
                        trigger,
                        server: server_name(&server),
                        download: measured.download,
                        upload: measured.upload,
                        latency_millis: measured.latency_millis,
                        received: control.bytes(Direction::Download),
                        transmitted: control.bytes(Direction::Upload),
                        limited: measured.limited,
                    };
                    state.problem = None;
                    state.latest = Some(completed.clone());
                    result = Some(completed);
                }
                Err(reason) => state.problem = Some(reason),
            }
            drop(state);
            if let Some(result) = result {
                on_result(&result);
            }
            (self.on_change)();
        }
    }

    /// Sleeps until a test is wanted. Returns `None` once the tester is dropped.
    fn next_test(
        &self,
        may_run: &MayRun,
    ) -> Option<(SpeedTestTrigger, SpeedTestServer, Arc<Control>)> {
        let mut state = self.lock();
        loop {
            if state.closing {
                return None;
            }
            let mut trigger = None;
            if std::mem::take(&mut state.requested) {
                trigger = Some(SpeedTestTrigger::Manual);
            } else if state.schedule.is_due(self.now()) {
                // The system may take a moment to answer, and views must not wait for that.
                drop(state);
                let allowed = may_run();
                state = self.lock();
                if state.closing || state.schedule.next().is_none() {
                    continue;
                }
                if allowed {
                    state.schedule.started(self.now());
                    trigger = Some(SpeedTestTrigger::Scheduled);
                } else {
                    state.schedule.postpone(self.now());
                }
            }
            if let (Some(trigger), Some(server)) = (trigger, state.settings.server.clone()) {
                let control = Arc::new(Control::new(
                    u64::from(state.settings.limit_megabytes) * 1_000_000,
                    Arc::clone(&self.on_change),
                ));
                state.test = Some((trigger, Arc::clone(&control)));
                return Some((trigger, server, control));
            }
            state = match state.schedule.next() {
                None => self
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(next) => {
                    let left = u64::try_from(next - self.now()).unwrap_or(0);
                    let sleep = Duration::from_millis(left + 1).min(LONGEST_SLEEP);
                    self.wake
                        .wait_timeout(state, sleep)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
    }
}

fn server_name(server: &SpeedTestServer) -> String {
    match server {
        SpeedTestServer::MLab => "M-Lab".to_owned(),
        SpeedTestServer::LibreSpeed(address) => librespeed::Server::parse(address)
            .map_or_else(|_| "LibreSpeed".to_owned(), |server| server.name),
    }
}

fn run(server: &SpeedTestServer, control: &Control) -> Result<Measured, Unavailable> {
    match server {
        SpeedTestServer::MLab => ndt7::run(control),
        SpeedTestServer::LibreSpeed(address) => {
            librespeed::run(&librespeed::Server::parse(address)?, control)
        }
    }
}

/// Automatic tests stay off connections that are paid by volume, and wait for a network.
fn may_run_unasked() -> bool {
    crate::system::metered() != Some(true)
        && crate::system::link_state().is_ok_and(|link| link.default_route != Some(false))
}
