//! Speeds per application, measured by a helper with administrator rights.
//!
//! The helper runs only while an [`AppTrafficView`] exists, and Windows asks the user each time it
//! starts. Without it, SlothBar counts connections and says why there are no speeds.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use slothbar_core::sample::{ProcessKey, TransferRate};
use slothbar_core::{Unavailable, UnavailableKind};
use slothbar_traffic_helper::{Bytes, Traffic};

/// Whether speeds per application are measured. Clones share the state.
#[derive(Clone, Default)]
pub struct AppTraffic(Arc<Mutex<State>>);

/// What the helper is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AppTrafficStatus {
    /// Nobody asked for speeds.
    #[default]
    Off,
    /// The helper is starting. Windows may be showing its prompt.
    Asking,
    /// Speeds are measured.
    Measuring,
    /// The user declined, or something failed. [`AppTraffic::show`] tries again.
    Stopped(Unavailable),
}

#[derive(Default)]
struct State {
    views: usize,
    /// A thread is starting the helper or reading from it.
    working: bool,
    status: AppTrafficStatus,
    /// The sum of the reports since the collector last looked.
    pending: Option<Pending>,
}

/// Reports that may wait, about one a second. Nothing is measured if nobody takes them for so
/// long, for example because the user asked for speeds while measuring was paused.
const MAX_WAITING: u32 = 120;

#[derive(Default)]
struct Pending {
    reports: u32,
    elapsed: Duration,
    lost_events: u64,
    processes: HashMap<u32, Bytes>,
}

/// Keeps the helper running. Drop it when the view closes.
#[must_use = "the helper stops when this is dropped"]
pub struct AppTrafficView(AppTraffic);

impl Drop for AppTrafficView {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.views -= 1;
        if state.views == 0 {
            // The thread notices at the next report and closes the pipe, which ends the helper.
            state.status = AppTrafficStatus::Off;
            state.pending = None;
        }
    }
}

impl State {
    fn pause(&mut self) {
        if matches!(
            self.status,
            AppTrafficStatus::Asking | AppTrafficStatus::Measuring
        ) {
            self.pending = None;
            self.status = AppTrafficStatus::Stopped(
                Unavailable::new(UnavailableKind::Disabled)
                    .with_detail("Measuring was paused, which also ended the permission")
                    .with_recovery("Choose to show speeds again"),
            );
        }
    }
}

impl AppTraffic {
    /// Whether there is a helper. Without one, [`Self::show`] changes nothing. The Microsoft Store
    /// accepts no program that asks for administrator rights, so its version has none.
    #[must_use]
    pub fn supported() -> bool {
        #[cfg(windows)]
        return slothbar_native::package::family_name().is_none();
        #[cfg(not(windows))]
        false
    }

    /// Starts to measure, which makes Windows ask for administrator rights. Call it only after the
    /// user chose to see speeds per application. Returns at once.
    pub fn show(&self) -> AppTrafficView {
        let start = {
            let mut state = self.lock();
            state.views += 1;
            let idle = !matches!(
                state.status,
                AppTrafficStatus::Asking | AppTrafficStatus::Measuring
            );
            if idle && Self::supported() {
                state.status = AppTrafficStatus::Asking;
            }
            // A thread from a moment ago may still be there. It notices the new view.
            Self::supported() && !std::mem::replace(&mut state.working, true)
        };
        if start {
            #[cfg(windows)]
            session::start(self.clone());
        }
        AppTrafficView(self.clone())
    }

