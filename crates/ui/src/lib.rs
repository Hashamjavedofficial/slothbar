//! Views.
//!
//! Views only read a [`View`] and return [`Action`]s, which the application carries out. They
//! never collect, query a database, write a file or block.

pub mod cells;
pub mod compact;
pub mod controls;
pub mod dashboard;
pub mod floating;
pub mod onboarding;
pub mod overlay;
pub mod records;
pub mod settings;
pub mod table;
pub mod timeline;
pub mod value;
pub mod window;

use std::collections::BTreeSet;
use std::time::Duration;

use jiff::tz::TimeZone;
use slothbar_analytics::calendar::Period;
use slothbar_analytics::view::UsageView;
use slothbar_core::activity::ActivityLog;
use slothbar_core::layout::{Metric, Placement};
use slothbar_core::sample::ProcessKey;
use slothbar_core::settings::Settings;
use slothbar_core::shortcut::ShortcutAction;
use slothbar_core::speed::SpeedTestStatus;
use slothbar_core::usage::{PlanScope, ReportFormat};
use slothbar_core::{Reading, Snapshot, Timestamp, Topic};
use slothbar_theme::Palette;

pub use timeline::Points;
pub use window::{MainWindow, Page};

/// Everything a view may read.
#[derive(Clone, Copy)]
pub struct View<'a> {
    /// The latest measurements.
    pub snapshot: &'a Snapshot,
    /// The current time.
    pub now: Timestamp,
    /// The user's settings.
    pub settings: &'a Settings,
    /// Colors of the current theme.
    pub palette: &'static Palette,
    /// Recorded values of a metric since a moment, from oldest to newest.
    pub history: &'a dyn Fn(Metric, Timestamp) -> Points,
    /// Changes when saved history has been loaded and `history` can go back further.
    pub history_version: u64,
    /// What was running at earlier moments.
    pub activity: &'a ActivityLog,
    /// The computer and the application itself.
    pub host: &'a Host,
    /// Answers from saved history to what the window asked.
    pub records: &'a records::Answers,
    /// The running speed test and the latest result.
    pub speed_test: &'a SpeedTestStatus,
    /// Saved usage and data plans. `None` if nothing can be saved.
    pub usage: Option<&'a UsageView>,
}

impl View<'_> {
    /// The right edge of every graph: the time of the latest measurement. Graphs therefore move
    /// one step per sample and stand still in between.
    #[must_use]
    pub fn edge(&self) -> Timestamp {
        let slots = &self.snapshot.slots;
        [
            slots.cpu.attempted_at,
            slots.memory.attempted_at,
            slots.network.attempted_at,
            slots.gpu.attempted_at,
            slots.disk_activity.attempted_at,
        ]
        .into_iter()
        .flatten()
        .max_by_key(|at| at.monotonic)
        .unwrap_or(self.now)
    }

    /// The usual time between two measurements of `topic`, at the slower of the power sources.
    #[must_use]
    pub fn interval(&self, topic: Topic) -> Duration {
        let sampling = &self.settings.sampling;
        sampling
            .interval(topic, false)
            .max(sampling.interval(topic, true))
    }

    /// Whether anything can measure `metric` in this build.
    #[must_use]
    pub fn measures(&self, metric: Metric) -> bool {
        value::topic(metric).is_none_or(|topic| self.host.topics.contains(&topic))
    }
}

/// What the views need to know about the computer and the application.
#[derive(Clone, Debug)]
pub struct Host {
    /// The application's version.
    pub version: String,
    /// The time zone for displayed times.
    pub time_zone: TimeZone,
    /// Topics that have a collector.
    pub topics: BTreeSet<Topic>,
    /// Positions that do not work here, with the reason in words a user can read.
    pub unavailable_placements: Vec<(Placement, String)>,
    /// Identity and name of each display that is not the primary one.
    pub secondary_monitors: Vec<(String, String)>,
    /// Whether the application starts at sign-in, or why that cannot be set here.
    pub autostart: Reading<bool>,
    /// The shortcuts that do not work now with the reason, or why none can be set here.
    pub shortcuts: Result<Vec<(ShortcutAction, String)>, String>,
    /// Whether the application inspector can be opened.
    pub inspector: bool,
    /// Whether monitoring is paused.
    pub paused: bool,
    /// Where settings and history are kept.
    pub data_folder: Option<String>,
    /// Things that went wrong and that the user should know.
    pub notices: Vec<Notice>,
}

impl Host {
    /// Why metrics cannot be placed at `placement`, or `None` if they can.
    #[must_use]
    pub fn placement_problem(&self, placement: Placement) -> Option<&str> {
        self.unavailable_placements
            .iter()
            .find(|(unavailable, _)| *unavailable == placement)
            .map(|(_, reason)| reason.as_str())
    }

    /// Where a metric without its own place goes on the taskbar, if there is one with free space.
    #[must_use]
    pub fn taskbar_place(&self) -> Option<Placement> {
        [
            Placement::RightOfApps,
            Placement::NearNotifications,
            Placement::LeftOfApps,
            Placement::FarLeft,
        ]
        .into_iter()
        .find(|placement| self.placement_problem(*placement).is_none())
    }

    /// Where a metric appears in practice. A metric whose position does not exist now moves to
    /// another place on the taskbar or to the floating widget, so it is never lost.
    #[must_use]
    pub fn effective(&self, placement: Placement) -> Placement {
        if self.placement_problem(placement).is_none() {
            return placement;
        }
        match placement {
            Placement::SecondaryMonitor => Placement::Floating,
            _ => self.taskbar_place().unwrap_or(Placement::Floating),
        }
    }
}

/// A message at the top of the window that stays until it is dealt with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// The message.
    pub text: String,
    /// Whether it says that something worked, and not that something is wrong.
    pub done: bool,
    /// The label of a button that helps, and what it does.
    pub remedy: Option<(String, Box<Action>)>,
}

/// Something the user asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Use and save these settings.
    Change(Box<Settings>),
    /// Open the overlay of a metric.
    OpenOverlay(Metric),
    /// Open the inspector on the application that contains this process.
    Inspect(ProcessKey),
    /// Pause or resume all measurements.
    SetPaused(bool),
    /// Start at sign-in, or stop doing so.
    SetAutostart(bool),
    /// Delete a part of the saved history. The user has seen how much and confirmed.
    Delete(records::Forget),
    /// Test the speed of the internet connection now.
    StartSpeedTest,
    /// End the running speed test without a result.
    StopSpeedTest,
    /// Close the window although something in it was not saved. The user agreed to that.
    CloseAnyway,
    /// Ask for a folder and save a report there.
    ExportReport {
        /// The heading of the report.
        title: String,
        /// Which adapters count.
        scope: PlanScope,
        /// The time it covers.
        period: Period,
        /// The kind of file.
        format: ReportFormat,
    },
    /// Ask for the folder of scheduled reports.
    ChooseReportFolder,
    /// Copy the history now.
    BackUp,
    /// Replace the history with the last backup. The user has confirmed.
    RestoreBackup,
    /// Ask where to save the settings, and save them without anything specific to this computer.
    ExportSettings,
    /// Ask for a settings file and show what it contains before using it.
    ChooseImport,
    /// Keep a copy of the unreadable settings file and write a new one.
    ReplaceSettingsFile,
    /// Resize the window for the compact dashboard, or back.
    SetCompact {
        /// Whether to show the compact dashboard.
        compact: bool,
        /// Whether it stays above other windows.
        on_top: bool,
    },
    /// Remove the notice at this position.
    DismissNotice(usize),
    /// Close the application.
    Quit,
}

#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
