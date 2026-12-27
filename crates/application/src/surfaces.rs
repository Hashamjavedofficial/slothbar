//! Connects the overlays and the inspector to the engine, the settings and the main window.

use std::cell::OnceCell;

use slothbar_collectors::SystemAppCatalog;
use slothbar_core::apps::AppCatalog;
use slothbar_core::layout::Metric;
use slothbar_platform::geometry::place_overlay;
use slothbar_theme::{Density, Mode};
use slothbar_ui::overlay::{Action, Inputs, Overlays, Series};
use slothbar_usage::UsageService;

use crate::background::Background;
use crate::recorded::{Recorded, data_usage};
use crate::tray::Anchor;

/// The open overlays, and what they show that the engine does not measure.
pub struct Surfaces {
    overlays: Overlays,
    recorded: Recorded,
    /// Names and icons. It has a thread, so it exists only while an overlay is open. `None` if
    /// that thread could not start.
    catalog: OnceCell<Option<SystemAppCatalog>>,
}

impl Surfaces {
    pub fn new(background: &Background) -> Self {
        Self {
            overlays: Overlays::new(
                background.engine.demand(),
                background.settings.overlays.clone(),
            ),
            recorded: Recorded::default(),
            catalog: OnceCell::new(),
        }
    }

    /// Opens or closes the overlay of `metric`, beside `anchor` if the metric was clicked on the
    /// taskbar. Returns whether it has one.
    pub fn activate(
        &mut self,
        metric: Metric,
        anchor: Option<Anchor>,
        background: &Background,
    ) -> bool {
        let place = anchor.map(|anchor| beside(&anchor, self.overlays.size(metric)));
        let has_one = self
            .overlays
            .activate(metric, place, background.clock.now());
        self.mark_open(background);
        has_one
    }

    /// Shows on the strip which metric has its overlay open.
    fn mark_open(&self, background: &Background) {
        if let Some(strip) = background.strip() {
            strip.set_open(self.overlays.open_metric());
        }
    }

    /// Closes what is not pinned and prepares the rest for another window.
    pub fn window_closed(&mut self, background: &mut Background) {
        self.overlays.move_to_new_context();
        if !self.overlays.is_open() {
            self.catalog.take();
        }
        self.mark_open(background);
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
        let now = background.clock.now();
        if self.overlays.is_open()
            && let Some(usage) = &background.usage
        {
            self.recorded.update(usage, &snapshot, now);
        }
        let view = background.usage.as_ref().map(UsageService::view);
        let recorded = &self.recorded;
        let history = |series: &Series| {
            let live = background.engine.with_history(|history| {
                match series {
                    Series::Metric(metric) => history.series(*metric),
                    Series::Gpu(device) => history.gpu(device),
                }
                .map(|series| series.iter().copied().collect())
                .unwrap_or_default()
            });
            recorded.before(series, live, now)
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
                now,
                settings: &background.settings,
                mode,
                density,
                history: &history,
                activity: Some(&background.activity),
                catalog: catalog.map(|catalog| catalog as &dyn AppCatalog),
                usage: &data_usage(view.as_deref()),
            },
        );
        if !self.overlays.is_open() {
            self.catalog.take();
        }
        self.mark_open(background);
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
                Action::ReturnFocus => {
                    if let Some(strip) = background.strip() {
                        strip.return_focus();
                    }
                }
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

/// Space between the taskbar and an overlay, in points.
const GAP: f32 = 8.0;

/// The place for an overlay of `size` points beside a clicked metric, in points.
fn beside(anchor: &Anchor, size: egui::Vec2) -> egui::Rect {
    let scale = anchor.scale;
    let pixels = |points: f32| (points * scale).round() as i32;
    let place = place_overlay(
        anchor.area,
        (pixels(size.x), pixels(size.y)),
        anchor.edge,
        anchor.work_area,
        pixels(GAP),
    );
    egui::Rect::from_min_size(
        egui::pos2(place.x as f32, place.y as f32) / scale,
        egui::vec2(place.width as f32, place.height as f32) / scale,
    )
}

#[cfg(test)]
mod tests {
    use slothbar_platform::geometry::{Edge, Rect};

    use super::*;

    #[test]
    fn an_overlay_opens_above_its_metric_in_points() {
        let anchor = Anchor {
            area: Rect::new(150, 1560, 90, 72),
            edge: Edge::Bottom,
            work_area: Rect::new(0, 0, 2880, 1560),
            scale: 1.5,
        };
        let place = beside(&anchor, egui::vec2(400.0, 600.0));
        assert_eq!(place.min, egui::pos2(100.0, 432.0));
        assert_eq!(place.size(), egui::vec2(400.0, 600.0));
    }
}
