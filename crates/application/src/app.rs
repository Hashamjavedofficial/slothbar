use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;

use egui::{ViewportCommand, ViewportId, WindowLevel};
use slothbar_core::SourceId;
use slothbar_core::layout::{Metric, Placement};
use slothbar_core::settings::{DensityChoice, Settings, ThemeChoice};
use slothbar_core::{Timestamp, Topic};
use slothbar_theme::{Density, Mode};
use slothbar_ui::compact;
use slothbar_ui::dashboard::Tab;
use slothbar_ui::overlay::{Place, Series};
use slothbar_ui::window::Section;
use slothbar_ui::{Action, MainWindow, Page, Points, View};
use slothbar_usage::UsageService;

use crate::background::Background;
use crate::dialogs::{Answer, Dialogs};
use crate::records::Report;
use crate::surfaces::{self, Surfaces};
use crate::tray::Request;
use crate::widget::{self, Widget, Wish};

/// macOS runs its menu bar on the main event loop, so the window is hidden there and not closed.
pub const STAYS_HIDDEN: bool = cfg!(target_os = "macos");
/// Default size of the main window.
pub const SIZE: [f32; 2] = [972.0, 640.0];
/// Smallest size of the main window, except for the compact dashboard.
pub const MIN_SIZE: [f32; 2] = [400.0, 320.0];

/// What the main window opens with.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Destination {
    /// The page, or `None` for the one it was on.
    page: Option<Page>,
    /// The metric that the timeline is about.
    metric: Option<Metric>,
    /// The disk that the page of disks is about.
    disk: Option<SourceId>,
}

impl Destination {
    /// The timeline of one metric.
    pub fn metric(metric: Metric) -> Self {
        Self {
            page: Some(Page::default()),
            metric: Some(metric),
            disk: None,
        }
    }

    /// The page of disks. Without a disk it stays on the one shown last, or shows the first.
    pub fn disks(disk: Option<SourceId>) -> Self {
        Self {
            page: Some(Page::Dashboard(Tab::Disks)),
            metric: None,
            disk,
        }
    }

    /// The first page of the settings.
    pub fn settings() -> Self {
        Page::Settings(Section::default()).into()
    }
}

impl From<Page> for Destination {
    fn from(page: Page) -> Self {
        Self {
            page: Some(page),
            metric: None,
            disk: None,
        }
    }
}

/// The title of the main window.
pub const NAME: &str = "SlothBar";

/// The log target of what `slothbar-bench` measures.
pub const TIMING: &str = "slothbar::timing";

/// How a window ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Ending {
    /// The user closed the window.
    #[default]
    Closed,
    /// The user asked for the main window while only overlays or the widget were open.
    OpenMain(Destination),
    /// The user quit SlothBar.
    Quit,
}

/// The main window with the overlays and the widget, or only these while it is closed.
pub struct App {
    background: Rc<RefCell<Background>>,
    surfaces: Rc<RefCell<Surfaces>>,
    ending: Rc<RefCell<Ending>>,
    hidden: bool,
    closing: bool,
    /// How to end if the user agrees to lose what was not saved.
    asked_to_end: Ending,
    window: MainWindow,
    widget: Widget,
    dialogs: Dialogs,
    appearance: Option<(Mode, Density, bool)>,
    /// The page in the last frame.
    last_page: Option<Page>,
    /// Size of the window before it became compact.
    full_size: Option<egui::Vec2>,
    /// Whether a benchmark still waits to hear about the first frame.
    reports_first_frame: bool,
    /// Whether the window existed in an earlier frame, so that its content is on the screen.
    drawn: bool,
}

