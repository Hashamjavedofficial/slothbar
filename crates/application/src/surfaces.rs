//! Connects the overlays and the inspector to the engine, the settings and the main window.

use std::cell::OnceCell;
use std::time::Instant;

use slothbar_collectors::SystemAppCatalog;
use slothbar_core::apps::AppCatalog;
use slothbar_core::layout::Metric;
use slothbar_core::overlay::{OverlayKind, OverlaySettings};
use slothbar_core::sample::ProcessKey;
use slothbar_core::usage::Cycle;
use slothbar_core::{DemandGuard, Topic};
use slothbar_network::{AppTraffic, AppTrafficStatus, AppTrafficView};
use slothbar_platform::geometry::place_overlay;
use slothbar_platform::programs;
use slothbar_theme::{Density, Mode};
use slothbar_ui::Page;
use slothbar_ui::dashboard::Tab;
use slothbar_ui::dashboard::hardware::Device;
use slothbar_ui::overlay::{Action, AppSpeeds, DataUsage, Inputs, Overlays, Place, Series};
use slothbar_ui::records::Question;
use slothbar_ui::window::Section;
use slothbar_usage::UsageService;

use crate::app::{Destination, TIMING};
use crate::background::Background;
use crate::recorded::{data_usage, disk_today, step_before};
use crate::records::Records;
use crate::tray::Anchor;

/// The open overlays, and what they show that the engine does not measure.
pub struct Surfaces {
    overlays: Overlays,
    /// Names and icons. It has a thread, so it exists only while an overlay is open. `None` if
    /// that thread could not start.
    catalog: OnceCell<Option<SystemAppCatalog>>,
    /// The speeds of applications, from the user's permission until SlothBar quits.
    app_speeds: Option<MeasuredApplications>,
    /// What the overlays want to know from saved history.
    records: Records,
    /// When the overlay that is about to appear was asked for.
    opening: Option<Instant>,
}

/// Keeps the helper running that measures the speeds of applications.
struct MeasuredApplications {
    _view: AppTrafficView,
    /// Without a demand the collector rests, which ends the helper. Totals also need it, because
    /// only a process that is still there can be told from a later one with the same number.
    _demand: DemandGuard,
}

impl Surfaces {
    pub fn new(background: &Background) -> Self {
        Self {
            overlays: Overlays::new(
                background.engine.demand(),
                background.settings.overlays.clone(),
            ),
            catalog: OnceCell::new(),
            app_speeds: None,
            records: Records::default(),
            opening: None,
        }
    }

    /// Opens or closes the overlay of `metric`. Returns whether it has one. `place` finds a place
    /// for an overlay of a given size. The tray does not say where it is on the screen, so without
    /// one the desktop chooses.
    pub fn activate(
        &mut self,
        metric: Metric,
        background: &Background,
        place: impl FnOnce(egui::Vec2) -> Option<Place>,
    ) -> bool {
        self.opening = Some(Instant::now());
        tracing::trace!(target: TIMING, "an overlay was asked for");
        let place = place(self.overlays.size(metric));
        let has_one = self
            .overlays
            .activate(metric, place, background.clock.now());
        self.mark_open(background);
        has_one
    }

    /// Opens the inspector on the application that contains `process`.
    pub fn inspect(&mut self, process: ProcessKey) {
        self.overlays.inspect(process);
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
        self.release_unused(background);
        self.mark_open(background);
        self.save(background);
    }

    /// Closes everything before SlothBar quits.
    pub fn close_all(&mut self, background: &mut Background) {
        self.overlays.close_all();
        self.app_speeds = None;
        self.release_unused(background);
        self.save(background);
    }

