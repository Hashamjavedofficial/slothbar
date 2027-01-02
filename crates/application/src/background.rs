//! Everything that keeps running while no window is open.
//!
//! [`Background`] lives in `main` and outlasts the window. Closing the window frees its memory,
//! while the engine, the recorder and the tray icon continue. See [`Background::wait`].

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use slothbar_core::activity::ActivityLog;
use slothbar_core::layout::Placement;
use slothbar_core::settings::Settings;
use slothbar_core::shortcut::{ShortcutAction, Shortcuts};
use slothbar_core::speed::SpeedTestStatus;
use slothbar_core::{
    Clock, DemandGuard, Engine, Reading, SessionId, Snapshot, SystemClock, Topic, Unavailable,
};
use slothbar_network::{AppTraffic, Shared, SpeedTester};
use slothbar_notifications::Notifier;
use slothbar_platform::autostart::{self, Autostart, AutostartState};
use slothbar_platform::awake::uptime;
use slothbar_platform::bell::Bell;
use slothbar_platform::end::EndRequest;
use slothbar_platform::instance::{self, Claim, Instance};
use slothbar_platform::shortcut::{self, ShortcutListener};
use slothbar_platform::tray::Wake;
use slothbar_platform::{Shell, ShellError};
use slothbar_storage::{History, Recorder, RecorderOptions, Recovery, load_settings};
use slothbar_ui::records::{Forget, Question};
use slothbar_ui::{Action, Host, Notice};
use slothbar_usage::{ServiceConfig, UsageService};

use crate::recorded::Recorded;
use crate::records::{NOTHING_SAVED, Records, Report};
use crate::saved::{Opened, Recording, Reopening};
use crate::settings_file::SettingsFile;
use crate::strip::TaskbarStrip;
use crate::tray::{Request, TrayIcon};

/// How long the tray may be missing before the window opens instead. A desktop takes a few seconds
/// to show its tray at sign-in, and to bring it back when its shell restarts.
const TRAY_GRACE: Duration = Duration::from_secs(15);

/// Wakes whichever part of the application is waiting: the open window, or `main`.
#[derive(Clone)]
pub struct Waker {
    shared: Arc<WakerState>,
}

struct WakerState {
    pending: Mutex<Pending>,
    bell: Bell,
}

#[derive(Default)]
struct Pending {
    woken: bool,
    window: Option<egui::Context>,
    strip: Option<Wake>,
}

impl Waker {
    fn new() -> Result<Self, ShellError> {
        Ok(Self {
            shared: Arc::new(WakerState {
                pending: Mutex::default(),
                bell: Bell::new()?,
            }),
        })
    }

    /// Reports a change. Several changes close together cause one repaint.
    pub fn wake(&self) {
        let mut pending = self.lock();
        pending.woken = true;
        if let Some(window) = &pending.window {
            window.request_repaint_after(Duration::from_millis(50));
        }
        drop(pending);
        self.shared.bell.ring();
    }

    /// Reports new measurements, which the strip on the taskbar shows too.
    fn measured(&self) {
        let strip = self.lock().strip.clone();
        if let Some(refresh) = strip {
            refresh();
        }
        self.wake();
    }

    fn set_strip(&self, refresh: Option<Wake>) {
        self.lock().strip = refresh;
    }

    /// Sets the window that repaints on a change.
    pub fn set_window(&self, window: Option<egui::Context>) {
        self.lock().window = window;
    }

