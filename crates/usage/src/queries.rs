use std::time::Duration;

use slothbar_analytics::TimeRange;
use slothbar_analytics::calendar::{Calendar, Period};
use slothbar_analytics::quota::PlanStatus;
use slothbar_analytics::report::{Report, ReportPart, SourceUsage};
use slothbar_analytics::usage::{Coverage, RangeUsage, Usage, union_length};
use slothbar_analytics::view::{
    ConnectionHistory, DiskUse, NoActivity, PastActivity, PeriodKind, PeriodUsage, ProgramUse,
};
use slothbar_core::SourceId;
use slothbar_core::sample::InterfaceKind;
use slothbar_core::usage::{Cycle, DataPlan, PlanScope, Retention};
use slothbar_storage::{History, SpanKind, StorageError, TrafficTotal};

/// Answers questions about one history database.
pub struct UsageQueries {
    history: History,
    calendar: Calendar,
}

impl UsageQueries {
    /// Creates queries over `history`, which can be a read-only connection.
    #[must_use]
    pub const fn new(history: History, calendar: Calendar) -> Self {
        Self { history, calendar }
    }

    /// The database.
    #[must_use]
    pub const fn history(&self) -> &History {
        &self.history
    }

    /// The calendar that decides where days start.
    #[must_use]
    pub const fn calendar(&self) -> &Calendar {
        &self.calendar
    }

    /// Changes the calendar.
    pub fn set_calendar(&mut self, calendar: Calendar) {
        self.calendar = calendar;
    }

