use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use jiff::tz::TimeZone;
use slothbar_analytics::calendar::{Calendar, Period};
use slothbar_analytics::report::Report;
use slothbar_analytics::view::{StorageView, UsageView};
use slothbar_core::settings::Settings;
use slothbar_core::usage::{PlanScope, ReportFormat};
use slothbar_core::{Clock, Demand, DemandGuard, Topic};
use slothbar_notifications::{Dispatcher, Notifier};
use slothbar_storage::{DeletionPreview, History, Recorder, RecorderOptions, StorageError};

use crate::{UsageQueries, plan_alerts};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// The recorder writes just after each minute. Reading a little later sees the new rows.
const AFTER_MINUTE: i64 = 5_000;
/// Scheduled reports missed while `SlothBar` was not running are written for this many periods. The
/// limit keeps a clock that is years ahead from filling the folder.
const MAX_MISSED_REPORTS: usize = 100;
/// Missed reports written at once. The rest follow a minute later.
const REPORTS_AT_ONCE: usize = 12;

type Task = Box<dyn FnOnce(&mut Worker) + Send>;
type Wake = Arc<dyn Fn() + Send + Sync>;

/// What a [`UsageService`] needs.
pub struct ServiceConfig {
    /// The history database.
    pub path: PathBuf,
    /// Records into the same database.
    pub recorder: Recorder,
    /// The clock.
    pub clock: Arc<dyn Clock>,
    /// Reads the computer's time zone, used unless the user chose another. It is called once a
    /// minute, because people travel. With `None` the last known one stays in use.
    pub system_zone: Box<dyn Fn() -> Option<TimeZone> + Send>,
    /// Shows quota alerts.
    pub notifier: Box<dyn Notifier>,
    /// Keeps the topics measured that history needs.
    pub demand: Demand,
    /// Called on the service's thread when there is something new to show. It must return at
    /// once.
    pub on_change: Box<dyn Fn() + Send + Sync>,
}

/// Keeps usage up to date in the background and answers queries.
///
/// It wakes once a minute, and otherwise only when asked. No method waits for the disk.
pub struct UsageService {
    view: Arc<Mutex<Arc<UsageView>>>,
    tasks: Option<Sender<Task>>,
    wake: Wake,
    worker: Option<JoinHandle<()>>,
}

/// The answer to a query, once it is ready.
#[derive(Debug)]
pub struct Answer<T> {
    receiver: Receiver<Result<T, String>>,
    value: Option<Result<T, String>>,
}

impl<T> Answer<T> {
    /// The answer, or `None` while it is being worked on. Call it on each redraw. The service asks
    /// for one when the answer is ready.
    pub fn get(&mut self) -> Option<&Result<T, String>> {
        if self.value.is_none() {
            self.value = match self.receiver.try_recv() {
                Ok(value) => Some(value),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Err("The request was canceled.".into())),
            };
        }
        self.value.as_ref()
    }

    /// Waits for the answer. For tests and tools without a window.
    ///
    /// # Errors
    ///
    /// Returns the reason when the query failed.
    pub fn wait(self) -> Result<T, String> {
        self.value.unwrap_or_else(|| {
            self.receiver
                .recv()
                .unwrap_or_else(|_| Err("The request was canceled.".into()))
        })
    }
}

impl UsageService {
    /// Starts the background thread.
    ///
    /// # Errors
    ///
    /// Returns an error if the database cannot be opened for reading or the thread cannot start.
    pub fn start(config: ServiceConfig, settings: &Settings) -> Result<Self, StorageError> {
        let view = Arc::default();
        let wake: Wake = Arc::from(config.on_change);
        let mut worker = Worker {
            queries: UsageQueries::new(
                History::open_read_only(&config.path)?,
                Calendar::new(TimeZone::UTC, settings.usage.week_start),
            ),
            path: config.path,
            dispatcher: Dispatcher::new(config.notifier, config.recorder.clone()),
            recorder: config.recorder,
            clock: config.clock,
            zone: (config.system_zone)().unwrap_or(TimeZone::UTC),
            system_zone: config.system_zone,
            demand: config.demand,
            guards: Vec::new(),
            settings: settings.clone(),
            setting_problems: Vec::new(),
            backup_failed_at: None,
            skipped_reports: false,
            view: Arc::clone(&view),
            wake: Arc::clone(&wake),
        };
        worker.apply(settings.clone());
        let (tasks, receiver) = channel::<Task>();
        let thread = thread::Builder::new()
            .name("usage".to_owned())
            .spawn(move || worker.run(&receiver))?;
        Ok(Self {
            view,
            tasks: Some(tasks),
            wake,
            worker: Some(thread),
        })
    }