    /// Waits for a change since the last wait, or until `deadline`.
    fn wait(&self, deadline: Option<Instant>) {
        while !std::mem::take(&mut self.lock().woken) {
            let left = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                break;
            }
            self.shared.bell.wait(left);
        }
    }

    fn as_wake(&self) -> Wake {
        let waker = self.clone();
        Arc::new(move || waker.wake())
    }

    fn lock(&self) -> MutexGuard<'_, Pending> {
        self.shared
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Connects the engine, storage, settings and tray.
pub struct Background {
    /// The measurement engine.
    pub engine: Engine,
    /// The clock that the engine uses.
    pub clock: Arc<dyn Clock>,
    /// The user's settings. [`Self::change`] replaces them.
    pub settings: Settings,
    /// What the views need to know about this computer.
    pub host: Host,
    /// Which applications were running, kept in memory only.
    pub activity: ActivityLog,
    /// The desktop environment.
    pub shell: Box<dyn Shell>,
    /// Wakes the window or `main`.
    pub waker: Waker,
    /// Saved usage, plans, alerts and reports. `None` if nothing can be saved.
    pub usage: Option<UsageService>,
    /// What the window asked about saved history.
    pub records: Records,
    /// Saved minutes for graphs that go back to before SlothBar started.
    pub recorded: Recorded,
    usage_problems: Vec<String>,
    recording: Recording,
    /// History that could not be opened yet, and the notice that says so.
    reopening: Option<(Reopening, Notice)>,
    /// Whether the settings are the user's own, and not defaults for an unreadable file.
    settings_known: bool,
    tray: Option<TrayIcon>,
    strip: Option<TaskbarStrip>,
    shortcuts: Option<Box<dyn ShortcutListener>>,
    /// Whether the shortcuts are off while the user presses a new one.
    shortcuts_held: bool,
    /// Whether to tell the user about shortcuts that do not work. The settings show it at once.
    tell_shortcut_problems: bool,
    /// The answer of the desktop, while it is awaited.
    desktop: Option<Receiver<Desktop>>,
    instance: Option<Box<dyn Instance>>,
    /// The system asks to end, for example when the user signs out.
    end: Option<EndRequest>,
    /// Whether the user or the system has decided to end.
    quitting: bool,
    network: Shared,
    speed_tests: SpeedTester,
    file: Option<SettingsFile>,
    autostart: Option<Box<dyn Autostart>>,
    /// Topics that are measured for something on screen or for a record.
    demand: BTreeMap<Topic, DemandGuard>,
    /// What the tray shows all the time.
    tray_demand: BTreeMap<Topic, DemandGuard>,
}

