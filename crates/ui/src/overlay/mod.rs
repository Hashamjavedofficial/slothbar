//! The metric overlays and the application inspector, each in its own small window.
//!
//! [`Overlays`] owns every open surface. It asks for the topics a surface needs when it opens and
//! releases them when it closes, so a closed overlay costs nothing.

mod content;
mod ending;
mod graph;
mod inspector;
mod paint;
mod past;
mod table;
mod trend;
mod view;
mod window;

use std::time::Duration;

use egui::{Rangef, Rect, Vec2, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId, vec2};
use slothbar_core::activity::ActivityLog;
use slothbar_core::applications::{Application, group};
use slothbar_core::apps::AppCatalog;
use slothbar_core::ending::{EndRefusal, EndRequest, MayEnd};
use slothbar_core::layout::Metric;
use slothbar_core::overlay::{AppColumn, OverlayKind, OverlaySettings};
use slothbar_core::sample::ProcessKey;
use slothbar_core::settings::Settings;
use slothbar_core::speed::SpeedTestStatus;
use slothbar_core::{Demand, DemandGuard, Snapshot, SourceId, Timestamp, Topic};
use slothbar_theme::tokens::overlay as tokens;
use slothbar_theme::{Density, Mode};

pub use content::DataUsage;
use table::Names;
use trend::MemoryTrend;
use window::Window;

/// Clicking the taskbar takes the focus from an overlay before the click arrives. An overlay that
/// closed this recently was closed by the same click, which must not open it again.
const SAME_CLICK: Duration = Duration::from_millis(250);

/// While a window opens, the desktop can move the focus back and forth. Losing it this soon is not
/// a click somewhere else, so the overlay asks for it again. It also asks again if the desktop has
/// not given it the focus at all, because without it neither Escape nor a click elsewhere closes it.
pub(crate) const SETTLING: Duration = Duration::from_millis(500);

/// A history that a graph can show.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Series {
    /// A headline metric.
    Metric(Metric),
    /// Utilization of one graphics processor.
    Gpu(SourceId),
}

/// Reads the recent history of a series. Percentages run from 0 to 100, and rates are in bytes
/// per second.
pub type ReadHistory<'a> = &'a dyn Fn(&Series) -> Vec<(Timestamp, f64)>;

/// Where to open an overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The area in points.
    pub area: Rect,
    /// Physical pixels per point on the display of that area, if it is known. Displays can differ.
    pub scale: Option<f32>,
}

impl From<Rect> for Place {
    fn from(area: Rect) -> Self {
        Self { area, scale: None }
    }
}

/// What the surfaces show. The caller only passes on what it already has.
pub struct Inputs<'a> {
    /// The latest measurements.
    pub snapshot: &'a Snapshot,
    /// The engine's current time.
    pub now: Timestamp,
    /// The user's settings.
    pub settings: &'a Settings,
    /// The colors in use.
    pub mode: Mode,
    /// Row height.
    pub density: Density,
    /// Recent values for the graphs.
    pub history: ReadHistory<'a>,
    /// What was running earlier, if that is recorded.
    pub activity: Option<&'a ActivityLog>,
    /// Application names and icons.
    pub catalog: Option<&'a dyn AppCatalog>,
    /// Traffic totals from the database.
    pub usage: &'a DataUsage,
    /// The running or the latest speed test.
    pub speed_test: &'a SpeedTestStatus,
    /// Whether the speeds of applications are measured.
    pub app_speeds: AppSpeeds,
    /// Which processes the user may be offered to end.
    pub may_end: MayEnd<'a>,
}

/// Whether the speeds of applications are measured. The system does not tell them to an ordinary
/// program, so the user has to allow it once after each
/// start of SlothBar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppSpeeds {
    /// This system has no way to measure them, or needs no permission for it.
    #[default]
    NotOffered,
    /// The user can ask for them.
    Offered,
    /// The user asked for them, but declined, paused or met a fault. They can ask again.
    Stopped,
    /// The system is asking the user for permission.
    Asking,
    /// They are measured.
    Measured,
}