    /// What the helper is doing.
    #[must_use]
    pub fn status(&self) -> AppTrafficStatus {
        self.lock().status.clone()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes what was measured since the last call: `None` if there is nothing new.
    pub(crate) fn take(&self) -> Result<Option<Traffic>, Unavailable> {
        let mut state = self.lock();
        match &state.status {
            AppTrafficStatus::Off => Err(off()),
            AppTrafficStatus::Asking => Err(Unavailable::new(UnavailableKind::Pending)
                .with_detail("Waiting for your answer to the Windows prompt")),
            AppTrafficStatus::Measuring => Ok(state.pending.take().map(|sum| Traffic {
                elapsed: sum.elapsed,
                lost_events: sum.lost_events,
                processes: sum.processes.into_iter().collect(),
            })),
            AppTrafficStatus::Stopped(reason) => Err(reason.clone()),
        }
    }

    /// Adds a report. Returns whether anyone still wants them.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn add(&self, report: Traffic) -> bool {
        let mut state = self.lock();
        if state.views == 0 || matches!(state.status, AppTrafficStatus::Stopped(_)) {
            state.working = false;
            return false;
        }
        state.status = AppTrafficStatus::Measuring;
        let pending = state.pending.get_or_insert_default();
        pending.reports += 1;
        if pending.reports > MAX_WAITING {
            state.pause();
            state.working = false;
            return false;
        }
        pending.elapsed = pending.elapsed.saturating_add(report.elapsed);
        pending.lost_events = pending.lost_events.saturating_add(report.lost_events);
        for (pid, bytes) in report.processes {
            pending.processes.entry(pid).or_default().add(bytes);
        }
        true
    }

    /// Ends the helper because nothing is measured any more, although a view is still open. It
    /// does not start again by itself, because Windows would then ask without a click.
    pub(crate) fn pause(&self) {
        self.lock().pause();
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn stopped(&self, reason: Unavailable) {
        let mut state = self.lock();
        state.working = false;
        state.pending = None;
        if state.views > 0 {
            state.status = AppTrafficStatus::Stopped(reason);
        }
    }
}

/// Why there are no speeds until the user asks for them.
fn off() -> Unavailable {
    if AppTraffic::supported() {
        Unavailable::new(UnavailableKind::PermissionDenied)
            .with_detail("Windows shares the traffic of each application only with administrators")
            .with_recovery("Choose to show speeds. Windows asks for your permission each time")
    } else {
        Unavailable::new(UnavailableKind::Unsupported)
            .with_detail("This version cannot measure the traffic of each application here")
    }
}

/// Ties the helper's process ids to processes and adds up what they transferred.
#[derive(Default)]
pub(crate) struct Accounting {
    /// Owners at the previous sample, for processes that have ended since.
    owners: HashMap<u32, ProcessKey>,
    totals: BTreeMap<ProcessKey, Bytes>,
    rates: Option<Rates>,
}

#[derive(Default)]
struct Rates {
    processes: HashMap<ProcessKey, TransferRate>,
    unattributed: TransferRate,
}

impl Accounting {
    /// The processes whose start times are needed besides those with open sockets.
    pub(crate) fn wanted(&self, report: Option<&Traffic>) -> HashSet<u32> {
        let reported = report.iter().flat_map(|report| &report.processes);
        let known = self.totals.keys().map(|key| key.pid);
        reported.map(|(pid, _)| *pid).chain(known).collect()
    }

    /// Adds a report, if there is a new one.
    pub(crate) fn update(&mut self, report: Option<Traffic>, owners: &HashMap<u32, ProcessKey>) {
        if let Some(report) = report.filter(|report| !report.elapsed.is_zero()) {
            let mut amounts: HashMap<Option<ProcessKey>, Bytes> = HashMap::new();
            for (pid, bytes) in report.processes {
                let owner = owners.get(&pid).or_else(|| self.owners.get(&pid)).copied();
                amounts.entry(owner).or_default().add(bytes);
            }
            let seconds = report.elapsed.as_secs_f64();
            let rate = |bytes: Bytes| TransferRate {
                received: bytes.received as f64 / seconds,
                transmitted: bytes.sent as f64 / seconds,
            };
            let mut rates = Rates {
                unattributed: rate(amounts.remove(&None).unwrap_or_default()),
                ..Rates::default()
            };
            for (owner, bytes) in amounts {
                let Some(process) = owner else { continue };
                self.totals.entry(process).or_default().add(bytes);
                rates.processes.insert(process, rate(bytes));
            }
            self.rates = Some(rates);
        }
        // A process that has ended stays for as long as its last transfer is shown.
        let current = self.rates.as_ref().map(|rates| &rates.processes);
        self.totals.retain(|process, _| {
            owners.get(&process.pid) == Some(process)
                || current.is_some_and(|processes| processes.contains_key(process))
        });
        self.owners.clone_from(owners);
    }