impl Background {
    /// Starts monitoring. Returns `None` if another copy is running, after asking it to open.
    pub fn start() -> Result<Option<Self>, Box<dyn Error + Send + Sync>> {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let waker = Waker::new()?;
        let mut notices = Vec::new();
        let directory = data_directory().map_err(|error| notices.push(error)).ok();

        let end = EndRequest::listen(waker.as_wake())
            .map_err(|error| tracing::warn!(%error, "signing out loses the last minute"))
            .ok();

        let mut only = None;
        if let Some(directory) = &directory {
            match instance::claim(directory, waker.as_wake()) {
                Ok(Claim::Only(instance)) => only = Some(instance),
                Ok(Claim::AlreadyRunning) => return Ok(None),
                Err(error @ ShellError::Unsupported(_)) => tracing::info!(%error, "single copy"),
                Err(error) => tracing::warn!(%error, "another copy may be running"),
            }
        }

        let mut readable = true;
        let mut settings = directory
            .as_deref()
            .map_or_else(Settings::default, |directory| {
                load_settings(&directory.join(SETTINGS)).unwrap_or_else(|error| {
                    readable = false;
                    notices.push(unreadable(&error));
                    // The file exists, so this is not the first launch.
                    Settings {
                        onboarded: true,
                        ..Settings::default()
                    }
                })
            });
        settings.normalize();
        let file = directory.as_ref().and_then(|directory| {
            let on_failure = waker.clone();
            SettingsFile::new(directory.join(SETTINGS), readable, move || {
                on_failure.wake();
            })
            .map_err(|error| notices.push(problem(format!("Settings are not saved: {error}"))))
            .ok()
        });

        let network = Shared::default();
        network.set(&settings);
        let mut collectors = slothbar_collectors::all();
        collectors.extend(slothbar_hardware::all());
        collectors.extend(slothbar_network::all(&network));
        let topics = collectors
            .iter()
            .map(|collector| collector.topic())
            .collect();
        let activity = ActivityLog::default();
        let on_change = waker.clone();
        let mut builder = Engine::builder()
            .clock(Arc::clone(&clock))
            .sampling(settings.sampling.clone())
            .collectors(collectors)
            .sink(activity.recorder())
            .on_battery(slothbar_hardware::on_battery)
            .on_change(move || on_change.measured());
        let recording = Recording::default();
        builder = builder.sink(recording.clone());
        let mut opened = None;
        let mut reopening = None;
        let mut earlier_tests = Vec::new();
        if let Some(directory) = &directory {
            let path = directory.join("history.db");
            match History::open_or_recover(&path) {
                Ok((history, recovery)) => {
                    earlier_tests =
                        history
                            .speed_tests(i64::MIN, i64::MAX)
                            .unwrap_or_else(|error| {
                                tracing::warn!(%error, "earlier speed tests are missing");
                                Vec::new()
                            });
                    opened = Some((path, (history, recovery)));
                }
                Err(error) => {
                    let notice = problem(format!(
                        "History is not being saved: {error}. SlothBar tries again every minute."
                    ));
                    notices.push(notice.clone());
                    reopening = Some((Reopening::new(&path), notice));
                }
            }
        }
        let engine = builder.start()?;
        let on_change = waker.clone();
        let results = recording.clone();
        let speed_tests = SpeedTester::new(
            Arc::clone(&clock),
            network.test_running.clone(),
            &earlier_tests,
            move || on_change.wake(),
            move |result| {
                if let Some(recorder) = results.recorder()
                    && let Err(error) = recorder.save_speed_test(result)
                {
                    tracing::warn!(%error, "a speed test is not saved yet");
                }
            },
        );
        speed_tests.set(settings.speed_test.clone());
        let shell = slothbar_platform::current();
        let desktop = Desktop::read(shell.as_ref(), false);
        let autostart = std::env::current_exe()
            .map_err(|error| ShellError::System(error.to_string()))
            .and_then(|executable| autostart::for_executable(&executable));
        let mut shortcuts = shortcut::listen(waker.as_wake());
        if let Ok(listener) = &mut shortcuts {
            listener.set(&settings.shortcuts);
        }
        let host = Host {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            time_zone: TimeZone::system(),
            topics,
            unavailable_placements: desktop.unavailable_placements,
            secondary_monitors: desktop.secondary_monitors,
            autostart: autostart
                .as_deref()
                .map_or_else(|error| unavailable(error).into(), autostart_state),
            shortcuts: match &shortcuts {
                Ok(_) => Ok(Vec::new()),
                Err(ShellError::Unsupported(reason)) => {
                    Err(format!("Shortcuts are not available here. {reason}."))
                }
                Err(error) => Err(format!("Shortcuts are not available: {error}.")),
            },
            inspector: true,
            paused: false,
            data_folder: directory.map(|directory| directory.display().to_string()),
            notices,
        };
        let shortcuts = shortcuts
            .map_err(|error| tracing::info!(%error, "no shortcuts"))
            .ok();
        let mut background = Self {
            engine,
            clock,
            settings,
            host,
            activity,
            shell,
            waker,
            usage: None,
            recording,
            reopening,
            settings_known: readable,
            tray: None,
            records: Records::default(),
            recorded: Recorded::default(),
            usage_problems: Vec::new(),
            strip: None,
            shortcuts,
            shortcuts_held: false,
            tell_shortcut_problems: true,
            desktop: None,
            instance: only,
            end,
            quitting: false,
            network,
            speed_tests,
            file,
            autostart: autostart.ok(),
            demand: BTreeMap::new(),
            tray_demand: BTreeMap::new(),
        };
        if let Some((path, opened)) = opened {
            background.use_history(path, opened);
        }
        background.measure([]);
        Ok(Some(background))
    }