impl App {
    /// Connects the window to what is already running. The window tells `ending` why it closed.
    pub fn new(
        context: &egui::Context,
        background: Rc<RefCell<Background>>,
        surfaces: Rc<RefCell<Surfaces>>,
        ending: Rc<RefCell<Ending>>,
        main_window: Option<Destination>,
    ) -> Self {
        slothbar_theme::install_fonts(context);
        let window = {
            let mut background = background.borrow_mut();
            background.waker.set_window(Some(context.clone()));
            background.show_tray();
            let known = background.host.placement_problem(Placement::Floating);
            if context.embed_viewports() && known.is_none() {
                let reason = "This system does not allow a second window.";
                let floating = (Placement::Floating, reason.to_owned());
                background.host.unavailable_placements.push(floating);
            }
            MainWindow::new(&background.settings)
        };
        let mut app = Self {
            background,
            surfaces,
            ending,
            hidden: true,
            closing: false,
            asked_to_end: Ending::default(),
            window,
            widget: Widget::default(),
            dialogs: Dialogs::default(),
            appearance: None,
            last_page: None,
            full_size: None,
            reports_first_frame: main_window.is_some()
                && tracing::enabled!(target: TIMING, tracing::Level::DEBUG),
            drawn: false,
        };
        if let Some(destination) = main_window {
            app.set_hidden(context, false);
            app.go(context, destination);
        } else if STAYS_HIDDEN {
            app.set_hidden(context, true);
        }
        app
    }

    /// Shows the main window in front.
    fn open_main(&mut self, context: &egui::Context, destination: Destination) {
        if self.hidden && !STAYS_HIDDEN {
            // Another kind of window takes over.
            self.close(context, Ending::OpenMain(destination));
        } else {
            self.set_hidden(context, false);
            self.go(context, destination);
        }
    }

    fn go(&mut self, context: &egui::Context, destination: Destination) {
        if let Some(metric) = destination.metric {
            self.window.look_at_metric(metric);
        }
        if let Some(disk) = destination.disk {
            self.window.look_at_disk(disk);
        }
        // The first launch comes before everything else.
        if let Some(page) = destination.page
            && self.window.page() != Page::Onboarding
        {
            if self.window.page() == Page::Compact {
                self.set_compact(context, false, false);
            }
            self.window.open(page);
        }
    }

    /// Whether nothing would be lost by closing the window. Otherwise the window asks the user.
    fn may_close(&mut self, ending: Ending) -> bool {
        self.asked_to_end = ending;
        self.hidden || self.window.may_close(&self.background.borrow().settings)
    }

    fn close(&mut self, context: &egui::Context, ending: Ending) {
        if matches!(ending, Ending::Quit) {
            self.background.borrow_mut().begin_to_quit();
        }
        *self.ending.borrow_mut() = ending;
        self.closing = true;
        context.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
    }

    /// Shows the window in front, or hides it.
    fn set_hidden(&mut self, context: &egui::Context, hidden: bool) {
        self.hidden = hidden;
        let root = |command| context.send_viewport_cmd_to(ViewportId::ROOT, command);
        root(ViewportCommand::Visible(!hidden));
        slothbar_platform::window_visible(!hidden);
        if !hidden {
            root(ViewportCommand::Minimized(false));
            root(ViewportCommand::Focus);
        }
    }

    fn serve(&mut self, context: &egui::Context, request: Request) {
        match request {
            Request::Quit => self.close(context, Ending::Quit),
            Request::Open => self.open_main(context, Destination::default()),
            Request::Settings => self.open_main(context, Destination::settings()),
            Request::Overlay(metric, anchor) => {
                self.open_overlay(context, metric, |_, size| {
                    anchor.map(|anchor| surfaces::beside(&anchor, size))
                });
            }
            // Windows are open already, and pausing is handled in the background part.
            Request::Prepare | Request::TogglePause => {}
        }
    }

    /// Opens the overlay of `metric`, or its graph if it has none. `place` finds a place for an
    /// overlay of a given size.
    fn open_overlay(
        &mut self,
        context: &egui::Context,
        metric: Metric,
        place: impl FnOnce(&Widget, egui::Vec2) -> Option<Place>,
    ) {
        let mut surfaces = self.surfaces.borrow_mut();
        let opened = surfaces.activate(metric, &self.background.borrow(), |size| {
            place(&self.widget, size)
        });
        drop(surfaces);
        if !opened {
            self.open_main(context, Destination::metric(metric));
        }
        context.request_repaint_of(ViewportId::ROOT);
    }

