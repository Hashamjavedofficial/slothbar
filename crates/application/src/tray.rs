//! What the tray icon shows and offers.

use slothbar_core::layout::Metric;
use slothbar_core::settings::Settings;
use slothbar_core::{Reading, Snapshot, Timestamp, Topic};
use slothbar_platform::ShellError;
use slothbar_platform::geometry::{Edge, Rect};
use slothbar_platform::surface::{self, ShellTheme};
use slothbar_platform::tray::{
    self, Tray, TrayCommand, TrayEvent, TrayImage, TrayMenuItem, TrayState, Wake,
};
use slothbar_widgets::{missing_text, value_text};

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
    /// Show one metric's overlay, beside the metric if it was clicked on the strip.
    Overlay(Metric, Option<Anchor>),
    /// Pause or resume measuring.
    TogglePause,
    /// Exit.
    Quit,
}

/// The tray icon and what it currently shows.
pub struct TrayIcon {
    tray: Box<dyn Tray>,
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
            &mut drawn,
        );
        Ok(Self {
            tray: tray::create(&shown, wake)?,
            shown,
            drawn,
        })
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
        let state = state(snapshot, now, settings, paused, &mut self.drawn);
        if state != self.shown {
            match self.tray.set(&state) {
                Ok(()) => self.shown = state,
                Err(error) => tracing::warn!(%error, "tray update"),
            }
        }
    }
}

fn state(
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
    paused: bool,
    icons: &mut Icons,
) -> TrayState {
    let rate = |metric| match value_text(metric, snapshot, now, settings) {
        Reading::Available(text) => text,
        Reading::Unavailable(reason) => missing_text(reason.kind).to_owned(),
    };
    let rates = if paused {
        "Paused".to_owned()
    } else {
        format!("↓ {}  ↑ {}", rate(Metric::Download), rate(Metric::Upload))
    };
    let command = |command, label: &str| TrayMenuItem::Command {
        command,
        label: label.to_owned(),
    };
    TrayState {
        icons: icons.get(activity(snapshot, now, settings, paused)),
        template: true,
        text: Some(rates.clone()),
        tooltip: format!("SlothBar\n{rates}"),
        // Settings and the metric overlays get their lines together with their screens.
        menu: vec![
            TrayMenuItem::Text(rates),
            TrayMenuItem::Separator,
            command(TrayCommand::Open, "Open SlothBar"),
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
