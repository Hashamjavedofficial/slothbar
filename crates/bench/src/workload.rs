//! Parts of SlothBar that run without a window, to measure them by themselves.

use std::error::Error;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use clap::ValueEnum;
use slothbar_core::activity::ActivityLog;
use slothbar_core::history::History as Points;
use slothbar_core::layout::Metric;
use slothbar_core::settings::Settings;
use slothbar_core::{Clock, DemandGuard, Engine, EngineView, SessionId, SystemClock, Topic};
use slothbar_network::Shared;
use slothbar_storage::{History, Recorder, RecorderOptions};
use slothbar_theme::Mode;
use slothbar_widgets::compact::{
    BarSide, Detail, HistorySource, Interaction, StripRenderer, StripStyle, Throttle, cells,
};
use tempfile::TempDir;

/// What is requested from the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Load {
    /// Nothing. Only the threads exist.
    Nothing,
    /// What the taskbar strip shows, with traffic recording. The picture of the strip is drawn, as
    /// large as on a display at 150%, but not shown.
    Strip,
    /// The strip and everything that some overlay needs.
    Overlays,
}

impl Load {
    fn topics(self) -> &'static [Topic] {
        const STRIP: &[Topic] = &[Topic::Network, Topic::Cpu, Topic::Memory, Topic::Gpu];
        match self {
            Self::Nothing => &[],
            Self::Strip => STRIP,
            // Nothing contacts another computer, because those checks are off by default.
            Self::Overlays => Topic::ALL,
        }
    }
}

/// An engine connected as in the application, with a database that is deleted afterwards.
pub struct Harness {
    pub engine: Engine,
    pub clock: Arc<dyn Clock>,
    pub settings: Settings,
    pub activity: ActivityLog,
    changes: Receiver<()>,
    _directory: TempDir,
}

impl Harness {
    pub fn start() -> Result<Self, Box<dyn Error>> {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let directory = tempfile::tempdir()?;
        let history = History::open(&directory.path().join("history.db"))?;
        let session = SessionId(clock.now().unix_millis);
        let activity = ActivityLog::default();
        let (changed, changes) = mpsc::sync_channel(1);
        let engine = Engine::builder()
            .clock(Arc::clone(&clock))
            .collectors(slothbar_collectors::all())
            .collectors(slothbar_hardware::all())
            .collectors(slothbar_network::all(&Shared::default()))
            .on_battery(slothbar_hardware::on_battery)
            .on_change(move || {
                // A full channel already has a wakeup waiting.
                let _ = changed.try_send(());
            })
            .sink(Recorder::with_options(
                history,
                session,
                RecorderOptions::default(),
                || None,
            ))
            .sink(activity.recorder())
            .start()?;
        Ok(Self {
            engine,
            clock,
            settings: Settings::default(),
            activity,
            changes,
            _directory: directory,
        })
    }

    pub fn request(&self, topics: &[Topic]) -> Vec<DemandGuard> {
        topics
            .iter()
            .map(|topic| self.engine.request(*topic))
            .collect()
    }

    /// Waits for a new snapshot, at most until `deadline`. Returns whether one arrived.
    pub fn changed(&self, deadline: Option<Instant>) -> bool {
        match deadline {
            None => self.changes.recv().is_ok(),
            Some(deadline) => self
                .changes
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .is_ok(),
        }
    }
}

struct Recent(EngineView);

impl HistorySource for Recent {
    fn with_series(&self, metric: Metric, read: &mut dyn FnMut(Option<&Points<f64>>)) {
        self.0.with_history(|history| read(history.series(metric)));
    }
}

/// Runs `load` for a time, or until this process is stopped.
pub fn run(load: Load, duration: Option<Duration>) -> Result<(), Box<dyn Error>> {
    let harness = Harness::start()?;
    let _demand = harness.request(load.topics());
    let deadline = duration.map(|duration| Instant::now() + duration);
    let scale = 1.5;
    let style = StripStyle::new(
        &harness.settings.layout,
        *Mode::Dark.palette(),
        scale,
        (48.0 * scale) as i32,
        BarSide::Top,
    );
    let recent = Recent(harness.engine.view());
    let mut renderer = StripRenderer::new();
    let mut throttle = Throttle::default();
    let mut drawn = Vec::new();
    while deadline.is_none_or(|deadline| Instant::now() < deadline) {
        if !harness.changed(deadline) {
            continue;
        }
        let now = harness.clock.now();
        let mut shown = cells(
            &harness.settings.layout,
            &harness.engine.snapshot(),
            &recent,
            now,
            &harness.settings,
        );
        throttle.apply(&mut shown, now);
        // As in the application, an unchanged strip is not drawn again.
        if shown != drawn {
            let picture = renderer.draw(&shown, Detail::ALL[0], &style, Interaction::default());
            std::hint::black_box(picture.pixels);
            drawn = shown;
        }
    }
    harness.engine.shutdown(Duration::from_secs(2));
    Ok(())
}