    fn set_compact(&mut self, context: &egui::Context, compact: bool, on_top: bool) {
        let root = |command| context.send_viewport_cmd_to(ViewportId::ROOT, command);
        let (size, smallest) = if compact {
            if self.full_size.is_none() {
                let size = |input: &egui::InputState| input.viewport_rect().size();
                self.full_size = Some(context.input_for(ViewportId::ROOT, size));
            }
            (compact::SIZE.into(), compact::SIZE)
        } else {
            let size = self.full_size.take();
            (size.unwrap_or_else(|| SIZE.into()), MIN_SIZE)
        };
        root(ViewportCommand::MinInnerSize(smallest.into()));
        root(ViewportCommand::InnerSize(size));
        root(ViewportCommand::WindowLevel(if on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        }));
    }

    fn act(&mut self, context: &egui::Context, action: Action) {
        match action {
            Action::OpenOverlay(metric) => self.open_overlay(context, metric, |_, _| None),
            Action::Inspect(process) => {
                self.surfaces.borrow_mut().inspect(process);
                context.request_repaint_of(ViewportId::ROOT);
            }
            Action::SetCompact { compact, on_top } => self.set_compact(context, compact, on_top),
            Action::Quit => {
                if self.may_close(Ending::Quit) {
                    self.close(context, Ending::Quit);
                } else {
                    self.set_hidden(context, false);
                }
            }
            Action::CloseAnyway => self.close(context, self.asked_to_end.clone()),
            Action::ExportSettings => {
                let settings = self.background.borrow().settings.clone();
                self.dialogs.export(&settings, context.clone());
            }
            Action::ChooseImport => self.dialogs.import(context.clone()),
            Action::Change(settings) => self.background.borrow_mut().change(*settings),
            Action::SetPaused(paused) => self.background.borrow_mut().set_paused(paused),
            Action::SetAutostart(enabled) => self.background.borrow_mut().set_autostart(enabled),
            Action::Delete(what) => self.background.borrow_mut().delete(what),
            Action::StartSpeedTest => self.background.borrow_mut().start_speed_test(),
            Action::StopSpeedTest => self.background.borrow().stop_speed_test(),
            Action::ExportReport {
                title,
                scope,
                period,
                format,
            } => {
                let report = Report {
                    title,
                    scope,
                    period,
                    format,
                };
                self.dialogs.export_report(report, context.clone());
            }
            Action::ChooseReportFolder => self.dialogs.report_folder(context.clone()),
            Action::BackUp => self.background.borrow_mut().back_up(),
            Action::RestoreBackup => self.background.borrow_mut().restore_backup(),
            Action::ReplaceSettingsFile => self.background.borrow_mut().replace_settings_file(),
            Action::DismissNotice(index) => {
                let notices = &mut self.background.borrow_mut().host.notices;
                if index < notices.len() {
                    notices.remove(index);
                }
            }
        }
    }

    /// Measures what is on screen and follows changes of the appearance.
    fn update(&mut self, context: &egui::Context) {
        let mut background = self.background.borrow_mut();
        let mut topics = BTreeSet::new();
        if !self.hidden {
            topics.extend(self.window.topics(&background.settings));
        }
        if widget::is_wanted(&background) {
            topics.extend(widget::topics(&background));
        }
        background.measure(topics);
        let questions = if self.hidden {
            Vec::new()
        } else {
            self.window.questions(&background.settings)
        };
        background.ask(questions);
        // Free space on the taskbar changes, and these pages show where metrics can go.
        let page = self.window.page();
        let shows_places = matches!(page, Page::Onboarding | Page::Settings(Section::Layout));
        if shows_places && self.last_page != Some(page) {
            background.read_desktop();
        }
        self.last_page = Some(page);
        let appearance = appearance(&background.settings, context);
        if self.appearance != Some(appearance) {
            let (mode, density, reduced_motion) = appearance;
            slothbar_theme::apply(context, mode, density, reduced_motion);
            self.appearance = Some(appearance);
        }
    }

    /// Keeps the overlays and the widget on screen while there is no main window, and ends when
    /// none is left.
    fn update_parent(&mut self, context: &egui::Context) {
        let background = self.background.borrow();
        let (widget, tray) = (widget::is_wanted(&background), background.tray_available());
        drop(background);
        let surfaces = self.surfaces.borrow();
        surfaces.keep_painting(context);
        let overlays = surfaces.is_open();
        drop(surfaces);
        if widget && !self.widget.is_open() && STAYS_HIDDEN {
            // Nothing is drawn while every window is hidden, so ask once for the first frame.
            context.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        if widget || overlays || STAYS_HIDDEN {
            return;
        }
        if self.widget.is_open() && !tray {
            // The user hid the widget, and the main window is the only other way back.
            self.close(context, Ending::OpenMain(Destination::default()));
        } else {
            self.close(context, Ending::Closed);
        }
    }
}

