//! Connects the overlays and the inspector to the engine, the settings and the main window.

use slothbar_core::layout::Metric;
use slothbar_core::overlay::{OverlayKind, OverlaySettings};
use slothbar_core::reading::{Reading, Unavailable, UnavailableKind};
use slothbar_core::sample::ProcessKey;
use slothbar_theme::{Density, Mode};
use slothbar_ui::Page;
use slothbar_ui::dashboard::Tab;
use slothbar_ui::overlay::{Action, DataUsage, Inputs, Overlays, Series};
use slothbar_ui::window::Section;

use crate::app::Destination;
use crate::background::Background;

/// The open overlays, and what they show that the engine does not measure.
pub struct Surfaces {
    overlays: Overlays,
    usage: DataUsage,
}

impl Surfaces {
    pub fn new(background: &Background) -> Self {
        fn missing<T>() -> Reading<T> {
            Unavailable::new(UnavailableKind::Unsupported)
                .with_detail("This version does not add up usage yet")
                .into()
        }
        Self {
            overlays: Overlays::new(
                background.engine.demand(),
                background.settings.overlays.clone(),
            ),
            usage: DataUsage {
                today: missing(),
                period: missing(),
                period_name: String::new(),
                quota_left: missing(),
            },
        }
    }

    /// Opens or closes the overlay of `metric`. Returns whether it has one. `beside` finds a
    /// place for an overlay of a given size. The tray does not say where it is on the screen, so
    /// without it the desktop chooses the place.
    pub fn activate(
        &mut self,
        metric: Metric,
        background: &Background,
        beside: impl FnOnce(egui::Vec2) -> Option<egui::Rect>,
    ) -> bool {
        let place = beside(self.overlays.size(metric));
        self.overlays
            .activate(metric, place, background.clock.now())
    }

    /// Opens the inspector on the application that contains `process`.
    pub fn inspect(&mut self, process: ProcessKey) {
        self.overlays.inspect(process);
    }

    /// Closes what is not pinned and prepares the rest for another window.
    pub fn window_closed(&mut self, background: &mut Background) {
        self.overlays.move_to_new_context();
        self.save(background);
    }

    /// Closes everything before SlothBar quits.
    pub fn close_all(&mut self, background: &mut Background) {
        self.overlays.close_all();
        self.save(background);
    }

    fn save(&mut self, background: &mut Background) {
        if let Some(overlays) = self.overlays.take_changes() {
            remember(background, overlays);
        }
    }

    pub fn is_open(&self) -> bool {
        self.overlays.is_open()
    }

    /// Keeps the overlays drawing while the main window is hidden.
    pub fn keep_painting(&self, context: &egui::Context) {
        self.overlays.keep_painting(context);
    }

    /// Draws every open overlay, and handles what needs no other window. Returns what the user
    /// asked for that the main window shows.
    pub fn show(
        &mut self,
        context: &egui::Context,
        background: &mut Background,
        mode: Mode,
        density: Density,
    ) -> Option<Destination> {
        let snapshot = background.engine.snapshot();
        let history = |series: &Series| {
            background.engine.with_history(|history| {
                match series {
                    Series::Metric(metric) => history.series(*metric),
                    Series::Gpu(device) => history.gpu(device),
                }
                .map(|series| series.iter().copied().collect())
                .unwrap_or_default()
            })
        };
        let actions = self.overlays.show(
            context,
            &Inputs {
                snapshot: &snapshot,
                now: background.clock.now(),
                settings: &background.settings,
                mode,
                density,
                history: &history,
                activity: Some(&background.activity),
                catalog: None,
                usage: &self.usage,
            },
        );
        let mut destination = None;
        for action in actions {
            match action {
                Action::SavePreferences(overlays) => {
                    remember(background, overlays);
                }
                Action::SetPrivacyMode(on) => {
                    let mut settings = background.settings.clone();
                    settings.privacy_mode = on;
                    background.change(settings);
                }
                // Focus returns by itself where no taskbar strip had it.
                Action::ReturnFocus => {}
                Action::OpenDashboard(kind) => destination = Some(about(kind)),
                Action::ChooseAdapter => {
                    destination = Some(Page::Settings(Section::Network).into());
                }
                Action::OpenHistorySettings => {
                    destination = Some(Page::Settings(Section::Privacy).into());
                }
                // Totals, limits and speed tests will be on this page.
                Action::OpenConnections
                | Action::OpenUsageHistory
                | Action::OpenQuota
                | Action::OpenSpeedTest => {
                    destination = Some(Page::Dashboard(Tab::Network).into());
                }
            }
        }
        destination
    }
}

fn remember(background: &mut Background, overlays: OverlaySettings) {
    let mut settings = background.settings.clone();
    settings.overlays = overlays;
    background.change(settings);
}

/// The page of the dashboard about the subject of an overlay.
fn about(kind: OverlayKind) -> Destination {
    match kind {
        OverlayKind::Cpu => Destination::metric(Metric::Cpu),
        OverlayKind::Gpu => Destination::metric(Metric::Gpu),
        OverlayKind::Memory => Destination::metric(Metric::Memory),
        OverlayKind::Network => Page::Dashboard(Tab::Network).into(),
        OverlayKind::Inspector => Page::Dashboard(Tab::Applications).into(),
    }
}