    /// Processes that have transferred something.
    pub(crate) fn processes(&self) -> impl Iterator<Item = ProcessKey> {
        self.totals.keys().copied()
    }

    /// The speed and the total of a process. `None` before the first report.
    pub(crate) fn of(&self, process: ProcessKey) -> Option<(TransferRate, Bytes)> {
        let rates = self.rates.as_ref()?;
        Some((
            rates.processes.get(&process).copied().unwrap_or_default(),
            self.totals.get(&process).copied().unwrap_or_default(),
        ))
    }

    /// Traffic whose process ended before SlothBar saw it.
    pub(crate) fn unattributed(&self) -> Option<TransferRate> {
        self.rates.as_ref().map(|rates| rates.unattributed)
    }
}

#[cfg(windows)]
mod session {
    use std::hash::{BuildHasher, RandomState};
    use std::io;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::thread;
    use std::time::Duration;

    use slothbar_core::{Unavailable, UnavailableKind};
    use slothbar_native::{elevation, pipe::Receiver};
    use slothbar_traffic_helper::{FILE_NAME, Message, pipe_path};

    use super::AppTraffic;

    /// How long the helper may take to connect, and between reports.
    const TIMEOUT: Duration = Duration::from_secs(10);
    const CANCELLED: i32 = 1223;
    const ALREADY_EXISTS: i32 = 183;
    const NO_SYSTEM_RESOURCES: i32 = 1450;

    pub(super) fn start(traffic: AppTraffic) {
        let shared = traffic.clone();
        let started = thread::Builder::new()
            .name("traffic per application".to_owned())
            .spawn(move || {
                // After a panic the next view must still be able to start a helper.
                let result = catch_unwind(AssertUnwindSafe(|| run(&shared)))
                    .unwrap_or_else(|_| Err(io::ErrorKind::Other.into()));
                if let Err(error) = result {
                    tracing::warn!(%error, "speeds per application stopped");
                    shared.stopped(explain(&error));
                }
            });
        if let Err(error) = started {
            traffic.stopped(explain(&error));
        }
    }

    /// Reads reports until no view wants them. Closing the pipe ends the helper.
    fn run(traffic: &AppTraffic) -> io::Result<()> {
        let program = std::env::current_exe()?.with_file_name(FILE_NAME);
        if !program.is_file() {
            return Err(io::ErrorKind::NotFound.into());
        }
        let random = RandomState::new();
        let identifier = format!("{:016x}{:016x}", random.hash_one(0), random.hash_one(1));
        let path = pipe_path(&identifier).ok_or(io::ErrorKind::InvalidInput)?;
        let mut receiver = Receiver::create(&path, TIMEOUT)?;
        let helper = elevation::start(&program, &identifier)?;
        receiver.accept(&helper)?;
        loop {
            match Message::read_from(&mut receiver)? {
                Message::Traffic(report) => {
                    if !traffic.add(report) {
                        return Ok(());
                    }
                }
                Message::Failed(code) => {
                    return Err(io::Error::from_raw_os_error(code.cast_signed()));
                }
            }
        }
    }

