//! Saved history and usage totals for the overlays and the timeline.

use std::collections::HashMap;
use std::time::Duration;

use slothbar_analytics::usage::{Coverage, Usage};
use slothbar_analytics::view::{DiskUse, PeriodKind, ProgramUse, UsageView};
use slothbar_core::layout::Metric;
use slothbar_core::reading::{Reading, Unavailable, UnavailableKind};
use slothbar_core::{Snapshot, Timestamp};
use slothbar_storage::MetricKey;
use slothbar_ui::overlay::{DataUsage, Series};
use slothbar_usage::{Answer, UsageService};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// The engine remembers more than this in memory, so what is loaded overlaps with it.
const RELOAD_AFTER: Duration = Duration::from_secs(10 * 60);
/// Seconds between the points that a saved minute becomes. Graphs of an hour need one per step.
const SPARSE: i64 = 15;
/// Shorter graphs connect only points that are about a second apart.
const DENSE: i64 = 1;
/// How long before now the points are dense.
const DENSE_TIME: i64 = 16 * MINUTE;

/// Seconds between points that suit every graph of up to an hour that ends `now`.
pub fn step_before(now: Timestamp) -> impl Fn(i64) -> i64 {
    let dense_from = now.unix_millis - DENSE_TIME;
    move |start| if start >= dense_from { DENSE } else { SPARSE }
}

/// Averages per minute: the start in UTC milliseconds, and the value.
type Minutes = Vec<(i64, f64)>;

/// The saved history of the last two days, loaded in the background while something shows it. The
/// second day is there to compare with.
#[derive(Default)]
pub struct Recorded {
    minutes: HashMap<Series, Minutes>,
    loading: Option<Answer<Vec<(Series, Minutes)>>>,
    asked_at: Option<Timestamp>,
    version: u64,
}

impl Recorded {
    /// Takes what has loaded, and loads again when it is old.
    pub fn update(&mut self, usage: &UsageService, snapshot: &Snapshot, now: Timestamp) {
        if let Some(answer) = &mut self.loading
            && let Some(result) = answer.get()
        {
            match result {
                Ok(minutes) => {
                    self.minutes = minutes.iter().cloned().collect();
                    self.version += 1;
                }
                Err(error) => tracing::warn!(%error, "saved history is missing from graphs"),
            }
            self.loading = None;
        }
        let recent = self
            .asked_at
            .is_some_and(|asked| now.elapsed_since(asked) < RELOAD_AFTER);
        if recent || self.loading.is_some() {
            return;
        }
        self.asked_at = Some(now);
        let metrics = [
            Metric::Cpu,
            Metric::Memory,
            Metric::Gpu,
            Metric::Download,
            Metric::Upload,
            Metric::Disk,
            Metric::Temperature,
        ];
        let devices = snapshot
            .gpu
            .last_good
            .iter()
            .flat_map(|(_, gpu)| &gpu.devices);
        let series: Vec<Series> = metrics
            .map(Series::Metric)
            .into_iter()
            .chain(devices.map(|device| Series::Gpu(device.id.clone())))
            .collect();
        self.loading = Some(usage.query(move |queries, now| {
            series
                .into_iter()
                .map(|series| {
                    let key = match &series {
                        Series::Metric(metric) => MetricKey::Metric(*metric),
                        Series::Gpu(device) => MetricKey::Gpu(device.clone()),
                    };
                    let points = queries.history().metric_series(
                        key,
                        now - 2 * DAY - MINUTE,
                        now + MINUTE,
                        MINUTE,
                    )?;
                    let minutes = points.iter().map(|point| (point.start, point.average));
                    Ok((series, minutes.collect()))
                })
                .collect()
        }));
    }

    /// Counts how often history was loaded.
    pub const fn version(&self) -> u64 {
        self.version
    }

    /// Puts the saved history from before the first point of `live` in front of it, from
    /// `since` on. `step` says how many seconds apart the points of the minute that starts at a
    /// moment are. Both moments are in UTC milliseconds.
    pub fn before(
        &self,
        series: &Series,
        live: Vec<(Timestamp, f64)>,
        now: Timestamp,
        since: i64,
        step: impl Fn(i64) -> i64,
    ) -> Vec<(Timestamp, f64)> {
        let Some(minutes) = self.minutes.get(series) else {
            return live;
        };
        // Measured from the first live point, so that sleep since then cannot make them overlap.
        let first = live.first().map_or(now, |(at, _)| *at);
        let skipped = minutes.partition_point(|(start, _)| start + MINUTE < since);
        let mut points: Vec<_> = minutes[skipped..]
            .iter()
            .flat_map(|(start, value)| {
                let step = step(*start);
                (1..=60 / step).map(move |index| (start + index * step * 1000, *value))
            })
            .filter_map(|(at, value)| {
                let before = u64::try_from(first.unix_millis - at).ok()?;
                let monotonic = first.monotonic.checked_sub(Duration::from_millis(before))?;
                let at = Timestamp {
                    unix_millis: at,
                    monotonic,
                };
                (before > 0).then_some((at, value))
            })
            .collect();
        points.extend(live);
        points
    }
}

