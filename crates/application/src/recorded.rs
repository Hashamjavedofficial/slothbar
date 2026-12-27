//! Saved history and usage totals for the overlays.

use std::collections::HashMap;
use std::time::Duration;

use slothbar_analytics::view::{PeriodKind, UsageView};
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

/// Averages per minute: the start in UTC milliseconds, and the value.
type Minutes = Vec<(i64, f64)>;

/// The saved history of the last day, loaded in the background while an overlay is open.
#[derive(Default)]
pub struct Recorded {
    minutes: HashMap<Series, Minutes>,
    loading: Option<Answer<Vec<(Series, Minutes)>>>,
    asked_at: Option<Timestamp>,
}

impl Recorded {
    /// Takes what has loaded, and loads again when it is old.
    pub fn update(&mut self, usage: &UsageService, snapshot: &Snapshot, now: Timestamp) {
        if let Some(answer) = &mut self.loading
            && let Some(result) = answer.get()
        {
            match result {
                Ok(minutes) => self.minutes = minutes.iter().cloned().collect(),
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
                        now - DAY - MINUTE,
                        now + MINUTE,
                        MINUTE,
                    )?;
                    let minutes = points.iter().map(|point| (point.start, point.average));
                    Ok((series, minutes.collect()))
                })
                .collect()
        }));
    }

    /// Puts the saved history from before the first point of `live` in front of it.
    pub fn before(
        &self,
        series: &Series,
        live: Vec<(Timestamp, f64)>,
        now: Timestamp,
    ) -> Vec<(Timestamp, f64)> {
        let Some(minutes) = self.minutes.get(series) else {
            return live;
        };
        // Measured from the first live point, so that sleep since then cannot make them overlap.
        let first = live.first().map_or(now, |(at, _)| *at);
        let dense_from = now.unix_millis - DENSE_TIME;
        let mut points: Vec<_> = minutes
            .iter()
            .flat_map(|(start, value)| {
                let step = if *start >= dense_from { DENSE } else { SPARSE };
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
    let Some(view) = view else {
        let detail = "Usage is not being saved";
        return DataUsage {
            today: missing(UnavailableKind::Error, detail),
            period: missing(UnavailableKind::Error, detail),
            period_name: String::new(),
            quota_left: missing(UnavailableKind::Error, detail),
        };
    };
    let find = |kind| view.periods.iter().find(|period| period.kind == kind);
    let today = find(PeriodKind::Today).map_or_else(Reading::pending, |today| {
        let usage = today.usage.usage;
        Reading::Available((usage.received, usage.transmitted))
    });
    if let Some(plan) = view.plans.first() {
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
            period: Reading::Available(plan.used.received.saturating_add(plan.used.transmitted)),
            period_name: plan.name.clone(),
            quota_left: closest.and_then(|limit| limit.remaining()).map_or_else(
                || missing(UnavailableKind::Disabled, "The data plan has no limit"),
                Reading::Available,
            ),
        };
    }
    let month = find(PeriodKind::ThisMonth);
    DataUsage {
        today,
        period: month.map_or_else(Reading::pending, |month| {
            let usage = month.usage.usage;
            Reading::Available(usage.received.saturating_add(usage.transmitted))
        }),
        period_name: month.map_or_else(String::new, |month| {
            month.period.first_day.strftime("%B").to_string()
        }),
        quota_left: missing(UnavailableKind::Disabled, "No data plan is set up"),
    }
}

#[cfg(test)]
mod tests {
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
        let points = recorded.before(&series, live, at(100_600));

        assert!(points.is_sorted_by(|a, b| a.0.monotonic < b.0.monotonic));
        assert!(points.is_sorted_by(|a, b| a.0.unix_millis < b.0.unix_millis));
        assert_eq!(points[0].0, at(100_001));
        assert_eq!(points[328], (at(100_329), 5.0));
        assert_eq!(points[329].1, 50.0);
        assert_eq!(points.len(), 329 + 2);

        // Older history needs fewer points.
        let points = recorded.before(&series, Vec::new(), at(105_000));
        assert_eq!(points[0].0, at(100_015));
        assert_eq!(points.len(), 40);

        let other = Series::Metric(Metric::Memory);
        assert!(recorded.before(&other, Vec::new(), at(0)).is_empty());
    }

    #[test]
    fn missing_usage_says_why() {
        assert!(data_usage(None).today.value().is_none());
        let empty = data_usage(Some(&UsageView::default()));
        assert_eq!(empty.today, Reading::pending());
        assert!(empty.quota_left.value().is_none());
    }
}