    /// Starts to record, and to follow plans and reports.
    fn use_history(&mut self, path: PathBuf, (history, recovery): Opened) {
        if let Some(recovery) = recovery {
            self.report(recovered(&recovery));
        }
        let session = SessionId(self.clock.now().unix_millis);
        let options = RecorderOptions {
            retention: self.settings.usage.retention,
            applications: self.settings.application_history,
            disk_use: self.settings.usage.record_disk_use,
            disk_health: self.settings.usage.record_metrics,
        };
        let recorder = Recorder::with_options(history, session, options, uptime);
        // The defaults may keep less than the user chose.
        recorder.keep_everything(!self.settings_known);
        self.recording.begin(recorder.clone());
        let on_change = self.waker.clone();
        let config = ServiceConfig {
            path,
            recorder,
            clock: Arc::clone(&self.clock),
            system_zone: Box::new(|| TimeZone::try_system().ok()),
            notifier: notifier(),
            demand: self.engine.demand(),
            on_change: Box::new(move || on_change.wake()),
        };
        match UsageService::start(config, &self.settings) {
            Ok(usage) => self.usage = Some(usage),
            Err(error) => self.report(format!("Usage is not available: {error}")),
        }
    }

    /// Tries again to open history that could not be opened at the start.
    fn reopen_history(&mut self) {
        let Some((reopening, notice)) = &mut self.reopening else {
            return;
        };
        let waker = self.waker.clone();
        if let Some(opened) = reopening.poll(Instant::now(), move || waker.wake()) {
            self.host.notices.retain(|shown| shown != notice);
            let path = reopening.path().to_owned();
            self.reopening = None;
            self.use_history(path, opened);
        }
    }

    /// Speeds per application. Measuring them needs the user's permission each time.
    pub fn app_traffic(&self) -> &AppTraffic {
        &self.network.app_traffic
    }

    /// Uses and saves new settings.
    pub fn change(&mut self, mut settings: Settings) {
        settings.normalize();
        if settings == self.settings {
            return;
        }
        self.network.set(&settings);
        if settings.speed_test != self.settings.speed_test {
            self.speed_tests.set(settings.speed_test.clone());
        }
        if settings.sampling != self.settings.sampling {
            self.engine.set_sampling(settings.sampling.clone());
        }
        if let Some(file) = &self.file {
            file.save(&settings);
        }
        if let Some(strip) = &self.strip {
            strip.set_settings(&settings);
        }
        if settings.shortcuts != self.settings.shortcuts {
            self.tell_shortcut_problems = false;
            if let Some(shortcuts) = &mut self.shortcuts
                && !self.shortcuts_held
            {
                shortcuts.set(&settings.shortcuts);
            }
        }
        let recorded = |settings: &Settings| {
            let Settings {
                usage,
                units,
                application_history,
                ..
            } = settings.clone();
            (usage, units, application_history)
        };
        if let Some(usage) = &self.usage
            && recorded(&settings) != recorded(&self.settings)
        {
            usage.set_settings(&settings);
        }
        self.settings = settings;
    }

    /// Measures `topics` and what runs without a window. Usage history asks for what it saves by
    /// itself.
    pub fn measure(&mut self, topics: impl IntoIterator<Item = Topic>) {
        let mut wanted: BTreeSet<Topic> = topics.into_iter().collect();
        // The tray shows the transfer rate and history records it.
        wanted.insert(Topic::Network);
        // Outages and changes of the public address are found only while those checks run. They
        // are off until the user turns them on.
        wanted.extend(Shared::background_topics(&self.settings));
        self.demand.retain(|topic, _| wanted.contains(topic));
        for topic in wanted {
            self.demand
                .entry(topic)
                .or_insert_with(|| self.engine.request(topic));
        }
    }

