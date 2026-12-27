//! Everything that keeps running while no window is open.
//!
//! [`Background`] lives in `main` and outlasts the window. Closing the window frees its graphics
//! memory, while the engine, the recorder and the tray icon continue. See [`Background::wait`].

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use jiff::tz::TimeZone;
use slothbar_core::activity::ActivityLog;
use slothbar_core::settings::Settings;
use slothbar_core::{Clock, DemandGuard, Engine, SessionId, SystemClock, Topic};
use slothbar_network::{Shared, SpeedTester};
use slothbar_notifications::Notifier;
use slothbar_platform::ShellError;
use slothbar_platform::awake::awake_time;
use slothbar_platform::instance::{self, Claim, Instance};
use slothbar_platform::tray::Wake;
use slothbar_storage::{History, Recorder, RecorderOptions, load_settings};
use slothbar_usage::{ServiceConfig, UsageService};

use crate::settings_file::SettingsFile;
use crate::strip::TaskbarStrip;
use crate::tray::{Request, TrayIcon};

/// How long the tray may be missing before the window opens instead. A desktop takes a few seconds
/// to show its tray at sign-in, and to bring it back when its shell restarts.
const TRAY_GRACE: Duration = Duration::from_secs(15);

/// Wakes whichever part of the application is waiting: the open window, or `main`.
#[derive(Clone, Default)]
pub struct Waker {
    shared: Arc<WakerState>,
}

#[derive(Default)]
struct WakerState {
    pending: Mutex<Pending>,
    changed: Condvar,
}

#[derive(Default)]
struct Pending {
    woken: bool,
    window: Option<egui::Context>,
    strip: Option<Wake>,
}

impl Waker {
    /// Reports a change. Several changes close together cause one repaint.
    pub fn wake(&self) {
        let mut pending = self.lock();
        pending.woken = true;
        if let Some(window) = &pending.window {
            window.request_repaint_after(Duration::from_millis(50));
        }
        drop(pending);
        self.shared.changed.notify_all();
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
        let mut pending = self.lock();
        while !pending.woken {
            pending = match deadline {
                None => self
                    .shared
                    .changed
                    .wait(pending)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(deadline) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        break;
                    }
                    self.shared
                        .changed
                        .wait_timeout(pending, left)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
        }
        pending.woken = false;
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
    /// The user's settings.
    pub settings: Settings,
    /// What was running in the last hour, in memory. Applications are only measured while a view
    /// needs them, or all the time if the user turned application history on.
    pub activity: ActivityLog,
    /// Problems found while starting, for the window to show.
    pub notice: Option<String>,
    /// Wakes the window or `main`.
    pub waker: Waker,
    /// Saved usage, plans, alerts and reports. `None` if nothing can be saved.
    pub usage: Option<UsageService>,
    tray: Option<TrayIcon>,
    strip: Option<TaskbarStrip>,
    instance: Option<Box<dyn Instance>>,
    paused: bool,
    settings_file: Option<SettingsFile>,
    // Topics that do not depend on a window. The tray shows the transfer rate and history records
    // it. Outages and address changes are found only while those checks run, and an earlier moment
    // can only be explained if applications were measured then, if the user turned those on.
    _demand: Vec<DemandGuard>,
    // Runs scheduled tests. The dashboard will start tests and show results through it.
    _speed_tests: SpeedTester,
    // What the tray shows all the time.
    tray_demand: BTreeMap<Topic, DemandGuard>,
}

impl Background {
    /// Starts monitoring. Returns `None` if another copy is running, after asking it to open.
    pub fn start() -> Result<Option<Self>, Box<dyn Error + Send + Sync>> {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let waker = Waker::default();
        let mut notices = Vec::new();
        let directory = data_directory().map_err(|error| notices.push(error)).ok();

        let mut only = None;
        if let Some(directory) = &directory {
            match instance::claim(directory, waker.as_wake()) {
                Ok(Claim::Only(instance)) => only = Some(instance),
                Ok(Claim::AlreadyRunning) => return Ok(None),
                Err(error @ ShellError::Unsupported(_)) => tracing::info!(%error, "single copy"),
                Err(error) => tracing::warn!(%error, "another copy may be running"),
            }
        }

        let mut settings = Settings::default();
        let mut settings_file = None;
        if let Some(directory) = &directory {
            let path = directory.join("settings.toml");
            match load_settings(&path) {
                Ok(loaded) => {
                    settings = loaded;
                    settings.normalize();
                    settings_file = Some(SettingsFile::new(path));
                }
                // Without a `SettingsFile`, nothing overwrites what the user may want to repair.
                Err(error) => notices.push(format!("Using default settings: {error}")),
            }
        }

        let network = Shared::default();
        network.set(&settings);
        let on_change = waker.clone();
        let mut builder = Engine::builder()
            .clock(Arc::clone(&clock))
            .sampling(settings.sampling.clone())
            .collectors(slothbar_collectors::all())
            .collectors(slothbar_hardware::all())
            .collectors(slothbar_network::all(&network))
            .on_battery(slothbar_hardware::on_battery)
            .on_change(move || on_change.measured());
        let mut recorder = None;
        if let Some(directory) = &directory {
            let path = directory.join("history.db");
            match History::open_or_recover(&path) {
                Ok((history, recovery)) => {
                    notices.extend(recovery.map(|recovery| match recovery.restored_from {
                        Some(_) => "The history was damaged, so the last backup was restored.",
                        None => "The history was damaged and there was no backup, so it starts again.",
                    }.to_owned()));
                    let session = SessionId(clock.now().unix_millis);
                    let options = RecorderOptions {
                        retention: settings.usage.retention,
                        applications: settings.application_history,
                    };
                    let new = Recorder::with_options(history, session, options, awake_time);
                    builder = builder.sink(new.clone());
                    recorder = Some((path, new));
                }
                Err(error) => notices.push(format!("History is not being saved: {error}")),
            }
        }
        let activity = ActivityLog::default();
        let engine = builder.sink(activity.recorder()).start()?;
        let on_change = waker.clone();
        let speed_tests = SpeedTester::new(
            Arc::clone(&clock),
            network.test_running.clone(),
            &[],
            move || on_change.wake(),
            // Results stay in memory until the history has a place for them.
            |_| {},
        );
        speed_tests.set(settings.speed_test.clone());
        let mut topics = vec![Topic::Network];
        topics.extend(Shared::background_topics(&settings));
        let demand = topics
            .into_iter()
            .map(|topic| engine.request(topic))
            .collect();
        let usage = recorder.and_then(|(path, recorder)| {
            let on_change = waker.clone();
            let config = ServiceConfig {
                path,
                recorder,
                clock: Arc::clone(&clock),
                system_zone: TimeZone::try_system().unwrap_or(TimeZone::UTC),
                notifier: notifier(),
                demand: engine.demand(),
                on_change: Box::new(move || on_change.wake()),
            };
            UsageService::start(config, &settings)
                .map_err(|error| notices.push(format!("Usage is not available: {error}")))
                .ok()
        });
        Ok(Some(Self {
            engine,
            clock,
            settings,
            activity,
            notice: (!notices.is_empty()).then(|| notices.join(" ")),
            waker,
            usage,
            tray: None,
            strip: None,
            instance: only,
            paused: false,
            _speed_tests: speed_tests,
            settings_file,
            _demand: demand,
            tray_demand: BTreeMap::new(),
        }))
    }

