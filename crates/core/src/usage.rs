//! Settings for recorded history, data plans and scheduled reports.

use std::path::PathBuf;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::source::SourceId;

/// How usage is recorded, counted against data plans and reported.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageSettings {
    /// The IANA time zone that decides where a day starts, such as `Asia/Tashkent`. The system's
    /// zone if not set.
    pub time_zone: Option<String>,
    /// The first day of a week.
    pub week_start: Weekday,
    /// Whether to save processor, memory and graphics use every minute, for charts longer than an
    /// hour, and record disk health for daily history and alerts. This keeps them measured while no view shows them.
    pub record_metrics: bool,
    /// Whether to add up what each program reads from and writes to disks. This saves the names of
    /// programs and keeps processes measured while no view shows them, so it is off until the user
    /// turns it on.
    pub record_disk_use: bool,
    /// How long history is kept.
    pub retention: Retention,
    /// Reports written on a schedule.
    pub reports: ReportSchedule,
    /// Data plans to track. Each one is independent.
    pub plans: Vec<DataPlan>,
}

impl Default for UsageSettings {
    fn default() -> Self {
        Self {
            time_zone: None,
            week_start: Weekday::Monday,
            record_metrics: true,
            record_disk_use: false,
            retention: Retention::default(),
            reports: ReportSchedule::default(),
            plans: Vec::new(),
        }
    }
}

impl UsageSettings {
    /// What the user should correct, in words they can read. Invalid parts are ignored or
    /// limited, and never stop recording.
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for (index, plan) in self.plans.iter().enumerate() {
            let name = &plan.name;
            if plan.id.is_empty() || self.plans[..index].iter().any(|other| other.id == plan.id) {
                problems.push(format!("The plan \"{name}\" needs its own ID."));
            }
            match plan.cycle {
                Cycle::Month { day } if !(1..=31).contains(&day) => {
                    problems.push(format!("The plan \"{name}\" must renew on day 1 to 31."));
                }
                Cycle::Days { count: 0, .. } => {
                    problems.push(format!("The plan \"{name}\" must last at least one day."));
                }
                _ => {}
            }
            let limits = [
                plan.limits.download,
                plan.limits.upload,
                plan.limits.combined,
            ];
            if limits.contains(&Some(0)) {
                problems.push(format!(
                    "A limit of the plan \"{name}\" is zero, so it is ignored. Remove it for \
                     unlimited data."
                ));
            }
            if plan.alert_at.contains(&0) {
                problems.push(format!("The plan \"{name}\" has an alert at 0%."));
            }
        }
        if self.retention != self.retention.limited() {
            problems.push(
                "Hourly history must be kept at least as long as minutes, and daily history at \
                 least as long as hours."
                    .to_owned(),
            );
        }
        problems
    }
}

/// A day of the week.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the names say it all")]
pub enum Weekday {
    #[default]
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

/// A repeating period in the user's time zone. It starts at the first moment of a local day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "every")]
pub enum Cycle {
    /// Each day.
    Day,
    /// Each week, from [`UsageSettings::week_start`].
    Week,
    /// Each month.
    Month {
        /// The day it renews, from 1 to 31. A shorter month renews on its last day, and the next
        /// month returns to the chosen day.
        day: u8,
    },
    /// Each calendar year.
    Year,
    /// A fixed number of days, as many prepaid plans use.
    Days {
        /// Length in days.
        count: u16,
        /// Any day on which a period starts.
        from: Date,
    },
}

/// A data plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataPlan {
    /// A stable ID. Renaming a plan must not change it, because delivered alerts refer to it.
    pub id: String,
    /// The name shown to the user.
    pub name: String,
    /// When it renews.
    pub cycle: Cycle,
    /// Which adapters use it.
    #[serde(default)]
    pub scope: PlanScope,
    /// How much data it includes.
    #[serde(default)]
    pub limits: DataLimits,
    /// Percentages of each limit that alert the user.
    #[serde(default = "default_alerts")]
    pub alert_at: Vec<u16>,
}

fn default_alerts() -> Vec<u16> {
    vec![50, 75, 90, 100]
}