/// Something the user asked for that the application has to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Show the dashboard at this overlay's subject.
    OpenDashboard(OverlayKind),
    /// Show recorded data usage.
    OpenUsageHistory,
    /// Show one disk, or the one shown last, and what each program read and wrote in longer times.
    OpenDisks(Option<SourceId>),
    /// Let the user choose which adapter is measured.
    ChooseAdapter,
    /// Let the user choose a server for speed tests. Sent only while there is none.
    SetUpSpeedTest,
    /// Start a speed test. The user saw how much data it may use.
    StartSpeedTest,
    /// End the running speed test.
    StopSpeedTest,
    /// Measure the speeds of applications until the user stops it or quits SlothBar. The user has
    /// read what the system will ask.
    ShowAppSpeeds,
    /// Stop measuring the speeds of applications.
    HideAppSpeeds,
    /// List open connections.
    OpenConnections,
    /// Set up the data limit.
    OpenQuota,
    /// Show the settings for application history.
    OpenHistorySettings,
    /// Hide or show addresses everywhere.
    SetPrivacyMode(bool),
    /// End a program. The user has confirmed it. Report a failure to
    /// [`Overlays::refuse_end`].
    EndProgram(EndRequest),
    /// Remember how the overlays were left.
    SavePreferences(OverlaySettings),
    /// The user closed a surface with the keyboard or its close button. Give the focus back to
    /// the window that had it before.
    ReturnFocus,
}

/// Applications of the latest sample, grouped once and used by every surface.
#[derive(Default)]
struct Apps {
    /// Times of the samples this was built from, and the GPU it is limited to.
    built_from: Option<(ProcessTimes, Option<SourceId>)>,
    all: Vec<Application>,
}

/// When processes, their GPU use and their network use were last attempted.
type ProcessTimes = [Option<Timestamp>; 3];

impl Apps {
    /// Returns when the processes were measured, if this is a new sample of them.
    fn update(&mut self, inputs: &Inputs<'_>, device: Option<&SourceId>) -> Option<Timestamp> {
        let snapshot = inputs.snapshot;
        let times = [
            snapshot.processes.last_good.as_ref().map(|(at, _)| *at),
            snapshot.process_gpu.attempted_at,
            snapshot.process_network.attempted_at,
        ];
        let source = (times, device.cloned());
        if self.built_from.as_ref() == Some(&source) {
            return None;
        }
        let age = |topic| inputs.settings.sampling.max_age(topic);
        // An old process list is shown with its age until the first new one arrives.
        self.all = match &snapshot.processes.last_good {
            Some((_, table)) => group(
                table,
                &snapshot
                    .process_gpu
                    .fresh(inputs.now, age(Topic::ProcessGpu)),
                &snapshot
                    .process_network
                    .fresh(inputs.now, age(Topic::ProcessNetwork)),
                device,
            ),
            None => Vec::new(),
        };
        self.built_from = Some(source);
        times[0]
    }
}

/// What every surface shares while it draws.
struct Shared<'a> {
    inputs: &'a Inputs<'a>,
    /// Limited to the selected GPU.
    apps: &'a [Application],
    /// The same applications on every GPU.
    all_devices: &'a [Application],
    names: &'a mut Names,
    trend: &'a MemoryTrend,
    preferences: &'a mut OverlaySettings,
    actions: &'a mut Vec<Action>,
    /// An application to open in the inspector after this frame.
    inspect: Option<ProcessKey>,
}

/// Every open overlay and the inspector.
pub struct Overlays {
    demand: Demand,
    windows: Vec<Window>,
    preferences: OverlaySettings,
    saved: OverlaySettings,
    apps: Apps,
    /// Used only while one of several GPUs is selected and the inspector is open.
    all_devices: Apps,
    names: Names,
    trend: MemoryTrend,
    lost_focus: Option<(OverlayKind, Timestamp)>,
    /// The system was asking for a permission in the last frame, which takes the focus.
    interrupted: bool,
}