    /// Pauses or resumes all measurements.
    pub fn set_paused(&mut self, paused: bool) {
        if self.host.paused != paused {
            self.host.paused = paused;
            self.engine.set_paused(paused);
            if let Some(strip) = &self.strip {
                strip.set_paused(paused);
            }
        }
    }

    /// Starts SlothBar at sign-in, or stops doing so.
    pub fn set_autostart(&mut self, enabled: bool) {
        let Some(autostart) = &self.autostart else {
            return;
        };
        if let Err(error) = autostart.set(enabled) {
            self.report(format!("Starting at sign-in could not be changed: {error}"));
        }
        if let Some(autostart) = &self.autostart {
            self.host.autostart = autostart_state(autostart.as_ref());
        }
    }

    /// Keeps a copy of the unreadable settings file and saves the current settings.
    pub fn replace_settings_file(&mut self) {
        if let Some(file) = &mut self.file {
            file.replace(&self.settings);
        }
        self.settings_known = true;
        if let Some(recorder) = self.recording.recorder() {
            recorder.keep_everything(false);
        }
        self.host
            .notices
            .retain(|notice| !matches!(&notice.remedy, Some((_, action)) if **action == Action::ReplaceSettingsFile));
    }

    /// The running or the latest speed test.
    pub fn speed_test(&self) -> SpeedTestStatus {
        self.speed_tests.status()
    }

    /// Starts a speed test on the server that the user chose.
    pub fn start_speed_test(&mut self) {
        if let Err(error) = self.speed_tests.start() {
            let reason = error.detail.as_deref().unwrap_or("unknown reason");
            self.report(format!("The speed test could not start: {reason}"));
        }
    }

    /// Ends the running speed test without a result.
    pub fn stop_speed_test(&self) {
        self.speed_tests.cancel();
    }

    /// Asks saved history what the window wants to know.
    pub fn ask(&mut self, questions: Vec<Question>) {
        let retention = self.settings.usage.retention;
        self.records.ask(questions, self.usage.as_ref(), retention);
    }

    /// Loads the saved minutes for graphs, unless that was done not long ago.
    pub fn load_recorded(&mut self, snapshot: &Snapshot) {
        if let Some(usage) = &self.usage {
            self.recorded.update(usage, snapshot, self.clock.now());
        }
    }

    /// Saves a report into `folder`, and says so once it is done.
    pub fn export(&mut self, report: Report, folder: PathBuf) {
        match &self.usage {
            Some(usage) => self.records.export(report, folder, usage),
            None => self.report(NOTHING_SAVED.to_owned()),
        }
    }

    /// Copies the history now.
    pub fn back_up(&mut self) {
        if let Some(usage) = &self.usage {
            self.records.back_up(usage);
        }
    }

    /// Replaces the history with its last backup, which the user confirmed.
    pub fn restore_backup(&mut self) {
        if let Some(usage) = &self.usage {
            self.records.restore_backup(usage);
        }
    }

    /// Deletes a part of the history that the user confirmed.
    pub fn delete(&mut self, what: Forget) {
        self.activity.clear();
        let Some(usage) = &self.usage else {
            return;
        };
        if !self.records.delete(what, usage) {
            self.report("History could not be deleted. Try again.".to_owned());
        } else if what == Forget::Everything {
            self.speed_tests.forget();
        }
    }

    /// Shows a problem in the window until the user dismisses it.
    pub fn report(&mut self, text: String) {
        self.notify(problem(text));
    }

    fn notify(&mut self, notice: Notice) {
        if !self.host.notices.contains(&notice) {
            self.host.notices.push(notice);
        }
    }

    /// Shows new problems with saving, plans or reports, and takes away those that are over. One
    /// that the user dismissed does not come back while it lasts.
    fn follow_usage_problems(&mut self) {
        let Some(usage) = &self.usage else { return };
        let view = usage.view();
        if view.problems == self.usage_problems {
            return;
        }
        let known = std::mem::replace(&mut self.usage_problems, view.problems.clone());
        let over = |text: &String| known.contains(text) && !view.problems.contains(text);
        self.host.notices.retain(|notice| !over(&notice.text));
        for text in &view.problems {
            if !known.contains(text) {
                self.report(text.clone());
            }
        }
    }