impl App {
    /// Handles what happened since the last frame.
    fn handle(&mut self, context: &egui::Context) {
        if self.reports_first_frame {
            if self.drawn {
                self.reports_first_frame = false;
                tracing::debug!(target: TIMING, "the first frame is shown");
            } else {
                // The content is laid out once before the window exists.
                self.drawn = context.input(|input| input.viewport().title.is_some());
                context.request_repaint();
            }
        }
        // An overlay that opened while this window closes would close with it. What the user asks
        // for now waits for the next window, or for the next frame if this one stays.
        let close_requested = context.input(|input| input.viewport().close_requested());
        if !self.closing && !close_requested {
            let requests = self.background.borrow_mut().poll();
            for request in requests {
                self.serve(context, request);
            }
        }
        match self.dialogs.answer() {
            Some(Answer::Import(settings)) => self.window.settings.propose_import(*settings),
            Some(Answer::ReportInto(report, folder)) => {
                self.background.borrow_mut().export(*report, folder);
            }
            Some(Answer::ReportFolder(folder)) => {
                let mut background = self.background.borrow_mut();
                let mut settings = background.settings.clone();
                settings.usage.reports.folder = Some(folder);
                background.change(settings);
            }
            Some(Answer::Problem(problem)) => self.background.borrow_mut().report(problem),
            Some(Answer::Nothing) | None => {}
        }
        if self.closing {
            return;
        }
        if close_requested {
            if STAYS_HIDDEN && self.background.borrow().tray_available() {
                context.send_viewport_cmd(ViewportCommand::CancelClose);
                self.set_hidden(context, true);
            } else if !self.may_close(Ending::Closed) {
                context.send_viewport_cmd(ViewportCommand::CancelClose);
                context.request_repaint();
            }
        }
        self.update(context);
        if self.hidden {
            self.update_parent(context);
        }
    }

    /// Draws everything that is open.
    fn show(&mut self, ui: &mut egui::Ui) {
        let context = ui.ctx().clone();
        let shared = Rc::clone(&self.background);
        let mut background = shared.borrow_mut();
        let (mode, density, _) = appearance(&background.settings, &context);
        let destination = self
            .surfaces
            .borrow_mut()
            .show(&context, &mut background, mode, density);

        let snapshot = background.engine.snapshot();
        let shows_graphs =
            matches!(self.window.page(), Page::Dashboard(tab) if tab.has_time_axis());
        if !self.hidden && shows_graphs {
            background.load_recorded(&snapshot);
        }
        let now = background.clock.now();
        let history = |metric, since| points(&background, metric, now, since);
        let speed_test = background.speed_test();
        let usage = background.usage.as_ref().map(UsageService::view);
        let view = View {
            snapshot: &snapshot,
            now,
            settings: &background.settings,
            palette: mode.palette(),
            history: &history,
            history_version: background.recorded.version(),
            activity: &background.activity,
            host: &background.host,
            records: background.records.answers(),
            usage: usage.as_deref(),
            speed_test: &speed_test,
        };
        let mut actions = Vec::new();
        if !self.hidden {
            actions = self.window.show(ui, &view);
        }
        let (mut widget_actions, mut wish) = (Vec::new(), Wish::Nothing);
        if widget::is_wanted(&background) {
            let shell = background.shell.as_ref();
            (widget_actions, wish) = self.widget.show(&context, &view, shell);
        } else if !self.hidden {
            self.widget.close();
        }
        drop(background);
        let recording = !self.hidden && self.window.records_shortcut();
        self.background.borrow_mut().hold_shortcuts(recording);
        // Overlays and the widget are not windows to switch to.
        slothbar_platform::show_only_in_switcher((!self.hidden).then_some(NAME));

        if !actions.is_empty() || !widget_actions.is_empty() {
            // The change is on screen in the next frame.
            context.request_repaint_of(ViewportId::ROOT);
        }
        for action in actions {
            self.act(&context, action);
        }
        for action in widget_actions {
            match action {
                Action::OpenOverlay(metric) => self.open_overlay(&context, metric, Widget::beside),
                action => self.act(&context, action),
            }
        }
        match wish {
            Wish::Nothing => {}
            Wish::Open => self.open_main(&context, Destination::default()),
            Wish::Edit => self.open_main(&context, Page::Settings(Section::Layout).into()),
        }
        if let Some(destination) = destination {
            self.open_main(&context, destination);
        }
    }
}