impl DataPlan {
    /// A plan for all physical adapters that renews on the first of each month and has no limit.
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            cycle: Cycle::Month { day: 1 },
            scope: PlanScope::default(),
            limits: DataLimits::default(),
            alert_at: default_alerts(),
        }
    }
}

/// Which adapters count towards a plan.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "mode", content = "ids")]
pub enum PlanScope {
    /// Every physical adapter. VPN and virtual adapters are left out, because a physical adapter
    /// carries the same bytes.
    #[default]
    Automatic,
    /// Exactly these adapters.
    Only(Vec<SourceId>),
}

/// Limits in bytes. Each applies on its own, and a missing one is unlimited.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DataLimits {
    /// Download limit.
    pub download: Option<u64>,
    /// Upload limit.
    pub upload: Option<u64>,
    /// Limit for both together.
    pub combined: Option<u64>,
}

/// How many days of each level of detail are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Retention {
    /// Per-minute history. The default covers the longest month, so a current monthly total is
    /// exact in every time zone.
    pub minute_days: u32,
    /// Per-hour history.
    pub hour_days: u32,
    /// Per-day history.
    pub day_days: u32,
    /// Per-application history, if it is turned on.
    pub application_days: u32,
    /// Disk use per program, if it is turned on.
    pub program_days: u32,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            minute_days: 35,
            hour_days: 730,
            day_days: 3650,
            application_days: 7,
            program_days: 365,
        }
    }
}

impl Retention {
    /// The values in effect: at least two days of minutes, and each level at least as long as
    /// the finer one. At most a century.
    #[must_use]
    pub fn limited(self) -> Self {
        const LONGEST: u32 = 36_500;
        let minute_days = self.minute_days.clamp(2, LONGEST);
        let hour_days = self.hour_days.clamp(minute_days, LONGEST);
        Self {
            minute_days,
            hour_days,
            day_days: self.day_days.clamp(hour_days, LONGEST),
            application_days: self.application_days.clamp(1, LONGEST),
            program_days: self.program_days.clamp(1, LONGEST),
        }
    }
}

/// Reports written to a local folder after each period ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReportSchedule {
    /// Whether to write them.
    pub enabled: bool,
    /// File formats.
    pub formats: Vec<ReportFormat>,
    /// The folder. A `reports` folder next to the history if not set.
    pub folder: Option<PathBuf>,
    /// The period each report covers.
    pub cycle: Cycle,
}

impl Default for ReportSchedule {
    fn default() -> Self {
        Self {
            enabled: false,
            formats: vec![ReportFormat::Pdf],
            folder: None,
            cycle: Cycle::Month { day: 1 },
        }
    }
}

/// A report file format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportFormat {
    /// Comma-separated values, for spreadsheets.
    Csv,
    /// JSON, for other programs.
    Json,
    /// PDF, for reading and printing.
    Pdf,
}

impl ReportFormat {
    /// The file name extension.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
            Self::Pdf => "pdf",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn a_plan_can_be_written_by_hand() {
        let settings: Settings = toml::from_str(
            r#"
            [usage]
            week_start = "sunday"
            [[usage.plans]]
            id = "home"
            name = "Home"
            cycle = { every = "days", count = 28, from = "2027-01-15" }
            limits = { combined = 200_000_000_000 }
            "#,
        )
        .expect("parses");
        let plan = &settings.usage.plans[0];
        assert_eq!(plan.alert_at, [50, 75, 90, 100]);
        assert_eq!(plan.scope, PlanScope::Automatic);
        assert!(settings.usage.problems().is_empty());
        let text = toml::to_string_pretty(&settings).expect("serializes");
        assert_eq!(toml::from_str::<Settings>(&text).expect("parses"), settings);
    }

    #[test]
    fn mistakes_are_explained() {
        let mut plan = DataPlan::new("a", "Home");
        plan.cycle = Cycle::Month { day: 32 };
        plan.limits.upload = Some(0);
        let settings = UsageSettings {
            plans: vec![plan.clone(), plan],
            retention: Retention {
                minute_days: 100,
                hour_days: 10,
                ..Retention::default()
            },
            ..UsageSettings::default()
        };
        // Two per plan, one for the repeated ID and one for retention.
        assert_eq!(settings.problems().len(), 6);
    }
}
