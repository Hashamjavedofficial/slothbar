//! What the tray icon shows and offers.

use std::collections::BTreeSet;

use slothbar_core::layout::{Layout, Metric, MetricItem, Placement};
use slothbar_core::settings::Settings;
use slothbar_core::{Reading, Snapshot, Timestamp, Topic};
use slothbar_platform::geometry::{Edge, Rect};
use slothbar_platform::surface::{self, ShellTheme};
use slothbar_platform::tray::{
    self, Tray, TrayCommand, TrayEvent, TrayFeatures, TrayImage, TrayMenuItem, TrayMetric,
    TrayState, Wake,
};
use slothbar_platform::{Monitor, ShellError};
use slothbar_widgets::{accessible_name, label, missing_text, topic, value_text};

use crate::tray_image::{self, Activity};
use crate::tray_sloth;

/// Rates below this many bytes per second count as idle, so that background chatter does not keep
/// the indicator lit.
const ACTIVE: f64 = 1024.0;

/// Where a metric was clicked, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    /// The metric's area on the taskbar.
    pub area: Rect,
    /// The edge of that taskbar. The overlay opens away from it.
    pub edge: Edge,
    /// The usable part of its display.
    pub work_area: Rect,
    /// Physical pixels per point on that display.
    pub scale: f32,
}

/// Something the user asked for outside the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Request {
    /// Show the window.
    Open,
    /// Show the settings.
    Settings,
    /// Show one metric's overlay, beside the metric if the desktop said where it was clicked.
    Overlay(Metric, Option<Anchor>),
    /// Get ready to show an overlay soon.
    Prepare,
    /// Pause or resume measuring.
    TogglePause,
    /// Exit.
    Quit,
}

/// The tray icon and what it currently shows.
pub struct TrayIcon {
    tray: Box<dyn Tray>,
    features: TrayFeatures,
    shown: TrayState,
    drawn: Icons,
}

/// The icons that were drawn last. They change much less often than the rates.
#[derive(Default)]
struct Icons(Option<(Activity, Option<ShellTheme>, Vec<TrayImage>)>);

impl Icons {
    fn get(&mut self, activity: Activity) -> Vec<TrayImage> {
        let theme = surface::taskbar_theme();
        if let Some((shown, on, icons)) = &self.0
            && (*shown, *on) == (activity, theme)
        {
            return icons.clone();
        }
        let icons = theme.map_or_else(
            || tray_image::icons(activity),
            |theme| tray_sloth::icons(activity, theme),
        );
        self.0 = Some((activity, theme, icons.clone()));
        icons
    }
}

impl TrayIcon {
    /// Creates the icon. It shows "…" until the first measurement.
    pub fn new(now: Timestamp, wake: Wake) -> Result<Self, ShellError> {
        let mut drawn = Icons::default();
        let shown = state(
            &Snapshot::default(),
            now,
            &Settings::default(),
            false,
            TrayFeatures::default(),
            &mut drawn,
        );
        let tray = tray::create(&shown, wake)?;
        Ok(Self {
            features: tray.features(),
            tray,
            shown,
            drawn,
        })
    }

    /// The topics that the tray needs for what it shows all the time.
    pub fn topics(&self, layout: &Layout) -> BTreeSet<Topic> {
        if !self.tray.available() || self.features == TrayFeatures::default() {
            return BTreeSet::new();
        }
        visible(layout)
            .filter_map(|item| topic(item.metric))
            .collect()
    }

    /// Whether the desktop shows the icon.
    pub fn available(&self) -> bool {
        self.tray.available()
    }

    /// What the user asked for since the last call.
    pub fn poll(&mut self) -> Vec<Request> {
        self.tray
            .poll()
            .into_iter()
            .filter_map(|event| match event {
                TrayEvent::Activated { .. } => Some(Request::Open),
                TrayEvent::MetricActivated { metric, anchor } => {
                    let anchor = anchor.and_then(|area| {
                        let monitors = slothbar_platform::current().monitors().ok()?;
                        self::anchor(area, &monitors)
                    });
                    Some(Request::Overlay(metric, anchor))
                }
                TrayEvent::Command(command) => Some(match command {
                    TrayCommand::Open => Request::Open,
                    TrayCommand::Settings => Request::Settings,
                    TrayCommand::Overlay(metric) => Request::Overlay(metric, None),
                    TrayCommand::TogglePause => Request::TogglePause,
                    TrayCommand::Quit => Request::Quit,
                }),
                TrayEvent::AvailabilityChanged { available } => {
                    tracing::info!(available, "tray");
                    None
                }
            })
            .collect()
    }

    /// Shows the latest readings, if they look different.
    pub fn update(
        &mut self,
        snapshot: &Snapshot,
        now: Timestamp,
        settings: &Settings,
        paused: bool,
    ) {
        let state = state(
            snapshot,
            now,
            settings,
            paused,
            self.features,
            &mut self.drawn,
        );
        if state != self.shown {
            match self.tray.set(&state) {
                Ok(()) => self.shown = state,
                Err(error) => tracing::warn!(%error, "tray update"),
            }
        }
    }
}

fn visible(layout: &Layout) -> impl Iterator<Item = &MetricItem> {
    layout
        .items
        .iter()
        .filter(|item| item.placement != Placement::Hidden)
}