    /// Creates the tray icon if there is none. On macOS, call this once the event loop runs.
    pub fn show_tray(&mut self) {
        if self.tray.is_none() {
            self.tray = TrayIcon::new(self.clock.now(), self.waker.as_wake())
                .map_err(|error| tracing::info!(%error, "no tray icon"))
                .ok();
        }
    }

    /// Puts the readings on the taskbar, where the system allows it.
    pub fn show_strip(&mut self) {
        if self.strip.is_some() {
            return;
        }
        match TaskbarStrip::new(
            &self.engine,
            Arc::clone(&self.clock),
            &self.settings,
            self.waker.as_wake(),
        ) {
            Ok(strip) => {
                self.waker.set_strip(Some(strip.refresher()));
                self.strip = Some(strip);
                self.read_desktop();
            }
            Err(error @ ShellError::Unsupported(_)) => tracing::info!(%error, "no taskbar strip"),
            Err(error) => tracing::warn!(%error, "no taskbar strip"),
        }
    }

    /// Asks which places the taskbar has now. The answer arrives in a later [`Self::poll`],
    /// because the desktop can take a while.
    pub fn read_desktop(&mut self) {
        // Without a strip the answer does not change.
        if self.strip.is_none() || self.desktop.is_some() {
            return;
        }
        let (sender, answer) = mpsc::channel();
        let waker = self.waker.clone();
        let asked = std::thread::Builder::new()
            .name("desktop".to_owned())
            .spawn(move || {
                let desktop = Desktop::read(slothbar_platform::current().as_ref(), true);
                // The receiver is gone when SlothBar has quit meanwhile.
                let _ = sender.send(desktop);
                waker.wake();
            });
        match asked {
            Ok(_) => self.desktop = Some(answer),
            Err(error) => tracing::warn!(%error, "the desktop was not read"),
        }
    }

    /// The readings on the taskbar, if the system has them.
    pub fn strip(&self) -> Option<&TaskbarStrip> {
        self.strip.as_ref()
    }

    /// Whether the user can bring SlothBar back after its window closes.
    pub fn tray_available(&self) -> bool {
        self.tray.as_ref().is_some_and(TrayIcon::available)
    }