    /// Ends what only an open overlay needs. The speeds of applications go on, so that the user is
    /// not asked again each time. Only the reason why they stopped goes with the overlay.
    fn release_unused(&mut self, background: &Background) {
        if !self.overlays.is_open() {
            self.catalog.take();
        }
        if !self.overlays.shows_applications_network()
            && matches!(
                background.app_traffic().status(),
                AppTrafficStatus::Stopped(_)
            )
        {
            self.app_speeds = None;
        }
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
        let now = background.clock.now();
        if self.overlays.is_open() {
            background.load_recorded(&snapshot);
        }
        let tracked = background.settings.usage.record_disk_use && self.overlays.shows_disk_use();
        let today = Question::DiskUse(Cycle::Day);
        self.records.ask(
            tracked.then(|| today.clone()).into_iter().collect(),
            background.usage.as_ref(),
            background.settings.usage.retention,
        );
        let view = background.usage.as_ref().map(UsageService::view);
        let usage = DataUsage {
            disk_today: disk_today(self.records.answers().disk_use(&today)),
            ..data_usage(view.as_deref())
        };
        let recorded = &background.recorded;
        let history = |series: &Series| {
            let live = background.engine.with_history(|history| {
                match series {
                    Series::Metric(metric) => history.series(*metric),
                    Series::Gpu(device) => history.gpu(device),
                }
                .map(|series| series.iter().copied().collect())
                .unwrap_or_default()
            });
            recorded.before(series, live, now, i64::MIN, step_before(now))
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
                usage: &usage,
                speed_test: &background.speed_test(),
                app_speeds: app_speeds(&background.app_traffic().status()),
                may_end: &programs::may_end,
            },
        );
        self.release_unused(background);
        self.mark_open(background);
        if !self.is_open() {
            self.opening = None;
        } else if self.overlays.is_on_screen()
            && let Some(asked) = self.opening.take()
        {
            // Drawing includes showing the finished frame.
            let took = asked.elapsed();
            tracing::debug!(target: TIMING, ?took, "an overlay is shown");
        }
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
                Action::ReturnFocus => {
                    if let Some(strip) = background.strip() {
                        strip.return_focus();
                    }
                }
                Action::OpenDashboard(kind) => destination = Some(about(kind)),
                Action::StartSpeedTest => background.start_speed_test(),
                Action::StopSpeedTest => background.stop_speed_test(),
                Action::ShowAppSpeeds => {
                    self.app_speeds = Some(MeasuredApplications {
                        _demand: background.engine.demand().request(Topic::ProcessNetwork),
                        _view: background.app_traffic().show(),
                    });
                    context.request_repaint();
                }
                Action::EndProgram(request) => {
                    if let Err(why) = programs::end(&request) {
                        tracing::info!(how = ?request.how, ?why, "a program was not ended");
                        self.overlays.refuse_end(&request, &why);
                        context.request_repaint();
                    }
                }
                Action::HideAppSpeeds => self.app_speeds = None,
                Action::ChooseAdapter | Action::SetUpSpeedTest => {
                    destination = Some(Page::Settings(Section::Network).into());
                }
                Action::OpenHistorySettings => {
                    destination = Some(Page::Settings(Section::Privacy).into());
                }
                Action::OpenConnections => {
                    destination = Some(Page::Dashboard(Tab::Network).into());
                }
                Action::OpenDiskUse => destination = Some(Destination::device(Device::Disks)),
                Action::OpenUsageHistory => {
                    destination = Some(Page::Dashboard(Tab::Reports).into());
                }
                Action::OpenQuota => {
                    destination = Some(Page::Settings(Section::Plans).into());
                }
            }
        }
        destination
    }
}

fn app_speeds(status: &AppTrafficStatus) -> AppSpeeds {
    match status {
        _ if !AppTraffic::supported() => AppSpeeds::NotOffered,
        AppTrafficStatus::Off => AppSpeeds::Offered,
        AppTrafficStatus::Stopped(_) => AppSpeeds::Stopped,
        AppTrafficStatus::Asking => AppSpeeds::Asking,
        AppTrafficStatus::Measuring => AppSpeeds::Measured,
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
        OverlayKind::Disk => Destination::device(Device::Disks),
        OverlayKind::Network => Page::Dashboard(Tab::Network).into(),
        OverlayKind::Inspector => Page::Dashboard(Tab::Applications).into(),
    }
}

/// Space between the taskbar and an overlay, in points.
const GAP: f32 = 8.0;

/// The place for an overlay of `size` points beside a clicked metric.
pub fn beside(anchor: &Anchor, size: egui::Vec2) -> Place {
    let scale = anchor.scale;
    let pixels = |points: f32| (points * scale).round() as i32;
    let place = place_overlay(
        anchor.area,
        (pixels(size.x), pixels(size.y)),
        anchor.edge,
        anchor.work_area,
        pixels(GAP),
    );
    Place {
        area: egui::Rect::from_min_size(
            egui::pos2(place.x as f32, place.y as f32) / scale,
            egui::vec2(place.width as f32, place.height as f32) / scale,
        ),
        scale: Some(scale),
    }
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
        let place = beside(&anchor, egui::vec2(400.0, 600.0)).area;
        assert_eq!(place.min, egui::pos2(100.0, 432.0));
        assert_eq!(place.size(), egui::vec2(400.0, 600.0));
    }
}