    /// Problems with saving, plans or reports, for the window to show.
    pub fn usage_problems(&self) -> Vec<String> {
        self.usage
            .as_ref()
            .map(|usage| usage.view().problems.clone())
            .unwrap_or_default()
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
            }
            Err(error @ ShellError::Unsupported(_)) => tracing::info!(%error, "no taskbar strip"),
            Err(error) => tracing::warn!(%error, "no taskbar strip"),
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
        let was_paused = self.paused;
        requests.retain(|request| {
            let toggle = *request == Request::TogglePause;
            // Two quick clicks cancel out.
            self.paused ^= toggle;
            !toggle
        });
        if self.paused != was_paused {
            self.engine.set_paused(self.paused);
            if let Some(strip) = &self.strip {
                strip.set_paused(self.paused);
            }
        }
        if let Some(instance) = &mut self.instance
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
                self.paused,
            );
        }
        requests
    }

    fn poll_strip(&mut self, requests: &mut Vec<Request>) {
        let Some(strip) = &mut self.strip else {
            return;
        };
        requests.append(&mut strip.poll());
        let moved = strip.take_moved();
        if let Some(position) = moved {
            self.settings.layout.floating.position = Some(position);
        }
        strip.set_settings(&self.settings);
        if moved.is_some() {
            self.save_settings();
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
                (!self.paused).then(|| Instant::now() + max_age)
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

    /// Saves the settings in the background.
    pub fn save_settings(&mut self) {
        if let Some(file) = &mut self.settings_file {
            file.save(self.settings.clone());
        }
    }

    /// Stops measuring, saves what was counted and removes the tray icon.
    pub fn shutdown(self) {
        self.waker.set_strip(None);
        drop(self.strip);
        drop(self.tray);
        drop(self.settings_file);
        drop(self.usage);
        self.engine.shutdown(Duration::from_secs(2));
    }
}

/// The folder for settings and history, created if needed. `SLOTHBAR_DATA_DIR` overrides it.
fn data_directory() -> Result<PathBuf, String> {
    let directory = slothbar_storage::data_directory()
        .ok_or("No home folder was found, so nothing will be saved.")?;
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("The data folder could not be created: {error}."))?;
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
        let waker = Waker::default();
        waker.wake();
        waker.wait(None);

        let started = Instant::now();
        waker.wait(Some(started + Duration::from_millis(20)));
        assert!(started.elapsed() >= Duration::from_millis(20));
    }
}