    /// The adapters that `scope` stands for.
    ///
    /// Automatic scope follows the headline rate: physical adapters, or adapters of unknown kind
    /// if no physical one was ever recorded, or else VPNs.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn sources(&self, scope: &PlanScope) -> Result<Vec<SourceId>, StorageError> {
        if let PlanScope::Only(sources) = scope {
            return Ok(sources.clone());
        }
        let known = self.history.sources()?;
        let choices: [fn(InterfaceKind) -> bool; 3] = [
            InterfaceKind::is_physical,
            |kind| kind == InterfaceKind::Unknown,
            |kind| kind == InterfaceKind::Vpn,
        ];
        Ok(choices
            .iter()
            .map(|accept| -> Vec<SourceId> {
                known
                    .iter()
                    .filter(|source| accept(source.kind))
                    .map(|source| source.id.clone())
                    .collect()
            })
            .find(|sources| !sources.is_empty())
            .unwrap_or_default())
    }

    fn usage_by_source(
        &self,
        sources: &[SourceId],
        range: TimeRange,
    ) -> Result<Vec<SourceUsage>, StorageError> {
        let totals = self.history.traffic_totals(range.start(), range.end())?;
        Ok(totals
            .into_iter()
            .filter(|total| sources.contains(&total.source))
            .map(|total| SourceUsage {
                usage: usage(&total),
                source: total.source,
                name: total.name,
            })
            .collect())
    }

    /// How much of `range` was measured by `now`.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn coverage(&self, range: TimeRange, now: i64) -> Result<Coverage, StorageError> {
        let spans = |kind| -> Result<Vec<TimeRange>, StorageError> {
            Ok(self
                .history
                .spans(kind, range.start(), range.end())?
                .iter()
                .filter_map(|span| TimeRange::new(span.start, span.end))
                .collect())
        };
        Ok(Coverage::new(
            range,
            now,
            &spans(SpanKind::Traffic)?,
            &spans(SpanKind::Off)?,
        ))
    }

    /// Outages of the internet connection during `range`, and how long it was checked. Time after
    /// an outage whose end was not seen counts as unknown, and not as down.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn connection(&self, range: TimeRange) -> Result<ConnectionHistory, StorageError> {
        let ranges = |ranges: Vec<(i64, i64)>| -> Duration {
            let ranges: Vec<_> = ranges
                .into_iter()
                .filter_map(|(start, end)| TimeRange::new(start, end))
                .collect();
            let length = union_length(range, &ranges);
            Duration::from_millis(u64::try_from(length).unwrap_or(0))
        };
        let spans = self
            .history
            .spans(SpanKind::Quality, range.start(), range.end())?;
        let outages = self.history.outages(range.start(), range.end())?;
        Ok(ConnectionHistory {
            checked: ranges(spans.iter().map(|span| (span.start, span.end)).collect()),
            down: ranges(
                outages
                    .iter()
                    .map(|outage| (outage.started_at, outage.until))
                    .collect(),
            ),
            outages,
        })
    }

    /// What each program read from and wrote to disks during `range`.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn disk_use(&self, range: TimeRange) -> Result<DiskUse, StorageError> {
        let (start, end) = (range.start(), range.end());
        let spans: Vec<_> = self
            .history
            .spans(SpanKind::Programs, start, end)?
            .iter()
            .filter_map(|span| TimeRange::new(span.start, span.end))
            .collect();
        let recorded = union_length(range, &spans);
        Ok(DiskUse {
            programs: self
                .history
                .program_disk_use(start, end)?
                .into_iter()
                .map(|program| ProgramUse {
                    name: program.name,
                    read: program.read,
                    written: program.written,
                })
                .collect(),
            recorded: Duration::from_millis(u64::try_from(recorded).unwrap_or(0)),
        })
    }

    /// Usage of `scope` during `range`. Use two of these for a comparison.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn range_usage(
        &self,
        scope: &PlanScope,
        range: TimeRange,
        now: i64,
    ) -> Result<RangeUsage, StorageError> {
        let sources = self.usage_by_source(&self.sources(scope)?, range)?;
        Ok(RangeUsage {
            range,
            usage: sources.iter().map(|source| source.usage).sum(),
            coverage: self.coverage(range, now)?,
        })
    }

    /// Usage today, this week, this month and this year.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn periods(&self, now: i64) -> Result<Vec<PeriodUsage>, StorageError> {
        [
            (PeriodKind::Today, Cycle::Day),
            (PeriodKind::ThisWeek, Cycle::Week),
            (PeriodKind::ThisMonth, Cycle::Month { day: 1 }),
            (PeriodKind::ThisYear, Cycle::Year),
        ]
        .into_iter()
        .map(|(kind, cycle)| {
            let period = self.calendar.period(&cycle, now);
            Ok(PeriodUsage {
                kind,
                usage: self.range_usage(&PlanScope::Automatic, period.range, now)?,
                period,
            })
        })
        .collect()
    }

    /// The state of `plan` in its period that contains `now`.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn plan_status(&self, plan: &DataPlan, now: i64) -> Result<PlanStatus, StorageError> {
        let period = self.calendar.period(&plan.cycle, now);
        let used = self.range_usage(&plan.scope, period.range, now)?;
        Ok(PlanStatus::new(
            plan,
            &self.calendar,
            period,
            used.usage,
            used.coverage,
            now,
        ))
    }

    /// The last `count` periods of `cycle`, newest first, starting with the current one.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn past_periods(
        &self,
        scope: &PlanScope,
        cycle: &Cycle,
        count: usize,
        now: i64,
    ) -> Result<Vec<(Period, RangeUsage)>, StorageError> {
        let mut period = self.calendar.period(cycle, now);
        let mut periods = Vec::with_capacity(count);
        for _ in 0..count {
            periods.push((period, self.range_usage(scope, period.range, now)?));
            period = self.calendar.previous(cycle, &period);
        }
        Ok(periods)
    }

    /// A report on `period`, broken down by day. Days that have not begun are left out.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn report(
        &self,
        title: &str,
        scope: &PlanScope,
        period: Period,
        now: i64,
    ) -> Result<Report, StorageError> {
        let sources = self.sources(scope)?;
        let mut parts = Vec::new();
        for day in self.calendar.split(&period, &Cycle::Day) {
            if day.range.start() > now {
                break;
            }
            parts.push(ReportPart {
                period: day,
                coverage: self.coverage(day.range, now)?,
                sources: self.usage_by_source(&sources, day.range)?,
            });
        }
        Ok(Report {
            title: title.to_owned(),
            generated_at: now,
            coverage: self.coverage(period.range, now)?,
            period,
            parts,
            calendar: self.calendar.clone(),
        })
    }

    /// What ran at `at`, or why that is unknown.
    ///
    /// # Errors
    ///
    /// Returns an error when a query fails.
    pub fn past_activity(
        &self,
        at: i64,
        now: i64,
        retention: Retention,
    ) -> Result<PastActivity, StorageError> {
        if let Some(sample) = self.history.activity_at(at)? {
            return Ok(PastActivity::Recorded(sample));
        }
        let during = |kind| -> Result<bool, StorageError> {
            Ok(!self
                .history
                .spans(kind, at, at.saturating_add(1))?
                .is_empty())
        };
        let kept = i64::from(retention.limited().application_days) * 86_400_000;
        Ok(PastActivity::Unknown(if during(SpanKind::Off)? {
            NoActivity::ComputerOff
        } else if at < now.saturating_sub(kept) {
            NoActivity::Expired
        } else if during(SpanKind::Traffic)? {
            NoActivity::TurnedOff
        } else {
            NoActivity::NotRunning
        }))
    }
}

fn usage(total: &TrafficTotal) -> Usage {
    let measured = !total.observed.is_zero();
    Usage {
        received: total.received,
        transmitted: total.transmitted,
        observed: total.observed,
        peak_received: measured.then_some(total.peak_received),
        peak_transmitted: measured.then_some(total.peak_transmitted),
        uncertain: total.uncertain,
    }
}