impl Overlays {
    /// Creates the controller with nothing open.
    #[must_use]
    pub fn new(demand: Demand, preferences: OverlaySettings) -> Self {
        Self {
            demand,
            windows: Vec::new(),
            saved: preferences.clone(),
            preferences,
            apps: Apps::default(),
            all_devices: Apps::default(),
            names: Names::default(),
            trend: MemoryTrend::default(),
            lost_focus: None,
            interrupted: false,
        }
    }

    /// The size that the overlay for `metric` will open with, in points.
    #[must_use]
    pub fn size(&self, metric: Metric) -> Vec2 {
        OverlayKind::for_metric(metric).map_or(Vec2::ZERO, |kind| self.size_of(kind))
    }

    fn size_of(&self, kind: OverlayKind) -> Vec2 {
        match self.preferences.view(kind).size {
            Some([width, height]) => vec2(width as f32, height as f32),
            None if kind == OverlayKind::Inspector => inspector::SIZE,
            None => vec2(tokens::WIDTH, tokens::HEIGHT),
        }
    }

    /// Handles a click on `metric` in the taskbar: opens its overlay at `place`, or
    /// closes it if it is already open for that metric. Without a place, the desktop chooses one.
    ///
    /// Returns whether the metric has an overlay.
    pub fn activate(&mut self, metric: Metric, place: Option<Place>, now: Timestamp) -> bool {
        let Some(kind) = OverlayKind::for_metric(metric) else {
            return false;
        };
        let column = match metric {
            Metric::Download => Some(AppColumn::Download),
            Metric::Upload => Some(AppColumn::Upload),
            _ => None,
        };
        if let Some(index) = self.windows.iter().position(|window| window.kind == kind) {
            let window = &mut self.windows[index];
            match column {
                // The other direction is a different question, so answer it in place.
                Some(column) if window.table.sort != column => {
                    window.table.sort_by(column);
                    window.focus_requested = true;
                }
                _ if window.pinned => window.focus_requested = true,
                _ => self.close(index),
            }
            return true;
        }
        let closed_by_this_click = self.lost_focus.take().is_some_and(|(closed, at)| {
            closed == kind
                && now.elapsed_since(at) <= SAME_CLICK
                && column.is_none_or(|column| self.preferences.view(kind).sort == column)
        });
        if closed_by_this_click {
            return true;
        }
        // One question at a time: a new overlay replaces the unpinned one.
        self.close_unpinned();
        let mut window = Window::new(
            kind,
            self.preferences.view(kind),
            place.map_or_else(|| self.size_of(kind), |place| place.area.size()),
            place.map_or((None, None), |place| (Some(place.area.min), place.scale)),
            guards(&self.demand, kind),
            self.free_id(kind),
        );
        if let Some(column) = column {
            window.table.sort_by(column);
        }
        self.windows.push(window);
        true
    }

    /// Opens the inspector for the application that contains `process`.
    pub fn inspect(&mut self, process: ProcessKey) {
        // Keep looking at the moment that led here.
        let cursor = self
            .windows
            .iter()
            .find(|window| window.focused)
            .and_then(|window| window.cursor);
        if let Some(window) = self
            .windows
            .iter_mut()
            .find(|window| window.kind == OverlayKind::Inspector && !window.pinned)
        {
            window.inspect(process, cursor);
            window.focus_requested = true;
            return;
        }
        let kind = OverlayKind::Inspector;
        let size = self.size_of(kind);
        let opener = self
            .windows
            .iter()
            .find(|window| window.focused)
            .or(self.windows.last())
            .map(|window| window.id);
        // Stay beside the overlay it was opened from.
        let place = self.windows.iter().find_map(|window| {
            let opener = window.outer_rect.filter(|_| window.focused)?;
            let x = beside(opener.x_range(), size.x, window.monitor);
            let position = egui::pos2(x, (opener.bottom() - size.y).max(0.0));
            Some((position, window.scale?))
        });
        let mut window = Window::new(
            kind,
            self.preferences.view(kind),
            size,
            place.unzip(),
            guards(&self.demand, kind),
            self.free_id(kind),
        );
        window.opener = opener;
        window.inspect(process, cursor);
        self.windows.push(window);
    }