/// On macOS, where one window stays for as long as SlothBar runs.
impl eframe::App for App {
    fn logic(&mut self, context: &egui::Context, _: &mut eframe::Frame) {
        self.handle(context);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.show(ui);
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        // When the user signs out or quits from the Dock, macOS ends the process inside the event
        // loop, so `main` gets no chance to save.
        if STAYS_HIDDEN && let Ok(mut background) = self.background.try_borrow_mut() {
            self.surfaces.borrow_mut().close_all(&mut background);
            background.shutdown();
        }
    }
}

/// Everywhere else. Without the main window there are only overlays and the floating widget, and
/// nobody sees `ui`.
impl slothbar_window::Program for App {
    fn frame(&mut self, ui: &mut egui::Ui) {
        let context = ui.ctx().clone();
        self.handle(&context);
        self.show(ui);
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // What only the windows needed. Background records keep their topics.
        if let Ok(mut background) = self.background.try_borrow_mut() {
            background.measure(std::iter::empty::<Topic>());
            background.hold_shortcuts(false);
        }
    }
}

/// Recorded values of `metric` since a moment, from oldest to newest.
fn points(background: &Background, metric: Metric, now: Timestamp, since: Timestamp) -> Points {
    let mut points: Points = background.engine.with_history(|history| {
        history.series(metric).map_or_else(Vec::new, |series| {
            series
                .iter()
                .rev()
                .take_while(|(at, _)| at.monotonic >= since.monotonic)
                .copied()
                .collect()
        })
    });
    points.reverse();
    // Before SlothBar started, and for more than an hour, only saved averages per minute exist.
    // Longer graphs need fewer points, because several fall on one pixel.
    let step = match now.elapsed_since(since).as_secs() {
        ..=2_400 => 1,
        2_401..=10_800 => 5,
        _ => 60,
    };
    let series = Series::Metric(metric);
    let recorded = &background.recorded;
    recorded.before(&series, points, now, since.unix_millis, |_| step)
}

fn appearance(settings: &Settings, context: &egui::Context) -> (Mode, Density, bool) {
    (
        mode(settings.theme, context),
        match settings.density {
            DensityChoice::Compact => Density::Compact,
            DensityChoice::Comfortable => Density::Comfortable,
        },
        settings.reduced_motion,
    )
}

/// The palette for the user's choice, following the system where asked to.
fn mode(choice: ThemeChoice, context: &egui::Context) -> Mode {
    match choice {
        ThemeChoice::Light => Mode::Light,
        ThemeChoice::Dark => Mode::Dark,
        ThemeChoice::HighContrast => Mode::HighContrast,
        ThemeChoice::System => match context.system_theme() {
            Some(egui::Theme::Dark) => Mode::Dark,
            _ => Mode::Light,
        },
    }
}