    /// The latest view. Returns at once.
    #[must_use]
    pub fn view(&self) -> Arc<UsageView> {
        Arc::clone(&self.view.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Applies changed settings, and renews the view.
    pub fn set_settings(&self, settings: &Settings) {
        let settings = settings.clone();
        self.run(move |worker| {
            worker.apply(settings);
            worker.tick();
        });
    }

    /// Renews the view now instead of within a minute.
    pub fn refresh(&self) {
        self.run(Worker::tick);
    }

    /// Runs `query` in the background. The second argument is the current time in UTC
    /// milliseconds.
    pub fn query<T: Send + 'static>(
        &self,
        query: impl FnOnce(&UsageQueries, i64) -> Result<T, StorageError> + Send + 'static,
    ) -> Answer<T> {
        self.ask(move |worker| {
            let now = worker.now();
            query(&worker.queries, now).map_err(|error| error.to_string())
        })
    }

    /// Writes a report on `period` into `folder` and returns the new file. An earlier one stays,
    /// because it can be about other adapters.
    pub fn export(
        &self,
        title: String,
        scope: PlanScope,
        period: Period,
        format: ReportFormat,
        folder: PathBuf,
    ) -> Answer<PathBuf> {
        self.ask(move |worker| {
            let now = worker.now();
            let report = worker
                .queries
                .report(&title, &scope, period, now)
                .map_err(|error| error.to_string())?;
            let target = unused(&folder.join(report.export_name(format)));
            worker.save(&report, format, &target)?;
            Ok(target)
        })
    }

    /// Deletes what `preview` describes, and every backup. Call it only after the user saw the
    /// preview and confirmed.
    pub fn delete(&self, preview: DeletionPreview) -> Answer<()> {
        self.ask(move |worker| {
            let result = worker.recorder.delete(&preview.scope);
            worker.tick();
            result.map_err(|error| error.to_string())
        })
    }

    /// Makes a backup now.
    pub fn back_up(&self) -> Answer<()> {
        self.ask(|worker| {
            let result = worker.queries.history().back_up();
            worker.tick();
            result.map_err(|error| error.to_string())
        })
    }

    /// Replaces the history with the last backup. Call it only after the user confirmed.
    pub fn restore_backup(&self) -> Answer<()> {
        self.ask(|worker| {
            let result = worker.recorder.restore_backup();
            worker.tick();
            result.map_err(|error| error.to_string())
        })
    }

    fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Worker) -> Result<T, String> + Send + 'static,
    ) -> Answer<T> {
        let (sender, receiver) = channel();
        let wake = Arc::clone(&self.wake);
        self.run(move |worker| {
            // The view that asked may be closed by now.
            let _ = sender.send(work(worker));
            wake();
        });
        Answer {
            receiver,
            value: None,
        }
    }

    fn run(&self, task: impl FnOnce(&mut Worker) + Send + 'static) {
        if let Some(tasks) = &self.tasks {
            // Without a worker the task is dropped, and its answer reports that.
            let _ = tasks.send(Box::new(task));
        }
    }
}

impl Drop for UsageService {
    fn drop(&mut self) {
        // The worker ends when the channel closes, after the task it is working on.
        self.tasks = None;
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::error!("the usage service panicked");
        }
    }
}

