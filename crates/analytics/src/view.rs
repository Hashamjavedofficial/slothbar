//! Ready-made results for the interface. Views show these and never query.

use std::time::Duration;

use serde::Serialize;
use slothbar_core::activity::ActivitySample;
use slothbar_core::sample::Outage;

use crate::calendar::Period;
use crate::quota::PlanStatus;
use crate::usage::RangeUsage;

/// Usage at a glance, renewed about once a minute.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct UsageView {
    /// When it was made, in UTC milliseconds. Zero until the first one is ready.
    pub updated_at: i64,
    /// The time zone in which days start.
    pub time_zone: String,
    /// Traffic of the physical adapters today, this week, this month and this year.
    pub periods: Vec<PeriodUsage>,
    /// The user's data plans, in their order.
    pub plans: Vec<PlanStatus>,
    /// Disk space and backups.
    pub storage: StorageView,
    /// What needs the user's attention, in words they can read.
    pub problems: Vec<String>,
}

/// Usage in one calendar period.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PeriodUsage {
    /// Which period it is.
    pub kind: PeriodKind,
    /// Its dates.
    pub period: Period,
    /// What was used so far.
    pub usage: RangeUsage,
}

/// The calendar periods in a [`UsageView`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the names say it all")]
pub enum PeriodKind {
    Today,
    ThisWeek,
    ThisMonth,
    ThisYear,
}

/// The state of stored history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StorageView {
    /// Size of the database in bytes.
    pub database: u64,
    /// Size of backups and other copies in bytes.
    pub copies: u64,
    /// When the last backup was made, in UTC milliseconds.
    pub backed_up_at: Option<i64>,
}

/// What programs read from and wrote to disks in a range.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct DiskUse {
    /// Each program, the busiest first.
    pub programs: Vec<ProgramUse>,
    /// How much of the range was recorded.
    pub recorded: Duration,
}

/// What one program read and wrote.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProgramUse {
    /// The name of its executable.
    pub name: String,
    /// Bytes read.
    pub read: u64,
    /// Bytes written.
    pub written: u64,
}

/// How reliable the internet connection was.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ConnectionHistory {
    /// How long the connection was checked. Nothing is known about the rest of the time.
    pub checked: Duration,
    /// How long it was confirmed to be down.
    pub down: Duration,
    /// The outages, oldest first.
    pub outages: Vec<Outage>,
}

impl ConnectionHistory {
    /// Share of the checked time without a confirmed outage, from 0 to 100. `None` if the
    /// connection was not checked.
    #[must_use]
    pub fn uptime_percent(&self) -> Option<f64> {
        (!self.checked.is_zero()).then(|| {
            let down = self.down.min(self.checked).as_secs_f64();
            (1.0 - down / self.checked.as_secs_f64()) * 100.0
        })
    }
}

/// What ran at a past moment.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PastActivity {
    /// The busiest applications, averaged over that minute.
    Recorded(ActivitySample),
    /// Nothing is known, and why. Never show the applications that run now instead.
    Unknown(NoActivity),
}

/// Why it is unknown what ran at a past moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoActivity {
    /// The computer was asleep or off.
    ComputerOff,
    /// Application history was turned off. Offer to turn it on.
    TurnedOff,
    /// `SlothBar` was not running, or was paused.
    NotRunning,
    /// It is older than application history is kept.
    Expired,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uptime_is_unknown_without_checks() {
        let history = |checked, down| ConnectionHistory {
            checked: Duration::from_secs(checked),
            down: Duration::from_secs(down),
            outages: Vec::new(),
        };
        assert_eq!(history(0, 0).uptime_percent(), None);
        assert_eq!(history(400, 1).uptime_percent(), Some(99.75));
        assert_eq!(history(10, 20).uptime_percent(), Some(0.0));
    }
}
