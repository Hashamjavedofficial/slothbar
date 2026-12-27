//! Data plans: what is left, a daily allowance and a forecast.

use std::time::Duration;

use serde::Serialize;
use slothbar_core::usage::DataPlan;

use crate::calendar::{Calendar, Period};
use crate::usage::{Coverage, Direction, Usage, scale};

/// The least share of the elapsed period for which traffic must be known to make a forecast.
pub const MIN_KNOWN_SHARE: f64 = 0.8;

const DAY: Duration = Duration::from_secs(86_400);

/// A data plan in its current period.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PlanStatus {
    /// The plan's stable ID.
    pub id: String,
    /// The plan's name.
    pub name: String,
    /// The current period.
    pub period: Period,
    /// Usage so far.
    pub used: Usage,
    /// How much of the period so far was measured.
    pub coverage: Coverage,
    /// Local days left, counting today.
    pub days_left: u32,
    /// Download, upload and combined usage, each with its own limit.
    pub limits: [LimitStatus; 3],
}

/// Usage against one limit.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LimitStatus {
    /// Which bytes count.
    pub direction: Direction,
    /// Bytes used.
    pub used: u64,
    /// The limit in bytes, or `None` if unlimited.
    pub limit: Option<u64>,
    /// Bytes that can be used per remaining day, counting today, without passing the limit.
    pub daily_allowance: Option<u64>,
    /// The expected total at the end of the period.
    pub forecast: Result<Forecast, NoForecast>,
}

impl LimitStatus {
    /// Bytes left. `None` if unlimited.
    #[must_use]
    pub fn remaining(&self) -> Option<u64> {
        Some(self.limit?.saturating_sub(self.used))
    }

    /// Share of the limit used, where 100 is all of it. It can be higher. `None` if unlimited.
    #[must_use]
    pub fn percent(&self) -> Option<f64> {
        Some(self.used as f64 / self.limit? as f64 * 100.0)
    }

    /// Whether usage has reached `threshold` percent of the limit. Exact, without rounding.
    #[must_use]
    pub fn reached(&self, threshold: u16) -> bool {
        self.limit.is_some_and(|limit| {
            u128::from(self.used) * 100 >= u128::from(limit) * u128::from(threshold)
        })
    }
}

/// An estimate, assuming that usage continues at the average rate of the period so far.
///
/// The average includes time when the computer was asleep or off, because that will happen again.
/// It leaves out time that was not measured, so `average_per_day` is an input to show the user.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Forecast {
    /// The estimated total at the end of the period, in bytes.
    pub projected: u64,
    /// The average it is based on, in bytes per day.
    pub average_per_day: u64,
    /// The time that average covers.
    pub based_on: Duration,
    /// When the limit is expected to run out, in UTC milliseconds. `None` if unlimited, already
    /// used up, or not expected before the period ends.
    pub runs_out_at: Option<i64>,
}

/// Why there is no forecast.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NoForecast {
    /// The period has only just begun: less than a tenth of it, or less than a day of a longer
    /// period, has passed.
    TooEarly,
    /// The traffic is known for less than [`MIN_KNOWN_SHARE`] of the time.
    TooManyGaps,
}

impl PlanStatus {
    /// Evaluates `plan` at `now`. `used` and `coverage` must cover `period`.
    #[must_use]
    pub fn new(
        plan: &DataPlan,
        calendar: &Calendar,
        period: Period,
        used: Usage,
        coverage: Coverage,
        now: i64,
    ) -> Self {
        let days_left = calendar.days_left(&period, now);
        let limits = Direction::ALL.map(|direction| {
            let limit = match direction {
                Direction::Download => plan.limits.download,
                Direction::Upload => plan.limits.upload,
                Direction::Combined => plan.limits.combined,
            }
            // Zero is a mistake that the settings screen explains, not a limit.
            .filter(|limit| *limit > 0);
            let used = used.in_direction(direction);
            LimitStatus {
                direction,
                used,
                limit,
                daily_allowance: limit
                    .map(|limit| limit.saturating_sub(used) / u64::from(days_left.max(1))),
                forecast: forecast(&period, used, limit, &coverage, now),
            }
        });
        Self {
            id: plan.id.clone(),
            name: plan.name.clone(),
            period,
            used,
            coverage,
            days_left,
            limits,
        }
    }