    /// An identity that no open window has, because there can be several pinned inspectors.
    ///
    /// egui remembers something about every widget of every identity it has seen, so identities
    /// are used again instead of counted up.
    fn free_id(&self, kind: OverlayKind) -> ViewportId {
        let mut number = 0;
        loop {
            let id = ViewportId::from_hash_of(("slothbar-overlay", kind, number));
            if self.windows.iter().all(|window| window.id != id) {
                return id;
            }
            number += 1;
        }
    }

    /// Tells the user why the program of an [`Action::EndProgram`] was not ended.
    pub fn refuse_end(&mut self, request: &EndRequest, why: &EndRefusal) {
        for window in &mut self.windows {
            if let Some(question) = &mut window.question {
                question.refused(request, why.clone());
            }
        }
    }

    /// Whether anything is open.
    #[must_use]
    pub fn is_open(&self) -> bool {
        !self.windows.is_empty()
    }

    /// The metric whose overlay is open, for the taskbar to highlight. The network overlay counts
    /// for the direction it is sorted by.
    #[must_use]
    pub fn open_metric(&self) -> Option<Metric> {
        let window = self
            .windows
            .iter()
            .rev()
            .find(|window| window.kind != OverlayKind::Inspector)?;
        Some(match window.kind {
            OverlayKind::Cpu => Metric::Cpu,
            OverlayKind::Gpu => Metric::Gpu,
            OverlayKind::Memory => Metric::Memory,
            OverlayKind::Network if window.table.sort == AppColumn::Upload => Metric::Upload,
            OverlayKind::Network => Metric::Download,
            OverlayKind::Disk => Metric::Disk,
            OverlayKind::Inspector => return None,
        })
    }

    /// Whether everything that is open was drawn in its window.
    pub fn is_on_screen(&self) -> bool {
        self.is_open() && self.windows.iter().all(|window| window.exists)
    }

    /// Whether something is open that shows the network use of applications.
    #[must_use]
    pub fn shows_applications_network(&self) -> bool {
        self.windows
            .iter()
            .any(|window| matches!(window.kind, OverlayKind::Network | OverlayKind::Inspector))
    }

    /// Whether something is open that shows what was read and written today.
    #[must_use]
    pub fn shows_disk_use(&self) -> bool {
        self.windows
            .iter()
            .any(|window| window.kind == OverlayKind::Disk)
    }