/// Today's traffic and the first data plan, or this month without one.
pub fn data_usage(view: Option<&UsageView>) -> DataUsage {
    fn missing<T>(kind: UnavailableKind, detail: &'static str) -> Reading<T> {
        Unavailable::new(kind).with_detail(detail).into()
    }
    // Traffic is saved once a minute. Until the first time in a period, nobody knows the total, and
    // zero would claim that nothing was used.
    let known = |usage: Usage, coverage: Coverage| {
        !coverage.measured.is_zero() || usage.received > 0 || usage.transmitted > 0
    };
    let total = |usage: Usage| usage.received.saturating_add(usage.transmitted);
    let Some(view) = view else {
        let detail = "Usage is not being saved";
        return DataUsage {
            today: missing(UnavailableKind::Error, detail),
            period: missing(UnavailableKind::Error, detail),
            period_name: String::new(),
            quota_left: missing(UnavailableKind::Error, detail),
            disk_today: Reading::pending(),
        };
    };
    let find = |kind| view.periods.iter().find(|period| period.kind == kind);
    let saved = |kind| {
        find(kind)
            .map(|period| period.usage)
            .filter(|range| known(range.usage, range.coverage))
            .map(|range| range.usage)
    };
    let today = saved(PeriodKind::Today).map_or_else(Reading::pending, |usage| {
        Reading::Available((usage.received, usage.transmitted))
    });
    if let Some(plan) = view.plans.first() {
        let known = known(plan.used, plan.coverage);
        // With several limits, the one that is closest to its end matters.
        let closest = plan
            .limits
            .iter()
            .filter(|limit| limit.limit.is_some())
            .max_by(|a, b| {
                a.percent()
                    .unwrap_or(0.0)
                    .total_cmp(&b.percent().unwrap_or(0.0))
            });
        return DataUsage {
            today,
            period: if known {
                Reading::Available(total(plan.used))
            } else {
                Reading::pending()
            },
            period_name: plan.name.clone(),
            quota_left: closest.and_then(|limit| limit.remaining()).map_or_else(
                || missing(UnavailableKind::Disabled, "The data plan has no limit"),
                |left| {
                    if known {
                        Reading::Available(left)
                    } else {
                        Reading::pending()
                    }
                },
            ),
            disk_today: Reading::pending(),
        };
    }
    DataUsage {
        today,
        period: saved(PeriodKind::ThisMonth)
            .map_or_else(Reading::pending, |usage| Reading::Available(total(usage))),
        period_name: find(PeriodKind::ThisMonth).map_or_else(String::new, |month| {
            month.period.first_day.strftime("%B").to_string()
        }),
        quota_left: missing(UnavailableKind::Disabled, "No data plan is set up"),
        disk_today: Reading::pending(),
    }
}

/// What all programs together read and wrote today, from the saved history.
pub fn disk_today(saved: Option<Result<&DiskUse, &str>>) -> Reading<(u64, u64)> {
    match saved {
        Some(Ok(saved)) if !saved.recorded.is_zero() || !saved.programs.is_empty() => {
            let sum = |bytes: fn(&ProgramUse) -> u64| {
                let programs = saved.programs.iter();
                programs.map(bytes).fold(0, u64::saturating_add)
            };
            Reading::Available((sum(|program| program.read), sum(|program| program.written)))
        }
        Some(Err(error)) => Unavailable::new(UnavailableKind::Error)
            .with_detail(error.to_owned())
            .into(),
        // Nothing has been saved yet, and zero would claim that nothing was used.
        _ => Reading::pending(),
    }
}

#[cfg(test)]
mod tests {
    use jiff::tz::TimeZone;
    use slothbar_analytics::calendar::Calendar;
    use slothbar_analytics::quota::PlanStatus;
    use slothbar_analytics::usage::RangeUsage;
    use slothbar_analytics::view::PeriodUsage;
    use slothbar_core::usage::{Cycle, DataLimits, DataPlan, PlanScope, Weekday};

    use super::*;

    fn at(seconds: u64) -> Timestamp {
        Timestamp {
            unix_millis: 1_000_000_000_000 + i64::try_from(seconds).expect("small") * 1000,
            monotonic: Duration::from_secs(seconds),
        }
    }