    /// The limit closest to being reached, or `None` for an unlimited plan.
    #[must_use]
    pub fn tightest(&self) -> Option<&LimitStatus> {
        self.limits
            .iter()
            .filter(|status| status.limit.is_some())
            .max_by(|a, b| {
                a.percent()
                    .partial_cmp(&b.percent())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
    }
}

fn forecast(
    period: &Period,
    used: u64,
    limit: Option<u64>,
    coverage: &Coverage,
    now: i64,
) -> Result<Forecast, NoForecast> {
    let millis = |value: i64| Duration::from_millis(u64::try_from(value).unwrap_or(0));
    let length = millis(period.range.end() - period.range.start());
    let least = if length > DAY * 2 {
        (length / 10).max(DAY)
    } else {
        // Usage varies over the day, so a short period needs a larger part of it.
        length / 4
    };
    if coverage.elapsed < least {
        return Err(NoForecast::TooEarly);
    }
    if coverage
        .known_share()
        .is_none_or(|share| share < MIN_KNOWN_SHARE)
    {
        return Err(NoForecast::TooManyGaps);
    }
    let known = coverage.measured + coverage.off;
    let left = millis(period.range.end().saturating_sub(now));
    let expected = scale(used, left, known).ok_or(NoForecast::TooManyGaps)?;
    let average_per_day = scale(used, DAY, known).ok_or(NoForecast::TooManyGaps)?;
    let runs_out_at = limit.filter(|limit| *limit > used).and_then(|limit| {
        let remaining = u128::from(limit - used);
        let wait = (remaining * known.as_millis()).checked_div(u128::from(used))?;
        let at = now.checked_add(i64::try_from(wait).ok()?)?;
        period.range.contains(at).then_some(at)
    });
    Ok(Forecast {
        projected: used.saturating_add(expected),
        average_per_day,
        based_on: known,
        runs_out_at,
    })
}

#[cfg(test)]
mod tests {
    use jiff::tz::TimeZone;
    use slothbar_core::usage::{Cycle, DataLimits, Weekday};

    use super::*;
    use crate::TimeRange;

    const HOUR: i64 = 3_600_000;
    const GB: u64 = 1_000_000_000;

    /// A plan in a 30-day month, evaluated after `days` with `measured` of every 24 hours
    /// measured and `off` of them asleep.
    fn status(limits: DataLimits, used: u64, days: i64, measured: i64, off: i64) -> PlanStatus {
        let calendar = Calendar::new(TimeZone::UTC, Weekday::Monday);
        let plan = DataPlan {
            limits,
            cycle: Cycle::Month { day: 1 },
            ..DataPlan::new("home", "Home")
        };
        // 1 June 2027.
        let start = 1_811_808_000_000;
        let now = start + days * 24 * HOUR;
        let period = calendar.period(&plan.cycle, start);
        assert_eq!(period.range.start(), start);
        let spans = |from: i64, hours: i64| -> Vec<TimeRange> {
            (0..days)
                .filter_map(|day| {
                    let start = start + (day * 24 + from) * HOUR;
                    TimeRange::new(start, start + hours * HOUR)
                })
                .collect()
        };
        let coverage = Coverage::new(
            period.range,
            now,
            &spans(0, measured),
            &spans(measured, off),
        );
        let used = Usage {
            received: used,
            ..Usage::default()
        };
        PlanStatus::new(&plan, &calendar, period, used, coverage, now)
    }

    fn combined(limit: u64) -> DataLimits {
        DataLimits {
            combined: Some(limit),
            ..DataLimits::default()
        }
    }

    #[test]
    fn a_plan_that_will_run_out_says_when() {
        // 100 GB in 10 days with 200 GB for 30: 10 GB a day, so it lasts 10 more days.
        let status = status(combined(200 * GB), 100 * GB, 10, 24, 0);
        let limit = &status.limits[2];
        assert_eq!(limit.remaining(), Some(100 * GB));
        assert_eq!(limit.percent(), Some(50.0));
        assert_eq!(status.days_left, 20);
        assert_eq!(limit.daily_allowance, Some(5 * GB));
        let forecast = limit.forecast.expect("reliable");
        assert_eq!(forecast.projected, 300 * GB);
        assert_eq!(forecast.average_per_day, 10 * GB);
        let day_20 = status.period.range.start() + 20 * 24 * HOUR;
        assert_eq!(forecast.runs_out_at, Some(day_20));
        // The other directions have no limit and still count.
        assert_eq!(status.limits[0].used, 100 * GB);
        assert_eq!(status.limits[1].limit, None);
        assert_eq!(status.tightest(), Some(limit));
    }

    #[test]
    fn a_laptop_that_sleeps_at_night_still_gets_a_forecast() {
        let sleeping = status(combined(200 * GB), 100 * GB, 10, 8, 16);
        let forecast = sleeping.limits[2].forecast.expect("reliable");
        assert_eq!(forecast.projected, 300 * GB);

        // The same gap without evidence of sleep is missing data.
        let unknown = status(combined(200 * GB), 100 * GB, 10, 8, 0);
        assert_eq!(unknown.limits[2].forecast, Err(NoForecast::TooManyGaps));
        assert_eq!(unknown.limits[2].remaining(), Some(100 * GB));
    }

    #[test]
    fn a_new_period_has_no_forecast() {
        let status = status(combined(GB), 10, 2, 24, 0);
        assert_eq!(status.limits[2].forecast, Err(NoForecast::TooEarly));
    }

    #[test]
    fn unlimited_and_exhausted_plans_have_no_exhaustion_date() {
        let unlimited = status(DataLimits::default(), 100 * GB, 10, 24, 0);
        assert_eq!(unlimited.tightest(), None);
        assert_eq!(unlimited.limits[2].percent(), None);
        assert!(!unlimited.limits[2].reached(1));
        let forecast = unlimited.limits[2].forecast.expect("reliable");
        assert_eq!((forecast.projected, forecast.runs_out_at), (300 * GB, None));

        let over = status(combined(50 * GB), 100 * GB, 10, 24, 0);
        assert_eq!(over.limits[2].remaining(), Some(0));
        assert_eq!(over.limits[2].percent(), Some(200.0));
        assert_eq!(over.limits[2].forecast.expect("reliable").runs_out_at, None);

        let zero = status(combined(0), 1, 10, 24, 0);
        assert_eq!(zero.tightest(), None);
    }

    #[test]
    fn thresholds_are_exact_at_the_boundary() {
        let limit = |used| status(combined(1000), used, 10, 24, 0).limits[2].clone();
        assert!(limit(750).reached(75) && !limit(749).reached(75));
        let huge = status(combined(u64::MAX), u64::MAX, 10, 24, 0).limits[2].clone();
        assert!(huge.reached(100) && !huge.reached(101));
    }

    #[test]
    fn no_usage_forecasts_zero_and_never_runs_out() {
        let status = status(combined(GB), 0, 10, 24, 0);
        let forecast = status.limits[2].forecast.expect("reliable");
        assert_eq!((forecast.projected, forecast.runs_out_at), (0, None));
    }
}