/// The surroundings of a metric at `area`, which is at the top or bottom of its display.
fn anchor(area: Rect, monitors: &[Monitor]) -> Option<Anchor> {
    let monitor = monitors
        .iter()
        .find(|monitor| monitor.bounds.overlaps(area))?;
    let middle = monitor.bounds.y + monitor.bounds.height / 2;
    Some(Anchor {
        area,
        edge: if area.y < middle {
            Edge::Top
        } else {
            Edge::Bottom
        },
        work_area: monitor.work_area,
        scale: monitor.scale,
    })
}

fn state(
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
    paused: bool,
    features: TrayFeatures,
    icons: &mut Icons,
) -> TrayState {
    let value = |metric| match value_text(metric, snapshot, now, settings) {
        Reading::Available(text) => text,
        Reading::Unavailable(reason) => missing_text(reason.kind).to_owned(),
    };
    let rates = if paused {
        "Paused".to_owned()
    } else {
        format!("↓ {}  ↑ {}", value(Metric::Download), value(Metric::Upload))
    };
    let shown = |item: &MetricItem| {
        let value = if paused {
            "–".to_owned()
        } else {
            value(item.metric)
        };
        if item.label {
            format!("{} {value}", label(item.metric))
        } else {
            value
        }
    };
    let text = features.text.then(|| {
        if paused {
            "Paused".to_owned()
        } else {
            visible(&settings.layout)
                .map(shown)
                .collect::<Vec<_>>()
                .join("  ")
        }
    });
    let metrics = visible(&settings.layout)
        .filter(|_| features.metrics)
        .map(|item| TrayMetric {
            metric: item.metric,
            text: shown(item),
            spoken: format!(
                "{}: {}",
                accessible_name(item.metric),
                if paused {
                    "paused".to_owned()
                } else {
                    value(item.metric)
                }
            ),
        })
        .collect();
    let command = |command, label: &str| TrayMenuItem::Command {
        command,
        label: label.to_owned(),
    };
    TrayState {
        icons: icons.get(activity(snapshot, now, settings, paused)),
        template: true,
        text,
        metrics,
        tooltip: format!("SlothBar\n{rates}"),
        menu: vec![
            TrayMenuItem::Text(rates),
            TrayMenuItem::Separator,
            command(TrayCommand::Open, "Open SlothBar"),
            command(TrayCommand::Overlay(Metric::Download), "Network details"),
            command(TrayCommand::Settings, "Settings"),
            command(
                TrayCommand::TogglePause,
                if paused {
                    "Resume monitoring"
                } else {
                    "Pause monitoring"
                },
            ),
            TrayMenuItem::Separator,
            command(TrayCommand::Quit, "Quit SlothBar"),
        ],
    }
}

fn activity(snapshot: &Snapshot, now: Timestamp, settings: &Settings, paused: bool) -> Activity {
    if paused {
        return Activity::Paused;
    }
    let rate = match snapshot
        .network
        .fresh(now, settings.sampling.max_age(Topic::Network))
    {
        Reading::Available(network) => network.selected_rate().value().copied(),
        Reading::Unavailable(_) => None,
    };
    rate.map_or(Activity::Unknown, |rate| Activity::Rates {
        down: rate.received >= ACTIVE,
        up: rate.transmitted >= ACTIVE,
    })
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, ManualClock};

    use super::*;

    fn shown(settings: &Settings, paused: bool, features: TrayFeatures) -> TrayState {
        let now = ManualClock::new(0).now();
        let mut icons = Icons::default();
        state(
            &Snapshot::default(),
            now,
            settings,
            paused,
            features,
            &mut icons,
        )
    }

    #[test]
    fn the_layout_decides_what_the_desktop_shows() {
        let mut settings = Settings::default();
        let menu_bar = TrayFeatures {
            text: false,
            metrics: true,
        };
        let metrics = |settings: &Settings| -> Vec<Metric> {
            shown(settings, false, menu_bar)
                .metrics
                .iter()
                .map(|metric| metric.metric)
                .collect()
        };
        let all = metrics(&settings);
        settings.layout.items[0].placement = Placement::Hidden;
        assert_eq!(metrics(&settings), all[1..]);
        let plain = shown(&settings, false, TrayFeatures::default());
        assert_eq!((plain.text, plain.metrics), (None, Vec::new()));
    }

    #[test]
    fn a_metric_knows_its_display_and_edge() {
        let monitor = Monitor {
            id: "one".to_owned(),
            bounds: Rect::new(0, 0, 3000, 2000),
            work_area: Rect::new(0, 60, 3000, 1860),
            scale: 2.0,
            primary: true,
        };
        let find = |area| anchor(area, std::slice::from_ref(&monitor));
        let top = find(Rect::new(1000, 0, 100, 60)).expect("is on the display");
        assert_eq!((top.edge, top.scale), (Edge::Top, 2.0));
        let bottom = find(Rect::new(1000, 1920, 100, 80)).expect("is on the display");
        assert_eq!(bottom.edge, Edge::Bottom);
        assert_eq!(find(Rect::new(5000, 0, 100, 60)), None);
    }

    #[test]
    fn the_menu_always_leads_everywhere() {
        for paused in [false, true] {
            let menu = shown(&Settings::default(), paused, TrayFeatures::default()).menu;
            for wanted in [
                TrayCommand::Open,
                TrayCommand::Overlay(Metric::Download),
                TrayCommand::Settings,
                TrayCommand::Quit,
            ] {
                assert!(menu.iter().any(|item| matches!(
                    item,
                    TrayMenuItem::Command { command, .. } if *command == wanted
                )));
            }
        }
    }
}