    fn explain(error: &io::Error) -> Unavailable {
        let failed = |detail: String| {
            Unavailable::new(UnavailableKind::Error)
                .with_detail(detail)
                .with_recovery("Choose to show speeds again")
        };
        match (error.raw_os_error(), error.kind()) {
            (Some(CANCELLED), _) => Unavailable::new(UnavailableKind::PermissionDenied)
                .with_detail("Windows did not get your permission. Connections are still counted")
                .with_recovery("Choose to show speeds again if you change your mind"),
            (Some(ALREADY_EXISTS), _) => {
                failed("Another copy of SlothBar is measuring already".to_owned())
            }
            (Some(NO_SYSTEM_RESOURCES), _) => {
                failed("Too many programs are recording Windows events".to_owned())
            }
            (_, io::ErrorKind::NotFound) => Unavailable::new(UnavailableKind::Error)
                .with_detail(format!("{FILE_NAME} is missing from SlothBar's folder"))
                .with_recovery("Install SlothBar again"),
            (Some(code), _) => failed(format!("Windows reported error {code}")),
            (None, io::ErrorKind::TimedOut) => failed("The helper stopped answering".to_owned()),
            (None, _) => failed("The helper ended".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn key(pid: u32, start: u64) -> ProcessKey {
        ProcessKey { pid, start }
    }

    fn report(millis: u64, processes: &[(u32, u64, u64)]) -> Traffic {
        Traffic {
            elapsed: Duration::from_millis(millis),
            lost_events: 0,
            processes: processes
                .iter()
                .map(|&(pid, received, sent)| (pid, Bytes { received, sent }))
                .collect(),
        }
    }

    fn owners(keys: &[ProcessKey]) -> HashMap<u32, ProcessKey> {
        keys.iter().map(|key| (key.pid, *key)).collect()
    }

    #[test]
    fn two_applications_get_their_own_speeds_and_totals() {
        let mut accounting = Accounting::default();
        let (a, b, idle) = (key(1, 10), key(2, 20), key(3, 30));
        let owners = owners(&[a, b, idle]);
        assert_eq!(accounting.of(a), None, "nothing was measured yet");
        accounting.update(Some(report(500, &[(1, 1000, 10), (2, 50, 0)])), &owners);
        accounting.update(Some(report(2000, &[(1, 1000, 0)])), &owners);
        let (rate, total) = accounting.of(a).expect("is measured");
        assert!((rate.received - 500.0).abs() < 1e-9 && rate.transmitted == 0.0);
        assert_eq!((total.received, total.sent), (2000, 10));
        let (rate, total) = accounting.of(b).expect("is measured");
        assert!(rate.received == 0.0 && total.received == 50);
        // It could have been seen, so this zero is a measurement.
        assert_eq!(accounting.of(idle), Some(Default::default()));
        // Without a new report the last speed stays.
        accounting.update(None, &owners);
        assert!(accounting.of(a).expect("is measured").0.received > 0.0);
    }

    #[test]
    fn a_reused_process_id_starts_from_zero() {
        let mut accounting = Accounting::default();
        accounting.update(Some(report(1000, &[(1, 900, 0)])), &owners(&[key(1, 10)]));
        accounting.update(Some(report(1000, &[(1, 5, 0)])), &owners(&[key(1, 99)]));
        assert_eq!(
            accounting.of(key(1, 99)).map(|(_, total)| total.received),
            Some(5)
        );
        assert_eq!(accounting.processes().collect::<Vec<_>>(), [key(1, 99)]);
    }

    #[test]
    fn the_last_bytes_of_an_ended_process_are_not_lost() {
        let mut accounting = Accounting::default();
        let short = key(1, 10);
        accounting.update(None, &owners(&[short]));
        // Process 1 was seen before. Process 2 came and went between two samples.
        accounting.update(Some(report(1000, &[(1, 700, 0), (2, 30, 4)])), &owners(&[]));
        assert_eq!(
            accounting.of(short).map(|(_, total)| total.received),
            Some(700)
        );
        let unknown = accounting.unattributed().expect("is measured");
        assert!((unknown.received - 30.0).abs() < 1e-9 && (unknown.transmitted - 4.0).abs() < 1e-9);
        accounting.update(Some(report(1000, &[])), &owners(&[]));
        assert_eq!(accounting.processes().count(), 0, "ended processes go away");
    }

    #[test]
    fn reports_stop_with_the_last_view() {
        let traffic = AppTraffic::default();
        // As on Windows, where a thread does this.
        traffic.lock().views = 2;
        traffic.lock().working = true;
        let views = [
            AppTrafficView(traffic.clone()),
            AppTrafficView(traffic.clone()),
        ];
        assert!(traffic.add(report(1000, &[(1, 1, 0)])));
        assert!(traffic.add(report(1000, &[(2, 1, 0)])));
        assert_eq!(traffic.status(), AppTrafficStatus::Measuring);
        let taken = traffic.take().expect("measures").expect("has a report");
        assert_eq!(
            (taken.elapsed, taken.processes.len()),
            (Duration::from_secs(2), 2)
        );
        assert_eq!(traffic.take(), Ok(None));
        let [first, second] = views;
        drop(first);
        assert_eq!(traffic.status(), AppTrafficStatus::Measuring);
        drop(second);
        assert_eq!(traffic.status(), AppTrafficStatus::Off);
        assert!(!traffic.add(report(1000, &[(1, 1, 0)])));
        assert!(traffic.take().is_err());
        assert!(!traffic.lock().working);
    }

    #[test]
    fn reports_do_not_pile_up_while_nothing_collects_them() {
        // A pinned overlay keeps the helper running while measuring is paused.
        let traffic = AppTraffic::default();
        traffic.lock().views = 1;
        let _view = AppTrafficView(traffic.clone());
        for _ in 0..MAX_WAITING {
            assert!(traffic.add(report(1000, &[(1, 10, 1), (2, 20, 2)])));
        }
        let taken = traffic.take().expect("measures").expect("has a report");
        assert_eq!(taken.processes.len(), 2, "one entry per process is enough");
        assert_eq!(
            taken
                .processes
                .iter()
                .map(|(_, bytes)| bytes.received)
                .sum::<u64>(),
            u64::from(MAX_WAITING) * 30
        );
        for _ in 0..MAX_WAITING {
            assert!(traffic.add(report(1000, &[(1, 10, 1)])));
        }
        assert!(!traffic.add(report(1000, &[(1, 10, 1)])), "the helper ends");
        assert!(matches!(traffic.status(), AppTrafficStatus::Stopped(_)));
    }

    #[test]
    fn pausing_ends_the_helper_until_the_user_asks_again() {
        let traffic = AppTraffic::default();
        traffic.lock().views = 1;
        traffic.lock().working = true;
        let view = AppTrafficView(traffic.clone());
        assert!(traffic.add(report(1000, &[(1, 10, 1)])));
        traffic.pause();
        assert!(!traffic.add(report(1000, &[(1, 10, 1)])), "the helper ends");
        assert!(!traffic.lock().working, "a new one can start");
        let reason = traffic.take().expect_err("nothing is measured");
        assert_eq!(reason.kind, UnavailableKind::Disabled);
        traffic.pause();
        drop(view);
        assert_eq!(traffic.status(), AppTrafficStatus::Off);
        traffic.pause();
        assert_eq!(traffic.status(), AppTrafficStatus::Off, "nothing to end");
    }

    #[test]
    fn absurd_reports_do_not_stop_measuring() {
        let traffic = AppTraffic::default();
        traffic.lock().views = 1;
        let _view = AppTrafficView(traffic.clone());
        for _ in 0..2 {
            assert!(traffic.add(Traffic {
                elapsed: Duration::MAX,
                lost_events: u64::MAX,
                processes: vec![(
                    1,
                    Bytes {
                        received: u64::MAX,
                        sent: u64::MAX
                    }
                )],
            }));
        }
        let sum = traffic.take().expect("measures").expect("has a report");
        let mut accounting = Accounting::default();
        accounting.update(Some(sum), &owners(&[key(1, 10)]));
        assert!(accounting.of(key(1, 10)).is_some());
    }

    #[test]
    fn a_refusal_is_shown_and_can_be_repeated() {
        let traffic = AppTraffic::default();
        traffic.lock().views = 1;
        let view = AppTrafficView(traffic.clone());
        let reason = Unavailable::new(UnavailableKind::PermissionDenied);
        traffic.stopped(reason.clone());
        assert_eq!(traffic.take(), Err(reason.clone()));
        assert_eq!(traffic.status(), AppTrafficStatus::Stopped(reason));
        drop(view);
        assert_eq!(traffic.status(), AppTrafficStatus::Off);
    }

    #[test]
    fn a_long_interval_does_not_end_the_helper() {
        // "Network by application" can be measured every five minutes in Settings.
        let sampling = slothbar_core::sampling::SamplingPolicy {
            mode: slothbar_core::sampling::SamplingMode::Custom,
            custom_millis: BTreeMap::from([(slothbar_core::Topic::ProcessNetwork, 300_000)]),
            ..Default::default()
        };
        let interval = sampling.interval(slothbar_core::Topic::ProcessNetwork, false);
        let traffic = AppTraffic::default();
        traffic.lock().views = 1;
        let _view = AppTrafficView(traffic.clone());
        for second in 0..interval.as_secs() {
            assert!(
                traffic.add(report(1000, &[(1, 10, 1)])),
                "ended after {second} of {interval:?}"
            );
        }
    }
}