struct Worker {
    path: PathBuf,
    queries: UsageQueries,
    dispatcher: Dispatcher<Box<dyn Notifier>, Recorder>,
    recorder: Recorder,
    clock: Arc<dyn Clock>,
    system_zone: Box<dyn Fn() -> Option<TimeZone> + Send>,
    zone: TimeZone,
    demand: Demand,
    guards: Vec<DemandGuard>,
    settings: Settings,
    setting_problems: Vec<String>,
    backup_failed_at: Option<i64>,
    /// Whether more reports were missed than can be made up for.
    skipped_reports: bool,
    view: Arc<Mutex<Arc<UsageView>>>,
    wake: Wake,
}

impl Worker {
    fn now(&self) -> i64 {
        self.clock.now().unix_millis
    }

    fn run(&mut self, tasks: &Receiver<Task>) {
        self.tick();
        loop {
            let into_minute = (self.now() - AFTER_MINUTE).rem_euclid(MINUTE);
            let wait = u64::try_from(MINUTE - into_minute).unwrap_or(1).max(1_000);
            match tasks.recv_timeout(Duration::from_millis(wait)) {
                Ok(task) => task(self),
                Err(RecvTimeoutError::Timeout) => self.tick(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn apply(&mut self, settings: Settings) {
        self.recorder.set_options(RecorderOptions {
            retention: settings.usage.retention,
            applications: settings.application_history,
            disk_use: settings.usage.record_disk_use,
            disk_health: settings.usage.record_metrics,
        });
        let mut topics = vec![Topic::Network];
        if settings.usage.record_metrics {
            topics.extend([Topic::Cpu, Topic::Memory, Topic::Gpu, Topic::DiskHealth]);
        }
        if settings.application_history {
            topics.extend([Topic::Processes, Topic::ProcessGpu, Topic::ProcessNetwork]);
        }
        if settings.usage.record_disk_use {
            topics.push(Topic::Processes);
        }
        // Ask for the new topics before releasing the old ones, so that shared ones keep running.
        self.guards = topics
            .into_iter()
            .map(|topic| self.demand.request(topic))
            .collect();
        self.settings = settings;
        self.use_calendar();
    }

    fn use_calendar(&mut self) {
        let usage = &self.settings.usage;
        let (calendar, problem) = Calendar::from_settings(usage, self.zone.clone());
        self.queries.set_calendar(calendar);
        self.setting_problems = usage.problems();
        self.setting_problems.extend(problem);
    }

    /// Renews the view, sends alerts, and writes due reports and backups.
    fn tick(&mut self) {
        let now = self.now();
        if let Some(zone) = (self.system_zone)().filter(|zone| *zone != self.zone) {
            self.zone = zone;
            self.use_calendar();
        }
        let mut problems = self.setting_problems.clone();
        let periods = self.queries.periods(now).unwrap_or_else(|error| {
            problems.push(format!("Usage could not be read: {error}."));
            Vec::new()
        });
        let mut plans = Vec::with_capacity(self.settings.usage.plans.len());
        for plan in &self.settings.usage.plans {
            let status = match self.queries.plan_status(plan, now) {
                Ok(status) => status,
                Err(error) => {
                    problems.push(format!(
                        "The plan \"{}\" could not be checked: {error}.",
                        plan.name
                    ));
                    continue;
                }
            };
            for alerts in plan_alerts(plan, &status, self.settings.units) {
                if let Err(error) = self.dispatcher.dispatch_highest(&alerts) {
                    tracing::warn!(%error, "a data limit alert could not be shown");
                    problems.extend(alerts.last().map(|alert| {
                        format!(
                            "{}. {} The system did not show this as a notification.",
                            alert.title, alert.body
                        )
                    }));
                }
            }
            plans.push(status);
        }
        if self.settings.usage.record_metrics {
            match self.queries.history().disk_incidents(now) {
                Ok(incidents) => {
                    for alert in incidents.into_iter().map(crate::alerts::disk_alert) {
                        if self.dispatcher.dispatch(&alert).is_err() {
                            problems.push(format!("{}. {}", alert.title, alert.body));
                        }
                    }
                }
                Err(error) => {
                    problems.push(format!("Disk health warnings could not be read ({error})."))
                }
            }
        }
        if let Err(error) = self.write_due_reports(now) {
            problems.push(format!("A scheduled report could not be written: {error}."));
        }
        if self.skipped_reports {
            problems.push(format!(
                "Reports are written for the last {MAX_MISSED_REPORTS} periods at most, so older \
                 ones are missing. You can still export them."
            ));
        }
        if let Err(error) = self.back_up_daily(now) {
            problems.push(format!("History could not be backed up: {error}."));
        }
        let history = self.queries.history();
        let size = history.size();
        let view = UsageView {
            updated_at: now,
            time_zone: self.queries.calendar().zone_name(),
            periods,
            plans,
            storage: StorageView {
                database: size.database,
                copies: size.copies,
                backed_up_at: history.backed_up_at(),
            },
            problems,
        };
        *self.view.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(view);
        (self.wake)();
    }

    fn back_up_daily(&mut self, now: i64) -> Result<(), StorageError> {
        let history = self.queries.history();
        // A time far in the future means that the clock was wrong, so it does not count.
        let recent = |then: Option<i64>, limit: i64| {
            then.is_some_and(|then| (-HOUR..limit).contains(&(now - then)))
        };
        if recent(history.backed_up_at(), DAY) || recent(self.backup_failed_at, HOUR) {
            return Ok(());
        }
        let result = history.back_up();
        self.backup_failed_at = result.is_err().then_some(now);
        result
    }

    fn write_due_reports(&mut self, now: i64) -> Result<(), String> {
        let schedule = &self.settings.usage.reports;
        if !schedule.enabled {
            return Ok(());
        }
        let calendar = self.queries.calendar();
        // Wait until the last minute of the finished period is certainly written.
        let current = calendar.period(&schedule.cycle, now - 2 * MINUTE);
        let text = |error: StorageError| error.to_string();
        let done = self.queries.history().reported_until().map_err(text)?;
        let Some(done) = done.filter(|done| *done <= now) else {
            // The first report covers the first period that ends while the schedule is on.
            return self
                .recorder
                .set_reported_until(current.range.start())
                .map_err(text);
        };
        let mut due = Vec::new();
        let mut period = current;
        while due.len() < MAX_MISSED_REPORTS {
            period = calendar.previous(&schedule.cycle, &period);
            if period.range.end() <= done {
                break;
            }
            due.push(period);
        }
        self.skipped_reports |= due.len() == MAX_MISSED_REPORTS
            && calendar.previous(&schedule.cycle, &period).range.end() > done;
        let folder = schedule
            .folder
            .clone()
            .unwrap_or_else(|| self.path.with_file_name("reports"));
        for period in due.into_iter().rev().take(REPORTS_AT_ONCE) {
            let report = self
                .queries
                .report("All adapters", &PlanScope::Automatic, period, now)
                .map_err(text)?;
            for format in &schedule.formats {
                self.save(&report, *format, &folder.join(report.file_name(*format)))?;
            }
            self.recorder
                .set_reported_until(period.range.end())
                .map_err(text)?;
        }
        Ok(())
    }

    /// Writes a report so that the folder never holds half a file.
    fn save(&self, report: &Report, format: ReportFormat, target: &Path) -> Result<(), String> {
        let bytes = report.export(format, self.settings.units);
        let temporary = target.with_extension("new");
        target
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&temporary, bytes))
            .and_then(|()| fs::rename(&temporary, target))
            .map_err(|error| error.to_string())
    }
}

/// `path`, or if it is taken, the first free one of `name-2.csv`, `name-3.csv` and so on.
fn unused(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let mut free = path.to_owned();
    let mut number = 1_u32;
    while free.exists() {
        number += 1;
        free = path.with_file_name(format!("{stem}-{number}.{extension}"));
    }
    free
}
