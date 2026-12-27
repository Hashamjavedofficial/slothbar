//! Connects the overlays and the inspector to the engine, the settings and the main window.

use std::cell::OnceCell;

use slothbar_collectors::SystemAppCatalog;
use slothbar_core::apps::AppCatalog;
use slothbar_core::layout::Metric;
use slothbar_core::reading::{Reading, Unavailable, UnavailableKind};
use slothbar_theme::{Density, Mode};
use slothbar_ui::overlay::{Action, DataUsage, Inputs, Overlays, Series};

use crate::background::Background;

/// The open overlays, and what they show that the engine does not measure.
pub struct Surfaces {
    overlays: Overlays,
    usage: DataUsage,
    /// Names and icons. It has a thread, so it exists only while an overlay is open. `None` if
    /// that thread could not start.
    catalog: OnceCell<Option<SystemAppCatalog>>,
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
            catalog: OnceCell::new(),
        }
    }

    /// Opens or closes the overlay of `metric`. Returns whether it has one.
    pub fn activate(&mut self, metric: Metric, background: &Background) -> bool {
        // The tray says which metric was chosen and not where it is on the screen, so the desktop
        // chooses the place.
        self.overlays.activate(metric, None, background.clock.now())
    }

    /// Closes what is not pinned and prepares the rest for another window.
    pub fn window_closed(&mut self, background: &mut Background) {
        self.overlays.move_to_new_context();
        if !self.overlays.is_open() {
            self.catalog.take();
        }
        self.save(background);
    }

    /// Closes everything before SlothBar quits.
    pub fn close_all(&mut self, background: &mut Background) {
        self.overlays.close_all();
        self.save(background);
    }

    fn save(&mut self, background: &mut Background) {
        if let Some(overlays) = self.overlays.take_changes() {
            background.settings.overlays = overlays;
            background.save_settings();
        }
    }

    pub fn is_open(&self) -> bool {
        self.overlays.is_open()
    }

    /// Keeps the overlays drawing while the main window is hidden.
    pub fn keep_painting(&self, context: &egui::Context) {
        self.overlays.keep_painting(context);
    }

    /// Draws every open overlay, and handles what needs no other window. Returns whether the
    /// user asked for something that the main window shows.
    pub fn show(
        &mut self,
        context: &egui::Context,
        background: &mut Background,
        mode: Mode,
        density: Density,
    ) -> bool {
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
        let catalog = self.overlays.is_open().then(|| {
            self.catalog.get_or_init(|| {
                let waker = background.waker.clone();
                SystemAppCatalog::start(move || waker.wake())
                    .map_err(|error| tracing::warn!(%error, "no application names"))
                    .ok()
            })
        });
        let catalog = catalog.and_then(Option::as_ref);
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
                catalog: catalog.map(|catalog| catalog as &dyn AppCatalog),
                usage: &self.usage,
            },
        );
        if !self.overlays.is_open() {
            self.catalog.take();
        }
        let mut open_window = false;
        for action in actions {
            match action {
                Action::SavePreferences(overlays) => {
                    background.settings.overlays = overlays;
                    background.save_settings();
                }
                Action::SetPrivacyMode(on) => {
                    background.settings.privacy_mode = on;
                    background.save_settings();
                }
                // Focus returns by itself where no taskbar strip had it.
                Action::ReturnFocus => {}
                Action::OpenDashboard(_)
                | Action::OpenUsageHistory
                | Action::ChooseAdapter
                | Action::OpenSpeedTest
                | Action::OpenConnections
                | Action::OpenQuota
                | Action::OpenHistorySettings => open_window = true,
            }
        }
        open_window
    }
}