    /// Call this from `App::logic`. While the main window is hidden, nothing is drawn unless
    /// someone asks for it.
    pub fn keep_painting(&self, ctx: &egui::Context) {
        // The command itself causes another frame, so send it only if it is needed.
        let hidden = ctx.input(|input| input.viewport().visible()) == Some(false);
        if hidden && self.is_open() {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::RequestPaintWhileHidden);
        }
    }

    /// Pins every open surface, so that it stays when it loses the focus.
    pub fn pin_all(&mut self) {
        for window in &mut self.windows {
            window.pinned = true;
        }
    }

    /// Places the time cursor of every open surface at `moment`, a monotonic time.
    pub fn select(&mut self, moment: Duration) {
        for window in &mut self.windows {
            window.cursor = Some(moment);
        }
    }

    /// Closes what is not pinned, and forgets everything that belongs to the current
    /// [`egui::Context`]. Pinned surfaces open again where they are when [`Self::show`] gets a
    /// new one.
    pub fn move_to_new_context(&mut self) {
        self.close_unpinned();
        self.names.clear();
        for window in &mut self.windows {
            window.reopen();
        }
    }

    /// Closes everything, for example when the application quits.
    pub fn close_all(&mut self) {
        while !self.windows.is_empty() {
            self.close(0);
        }
    }

    /// Draws every open surface and returns what the application has to do. Call it once per
    /// frame of the main window.
    pub fn show(&mut self, ctx: &egui::Context, inputs: &Inputs<'_>) -> Vec<Action> {
        let mut actions = Vec::new();
        if self.is_open() {
            // Ages and connection times change without a new sample.
            ctx.request_repaint_after(Duration::from_secs(1));
            self.draw(ctx, inputs, &mut actions);
        }
        if !self.is_open() && self.apps.built_from.is_some() {
            // Keep nothing that only an open surface needs.
            self.apps = Apps::default();
            self.all_devices = Apps::default();
            self.names.clear();
        }
        if !self.is_open() {
            actions.extend(self.take_changes().map(Action::SavePreferences));
        }
        actions
    }

    /// How the overlays were left, if that changed since the last call.
    pub fn take_changes(&mut self) -> Option<OverlaySettings> {
        (self.preferences != self.saved).then(|| {
            self.saved = self.preferences.clone();
            self.preferences.clone()
        })
    }

    fn draw(&mut self, ctx: &egui::Context, inputs: &Inputs<'_>, actions: &mut Vec<Action>) {
        for window in &mut self.windows {
            window.hold_gpu(inputs, &self.preferences);
        }
        let gpus = inputs.snapshot.gpu.last_good.as_ref();
        let device = self
            .windows
            .iter()
            .find(|window| window.kind == OverlayKind::Gpu)
            .and_then(|window| window.gpu.clone())
            .filter(|_| gpus.is_some_and(|(_, gpu)| gpu.devices.len() > 1));
        if let Some(at) = self.apps.update(inputs, device.as_ref()) {
            self.trend.record(at, &self.apps.all);
        }
        let inspecting = self
            .windows
            .iter()
            .any(|window| window.kind == OverlayKind::Inspector);
        let all_devices = if device.is_some() && inspecting {
            self.all_devices.update(inputs, None);
            &self.all_devices.all
        } else {
            &self.apps.all
        };
        self.names.retain(&self.apps.all);

        let mut shared = Shared {
            inputs,
            apps: &self.apps.all,
            all_devices,
            names: &mut self.names,
            trend: &self.trend,
            preferences: &mut self.preferences,
            actions,
            inspect: None,
        };
        let mut separate_windows = true;
        for window in &mut self.windows {
            let builder = builder(window);
            ctx.show_viewport_immediate(window.id, builder, |ui, class| {
                separate_windows &= class != ViewportClass::EmbeddedWindow;
                window.show(ui, class, &mut shared);
            });
        }
        let inspect = shared.inspect;

        if separate_windows && inspect.is_none() {
            self.dismiss_unfocused(inputs.now, inputs.app_speeds == AppSpeeds::Asking);
            if self.windows.iter().any(|window| window.focus_requested) {
                ctx.request_repaint();
            }
        }
        let mut index = 0;
        while index < self.windows.len() {
            if self.windows[index].closing {
                self.hand_focus_back(index, inputs.now);
                self.close(index);
                ctx.request_repaint();
            } else {
                index += 1;
            }
        }
        if let Some(process) = inspect {
            self.inspect(process);
            ctx.request_repaint();
        }
    }

    /// Moving between an overlay and the inspector stays inside SlothBar, so only a click
    /// somewhere else closes them. While the system asks for a permission, its prompt has the
    /// focus, and closing the overlay would withdraw the question.
    fn dismiss_unfocused(&mut self, now: Timestamp, asking: bool) {
        if asking {
            self.interrupted = true;
            return;
        }
        if std::mem::take(&mut self.interrupted) {
            // The prompt is gone, but nothing has the focus until the desktop has moved it.
            for window in &mut self.windows {
                window.shown_since = Some(now);
            }
        }
        if self.windows.iter().any(|window| window.focused) {
            return;
        }
        for window in &mut self.windows {
            if window.pinned || window.closing || window.is_grabbed() {
                continue;
            }
            let shown_since = *window.shown_since.get_or_insert(now);
            if now.elapsed_since(shown_since) < SETTLING {
                window.focus_requested = true;
            } else if window.was_focused {
                window.closing = true;
                self.lost_focus = Some((window.kind, now));
            }
        }
    }

    /// Escape goes back one step: from the inspector to the overlay that it was opened from.
    fn hand_focus_back(&mut self, index: usize, now: Timestamp) {
        let (dismissed, opener) = (self.windows[index].dismissed, self.windows[index].opener);
        if dismissed
            && let Some(window) = self
                .windows
                .iter_mut()
                .find(|window| Some(window.id) == opener)
        {
            window.focus_requested = true;
            // Nothing has the focus until the desktop has moved it.
            window.shown_since = Some(now);
        }
    }

    fn close_unpinned(&mut self) {
        while let Some(index) = self.windows.iter().position(|window| !window.pinned) {
            self.close(index);
        }
    }

    /// Dropping the window releases its topics.
    fn close(&mut self, index: usize) {
        let window = self.windows.remove(index);
        for other in &mut self.windows {
            other.opener = other.opener.filter(|opener| *opener != window.id);
        }
        let preferences = window.preferences(self.size_of(window.kind));
        if preferences != self.preferences.view(window.kind) {
            self.preferences.views.insert(window.kind, preferences);
        }
    }
}

