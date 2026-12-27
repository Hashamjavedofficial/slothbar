//! Summaries over recorded measurements.
//!
//! Billing periods, quotas, forecasts and report queries belong here. This crate is pure: it
//! reads no clock, file or database.

pub mod calendar;
pub mod quota;
pub mod report;
pub mod usage;
pub mod view;

use std::time::Duration;

use serde::Serialize;

/// A half-open range of UTC milliseconds: `start` is included and `end` is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct TimeRange {
    start: i64,
    end: i64,
}

impl TimeRange {
    /// Creates a range, or `None` if it would be empty or reversed.
    #[must_use]
    pub const fn new(start: i64, end: i64) -> Option<Self> {
        if start < end {
            Some(Self { start, end })
        } else {
            None
        }
    }

    /// The first millisecond in the range.
    #[must_use]
    pub const fn start(self) -> i64 {
        self.start
    }

    /// The first millisecond after the range.
    #[must_use]
    pub const fn end(self) -> i64 {
        self.end
    }

    /// Whether `unix_millis` is in the range.
    #[must_use]
    pub const fn contains(self, unix_millis: i64) -> bool {
        self.start <= unix_millis && unix_millis < self.end
    }
}

/// Bytes moved over one measured interval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    /// Bytes moved.
    pub bytes: u64,
    /// How long it was measured for.
    pub observed: Duration,
}

/// Totals over a set of intervals.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransferSummary {
    /// All bytes.
    pub bytes: u64,
    /// Total measured time, which can be less than the range it covers.
    pub observed: Duration,
    /// Average bytes per second, weighted by measured time.
    pub average: Option<f64>,
    /// The highest interval rate, in bytes per second.
    pub peak: Option<f64>,
}

/// Summarizes intervals. Unmeasured time lowers `observed` and never counts as zero traffic.
#[must_use]
pub fn summarize(intervals: impl IntoIterator<Item = Interval>) -> TransferSummary {
    let mut summary = TransferSummary::default();
    for Interval { bytes, observed } in intervals {
        summary.bytes = summary.bytes.saturating_add(bytes);
        summary.observed = summary.observed.saturating_add(observed);
        if !observed.is_zero() {
            let rate = bytes as f64 / observed.as_secs_f64();
            summary.peak = Some(summary.peak.map_or(rate, |peak: f64| peak.max(rate)));
        }
    }
    if !summary.observed.is_zero() {
        summary.average = Some(summary.bytes as f64 / summary.observed.as_secs_f64());
    }
    summary
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn averages_are_weighted_by_time() {
        let summary = summarize([
            Interval {
                bytes: 100,
                observed: Duration::from_secs(1),
            },
            Interval {
                bytes: 0,
                observed: Duration::from_secs(9),
            },
        ]);
        assert_eq!(summary.average, Some(10.0));
        assert_eq!(summary.peak, Some(100.0));
    }

    #[test]
    fn no_measurement_is_not_zero_speed() {
        assert_eq!(summarize([]).average, None);
    }

    #[test]
    fn adjacent_ranges_share_no_instant() {
        let first = TimeRange::new(0, 10).expect("valid");
        let second = TimeRange::new(10, 20).expect("valid");
        assert!(!first.contains(10) && second.contains(10));
        assert_eq!(TimeRange::new(5, 5), None);
    }

    proptest! {
        #[test]
        fn grouping_does_not_change_totals(
            values in prop::collection::vec((0_u64..1 << 40, 1_u64..5_000), 1..50),
            split in 0_usize..50
        ) {
            let intervals: Vec<_> = values
                .into_iter()
                .map(|(bytes, ms)| Interval { bytes, observed: Duration::from_millis(ms) })
                .collect();
            let (left, right) = intervals.split_at(split.min(intervals.len()));
            let parts = [left, right].map(|part| {
                let part = summarize(part.iter().copied());
                Interval { bytes: part.bytes, observed: part.observed }
            });
            let (whole, joined) = (summarize(intervals.iter().copied()), summarize(parts));
            prop_assert_eq!(whole.bytes, joined.bytes);
            prop_assert_eq!(whole.observed, joined.observed);
        }
    }
}