    /// Updates the tray and returns what the user asked for since the last call. Pausing is
    /// handled here.
    pub fn poll(&mut self) -> Vec<Request> {
        let mut requests = Vec::new();
        if let Some(tray) = &mut self.tray {
            requests = tray.poll();
        }
        self.poll_strip(&mut requests);
        self.poll_shortcuts(&mut requests);
        match self.desktop.as_ref().map(Receiver::try_recv) {
            Some(Ok(desktop)) => {
                self.host.unavailable_placements = desktop.unavailable_placements;
                self.host.secondary_monitors = desktop.secondary_monitors;
                self.desktop = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.desktop = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        let mut paused = self.host.paused;
        requests.retain(|request| {
            let toggle = *request == Request::TogglePause;
            // Two quick clicks cancel out.
            paused ^= toggle;
            !toggle
        });
        self.set_paused(paused);
        // It changes when people travel.
        self.host.time_zone = TimeZone::system();
        self.reopen_history();
        self.follow_usage_problems();
        for notice in self.records.finished() {
            self.notify(notice);
        }
        if let Some(failure) = self.file.as_ref().and_then(SettingsFile::problem) {
            self.report(failure);
        }
        self.quitting |= requests.contains(&Request::Quit)
            || self.end.as_ref().is_some_and(EndRequest::received);
        if self.quitting {
            // A copy that starts now must not take this one for a running one, so it gets no
            // answer and waits until this one is gone.
            requests = vec![Request::Quit];
        } else if let Some(instance) = &mut self.instance
            && instance.open_requested()
        {
            requests.push(Request::Open);
        }
        if let Some(tray) = &mut self.tray {
            let topics = tray.topics(&self.settings.layout);
            self.tray_demand.retain(|topic, _| topics.contains(topic));
            for topic in topics {
                self.tray_demand
                    .entry(topic)
                    .or_insert_with(|| self.engine.request(topic));
            }
            tray.update(
                &self.engine.snapshot(),
                self.clock.now(),
                &self.settings,
                self.host.paused,
            );
        }
        requests
    }

    /// Turns the shortcuts off while the user presses a new one, and on again afterwards.
    pub fn hold_shortcuts(&mut self, hold: bool) {
        if self.shortcuts_held == hold {
            return;
        }
        self.shortcuts_held = hold;
        if let Some(shortcuts) = &mut self.shortcuts {
            if hold {
                shortcuts.set(&Shortcuts::default());
            } else {
                shortcuts.set(&self.settings.shortcuts);
            }
        }
    }

    fn poll_shortcuts(&mut self, requests: &mut Vec<Request>) {
        let Some(shortcuts) = &mut self.shortcuts else {
            return;
        };
        requests.extend(shortcuts.poll().into_iter().map(|action| match action {
            // Without metrics on the taskbar, the window has them.
            ShortcutAction::FocusStrip | ShortcutAction::OpenWindow => Request::Open,
            ShortcutAction::OpenMetric(metric) => Request::Overlay(metric, None),
        }));
        let problems = shortcuts.problems();
        if self.host.shortcuts.as_ref().ok() == Some(&problems) {
            return;
        }
        if self.tell_shortcut_problems {
            for (_, reason) in &problems {
                self.report(format!("A keyboard shortcut does not work. {reason}"));
            }
            self.tell_shortcut_problems = false;
        }
        self.host.shortcuts = Ok(problems);
    }

    fn poll_strip(&mut self, requests: &mut Vec<Request>) {
        let Some(strip) = &mut self.strip else {
            return;
        };
        requests.append(&mut strip.poll());
        let (moved, displaced) = (strip.take_moved(), strip.take_displaced());
        if let Some(position) = moved {
            let mut settings = self.settings.clone();
            settings.layout.floating.position = Some(position);
            self.change(settings);
        }
        if let Some(displaced) = displaced {
            let notice = problem(crate::strip::DISPLACED.to_owned());
            self.host.notices.retain(|shown| *shown != notice);
            if displaced {
                self.host.notices.push(notice);
            }
            self.read_desktop();
        }
    }

    /// Waits without a window until the user asks for something other than pausing. Asks to open
    /// the window if the tray stays unavailable, because SlothBar could not be reached otherwise.
    pub fn wait(&mut self) -> Vec<Request> {
        let mut missing_since = None;
        loop {
            let requests = self.poll();
            if !requests.is_empty() {
                return requests;
            }
            let deadline = if self.tray_available() {
                missing_since = None;
                // Wake up even if the collector hangs, to show that the reading is old.
                let max_age = self.settings.sampling.max_age(Topic::Network);
                (!self.host.paused).then(|| Instant::now() + max_age)
            } else {
                let since = *missing_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= TRAY_GRACE {
                    return vec![Request::Open];
                }
                Some(since + TRAY_GRACE)
            };
            self.waker.wait(deadline);
        }
    }

    /// Notes that the application is about to end.
    pub const fn begin_to_quit(&mut self) {
        self.quitting = true;
    }

    /// Stops measuring, saves what was counted and removes the tray icon.
    pub fn shutdown(&mut self) {
        self.waker.set_strip(None);
        self.strip = None;
        self.shortcuts = None;
        self.tray = None;
        self.demand.clear();
        self.usage = None;
        self.engine.finish(Duration::from_secs(2));
    }
}

/// The settings file in the data folder.
const SETTINGS: &str = "settings.toml";

const fn problem(text: String) -> Notice {
    Notice {
        text,
        done: false,
        remedy: None,
    }
}

fn unreadable(error: &slothbar_storage::StorageError) -> Notice {
    let text = format!(
        "Your settings file cannot be read, so the defaults are in use and changes are not saved. {error}"
    );
    let action = Box::new(Action::ReplaceSettingsFile);
    Notice {
        text,
        done: false,
        remedy: Some(("Keep a copy and start a new file".to_owned(), action)),
    }
}

fn recovered(recovery: &Recovery) -> String {
    match recovery.restored_from {
        Some(_) => "The history was missing or damaged, so the last backup was restored.",
        None => "The history was damaged and there was no good backup, so it starts again.",
    }
    .to_owned()
}

fn unavailable(error: &ShellError) -> Unavailable {
    let kind = match error {
        ShellError::Unsupported(_) => slothbar_core::UnavailableKind::Unsupported,
        ShellError::System(_) => slothbar_core::UnavailableKind::Error,
    };
    Unavailable::new(kind).with_detail(error.to_string())
}

fn autostart_state(autostart: &dyn Autostart) -> Reading<bool> {
    match autostart.state() {
        Ok(state) => Reading::Available(state == AutostartState::Enabled),
        Err(error) => unavailable(&error).into(),
    }
}

/// Positions that do not work on this desktop. The window adds the floating widget if it cannot
/// be shown, which is known only once there is a window.
/// Where metrics can go, and the displays besides the primary one.
struct Desktop {
    unavailable_placements: Vec<(Placement, String)>,
    secondary_monitors: Vec<(String, String)>,
}

impl Desktop {
    fn read(shell: &dyn Shell, has_strip: bool) -> Self {
        let placements = shell.capabilities().placements;
        let unavailable_placements = placements
            .into_iter()
            .filter(|place| !matches!(place.placement, Placement::Hidden | Placement::Floating))
            .filter_map(|place| {
                let reason = if has_strip {
                    place.unavailable?
                } else {
                    "SlothBar cannot place metrics on the taskbar of this system yet.".to_owned()
                };
                Some((place.placement, reason))
            })
            .collect();
        let monitors = shell.monitors().unwrap_or_default();
        let secondary_monitors = monitors
            .into_iter()
            .filter(|monitor| !monitor.primary)
            .enumerate()
            .map(|(index, monitor)| (monitor.id, format!("Monitor {}", index + 2)))
            .collect();
        Self {
            unavailable_placements,
            secondary_monitors,
        }
    }
}

/// The folder for settings and history, created if needed. `SLOTHBAR_DATA_DIR` overrides it.
fn data_directory() -> Result<PathBuf, Notice> {
    let directory = slothbar_storage::data_directory()
        .ok_or_else(|| problem("No home folder was found, so nothing will be saved.".to_owned()))?;
    slothbar_storage::create_data_directory(&directory)
        .map_err(|error| problem(format!("The data folder could not be created: {error}")))?;
    Ok(directory)
}

fn notifier() -> Box<dyn Notifier> {
    #[cfg(target_os = "macos")]
    return Box::new(slothbar_notifications::DesktopNotifier);
    #[cfg(not(target_os = "macos"))]
    return Box::new(ShellNotifier);
}

/// Shows alerts through the desktop shell: the tray icon on Windows, and the notification service
/// on Linux.
#[cfg(not(target_os = "macos"))]
struct ShellNotifier;

#[cfg(not(target_os = "macos"))]
impl Notifier for ShellNotifier {
    fn show(&mut self, alert: &slothbar_notifications::Alert) -> Result<(), String> {
        slothbar_platform::notification::show(&alert.title, &alert.body)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wake_before_the_wait_is_not_lost() {
        let waker = Waker::new().expect("a waker");
        waker.wake();
        waker.wait(None);

        let started = Instant::now();
        waker.wait(Some(started + Duration::from_millis(20)));
        assert!(started.elapsed() >= Duration::from_millis(20));
    }
}