/// The left edge of a window of `width` next to `opener`: at its left, at its right, or over it if
/// neither side has room.
fn beside(opener: Rangef, width: f32, monitor: Option<Rangef>) -> f32 {
    let gap = tokens::GAP_TO_TASKBAR;
    let (left, right) = (opener.min - gap - width, opener.max + gap);
    let Some(monitor) = monitor else {
        return left.max(0.0);
    };
    if left >= monitor.min {
        left
    } else if right + width <= monitor.max {
        right
    } else {
        // The larger gap covers less of the overlay.
        let at_left = opener.min - monitor.min >= monitor.max - opener.max;
        if at_left {
            monitor.min
        } else {
            (monitor.max - width).max(monitor.min)
        }
    }
}

fn guards(demand: &Demand, kind: OverlayKind) -> Vec<DemandGuard> {
    let topics: &[Topic] = match kind {
        OverlayKind::Cpu => &[Topic::Cpu, Topic::Processes],
        OverlayKind::Gpu => &[Topic::Gpu, Topic::Processes, Topic::ProcessGpu],
        OverlayKind::Memory => &[Topic::Memory, Topic::Processes],
        OverlayKind::Network => &[
            Topic::Network,
            Topic::AdapterDetails,
            Topic::Quality,
            Topic::Processes,
            Topic::ProcessNetwork,
        ],
        OverlayKind::Disk => &[
            Topic::DiskActivity,
            Topic::DiskHealth,
            Topic::StorageCapacity,
            Topic::Processes,
        ],
        OverlayKind::Inspector => &[
            Topic::Memory,
            Topic::Processes,
            Topic::ProcessGpu,
            Topic::ProcessNetwork,
        ],
    };
    topics.iter().map(|topic| demand.request(*topic)).collect()
}

/// What the windows of all overlays have in common.
#[must_use]
pub fn window_builder() -> ViewportBuilder {
    ViewportBuilder::default()
        .with_app_id("slothbar")
        .with_decorations(false)
        .with_transparent(true)
        .with_taskbar(false)
        .with_always_on_top()
        .with_active(true)
}

fn builder(window: &Window) -> ViewportBuilder {
    let title = match window.kind {
        OverlayKind::Cpu => "SlothBar CPU",
        OverlayKind::Gpu => "SlothBar GPU",
        OverlayKind::Memory => "SlothBar RAM",
        OverlayKind::Network => "SlothBar network",
        OverlayKind::Disk => "SlothBar disk",
        OverlayKind::Inspector => "SlothBar application",
    };
    let mut builder = window_builder()
        .with_title(title)
        .with_inner_size(window.reopened_size.unwrap_or(window.opening_size))
        .with_min_inner_size([tokens::MIN_WIDTH, tokens::MIN_HEIGHT]);
    if let Some(position) = window.position {
        builder = builder.with_position(position);
    }
    builder
}

#[cfg(test)]
mod tests;
