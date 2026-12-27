//! Connects the overlays and the inspector to the engine, the settings and the main window.

use eframe::egui;
use slothbar_core::layout::Metric;
use slothbar_core::reading::{Reading, Unavailable, UnavailableKind};
use slothbar_platform::Monitor;
use slothbar_platform::geometry::{Edge, Rect, place_overlay};
use slothbar_theme::{Density, Mode};
use slothbar_ui::overlay::{Action, DataUsage, Inputs, Overlays, Series};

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

    /// Opens or closes the overlay of `metric`, next to `anchor` if the desktop says where the user
    /// clicked. Returns whether the metric has an overlay.
    pub fn activate(
        &mut self,
        metric: Metric,
        anchor: Option<Rect>,
        background: &Background,
    ) -> bool {
        let place = anchor.and_then(|anchor| {
            let monitors = slothbar_platform::current().monitors().ok()?;
            place(anchor, self.overlays.size(metric), &monitors)
        });
        self.overlays
            .activate(metric, place, background.clock.now())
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

/// Where an overlay of `size` points opens next to `anchor`, in points.
fn place(anchor: Rect, size: egui::Vec2, monitors: &[Monitor]) -> Option<egui::Rect> {
    let monitor = monitors
        .iter()
        .find(|monitor| monitor.bounds.overlaps(anchor))?;
    let pixels = |points: f32| (points * monitor.scale).round() as i32;
    let middle = monitor.bounds.y + monitor.bounds.height / 2;
    let edge = if anchor.y < middle {
        Edge::Top
    } else {
        Edge::Bottom
    };
    let size = (pixels(size.x), pixels(size.y));
    let placed = place_overlay(anchor, size, edge, monitor.work_area);
    let points = |pixels: i32| pixels as f32 / monitor.scale;
    Some(egui::Rect::from_min_size(
        egui::pos2(points(placed.x), points(placed.y)),
        egui::vec2(points(placed.width), points(placed.height)),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_below_a_menu_bar_and_above_a_bottom_panel() {
        let monitor = Monitor {
            id: "one".to_owned(),
            bounds: Rect::new(0, 0, 3000, 2000),
            work_area: Rect::new(0, 60, 3000, 1860),
            scale: 2.0,
            primary: true,
        };
        let size = egui::vec2(400.0, 500.0);
        let place = |anchor| place(anchor, size, std::slice::from_ref(&monitor));
        let below = place(Rect::new(1000, 0, 100, 60)).expect("is on the display");
        assert_eq!((below.min, below.size()), (egui::pos2(325.0, 30.0), size));
        let above = place(Rect::new(1000, 1920, 100, 80)).expect("is on the display");
        assert_eq!(above.max.y, 960.0);
        assert_eq!(place(Rect::new(5000, 0, 100, 60)), None);
    }
}