    #[test]
    fn saved_history_ends_where_live_measurements_begin() {
        let series = Series::Metric(Metric::Cpu);
        let start = at(100_000);
        let mut recorded = Recorded::default();
        recorded.minutes.insert(
            series.clone(),
            (0..10)
                .map(|minute| (start.unix_millis + minute * MINUTE, minute as f64))
                .collect(),
        );
        // Live measurements begin in the middle of the sixth minute.
        let live = vec![(at(100_330), 50.0), (at(100_331), 51.0)];
        let points = recorded.before(
            &series,
            live.clone(),
            at(100_600),
            i64::MIN,
            step_before(at(100_600)),
        );

        assert!(points.is_sorted_by(|a, b| a.0.monotonic < b.0.monotonic));
        assert!(points.is_sorted_by(|a, b| a.0.unix_millis < b.0.unix_millis));
        assert_eq!(points[0].0, at(100_001));
        assert_eq!(points[328], (at(100_329), 5.0));
        assert_eq!(points[329].1, 50.0);
        assert_eq!(points.len(), 329 + 2);

        // Older history needs fewer points.
        let points = recorded.before(
            &series,
            Vec::new(),
            at(105_000),
            i64::MIN,
            step_before(at(105_000)),
        );
        assert_eq!(points[0].0, at(100_015));
        assert_eq!(points.len(), 40);

        let other = Series::Metric(Metric::Memory);
        assert!(
            recorded
                .before(&other, Vec::new(), at(0), 0, |_| 1)
                .is_empty()
        );

        // Only the minutes that a short graph shows are used.
        let since = at(100_300).unix_millis;
        let points = recorded.before(&series, live, at(100_600), since, |_| 60);
        assert!(points[0].0.unix_millis >= since - MINUTE);
        assert_eq!(points.last().map(|point| point.1), Some(51.0));
        assert_eq!(points.len(), 1 + 2);
    }

    #[test]
    fn missing_usage_says_why() {
        assert!(data_usage(None).today.value().is_none());
        let empty = data_usage(Some(&UsageView::default()));
        assert_eq!(empty.today, Reading::pending());
        assert!(empty.quota_left.value().is_none());
    }

    #[test]
    fn usage_is_pending_until_something_was_saved() {
        let now = 1_798_390_000_000;
        let calendar = Calendar::new(TimeZone::UTC, Weekday::default());
        let view = |measured: Duration| {
            let usage = |cycle: &Cycle| {
                let period = calendar.period(cycle, now);
                let coverage = Coverage {
                    measured,
                    ..Coverage::default()
                };
                (period, coverage)
            };
            let periods = [
                (PeriodKind::Today, Cycle::Day),
                (PeriodKind::ThisMonth, Cycle::Month { day: 1 }),
            ];
            UsageView {
                updated_at: now,
                periods: periods
                    .map(|(kind, cycle)| {
                        let (period, coverage) = usage(&cycle);
                        PeriodUsage {
                            kind,
                            period,
                            usage: RangeUsage {
                                range: period.range,
                                usage: Usage::default(),
                                coverage,
                            },
                        }
                    })
                    .into(),
                ..UsageView::default()
            }
        };
        let with_plan = |measured| {
            let mut view = view(measured);
            let plan = DataPlan {
                id: "home".to_owned(),
                name: "Home".to_owned(),
                cycle: Cycle::Month { day: 1 },
                scope: PlanScope::default(),
                limits: DataLimits {
                    combined: Some(1000),
                    ..DataLimits::default()
                },
                alert_at: Vec::new(),
            };
            let month = view.periods[1].clone();
            view.plans.push(PlanStatus::new(
                &plan,
                &calendar,
                month.period,
                Usage::default(),
                month.usage.coverage,
                now,
            ));
            view
        };

        // Traffic of the first minute is not saved yet, so zero would be wrong.
        for view in [view(Duration::ZERO), with_plan(Duration::ZERO)] {
            let usage = data_usage(Some(&view));
            assert_eq!(usage.today, Reading::pending());
            assert_eq!(usage.period, Reading::pending());
            assert!(usage.quota_left.value().is_none());
        }
        assert_eq!(
            data_usage(Some(&with_plan(Duration::ZERO))).quota_left,
            Reading::pending()
        );
        // A measured zero is a value.
        let usage = data_usage(Some(&with_plan(Duration::from_secs(60))));
        assert_eq!(usage.today, Reading::Available((0, 0)));
        assert_eq!(usage.period, Reading::Available(0));
        assert_eq!(usage.quota_left, Reading::Available(1000));
    }

    #[test]
    fn the_disk_use_of_today_is_unknown_until_something_was_saved() {
        let pending = Reading::pending();
        assert_eq!(disk_today(None), pending);
        assert_eq!(disk_today(Some(Ok(&DiskUse::default()))), pending);
        assert!(disk_today(Some(Err("no"))).reason().is_some());
        let program = |read, written| ProgramUse {
            read,
            written,
            ..ProgramUse::default()
        };
        let saved = DiskUse {
            programs: vec![program(5, 7), program(u64::MAX, 1)],
            recorded: Duration::from_secs(60),
        };
        assert_eq!(
            disk_today(Some(Ok(&saved))),
            Reading::Available((u64::MAX, 8))
        );
    }
}
