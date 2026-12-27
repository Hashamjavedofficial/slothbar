//! Traffic totals, how much of the time was measured, and comparisons.

use std::ops::AddAssign;
use std::time::Duration;

use serde::Serialize;

use crate::TimeRange;

/// Traffic over some time, with exact byte totals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Usage {
    /// Bytes received.
    pub received: u64,
    /// Bytes transmitted.
    pub transmitted: u64,
    /// How long it was measured, added up over adapters.
    pub observed: Duration,
    /// Highest receive rate of one adapter in bytes per second, or `None` without measurements.
    pub peak_received: Option<f64>,
    /// Highest transmit rate of one adapter in bytes per second, or `None` without measurements.
    pub peak_transmitted: Option<f64>,
    /// Bytes recorded in hours or days that lie partly outside the range. Old history is less
    /// detailed, so this many bytes could belong to a neighbouring period. Zero means the totals
    /// are exact for the range.
    pub uncertain: u64,
}

impl Usage {
    /// Download and upload together.
    #[must_use]
    pub const fn total(&self) -> u64 {
        self.received.saturating_add(self.transmitted)
    }

    /// Bytes in one direction, or in both.
    #[must_use]
    pub const fn in_direction(&self, direction: Direction) -> u64 {
        match direction {
            Direction::Download => self.received,
            Direction::Upload => self.transmitted,
            Direction::Combined => self.total(),
        }
    }

    /// Average rate in bytes per second while it was measured.
    #[must_use]
    pub fn average(&self, direction: Direction) -> Option<f64> {
        slothbar_core::units::bytes_per_second(self.in_direction(direction), self.observed)
    }
}

impl AddAssign for Usage {
    fn add_assign(&mut self, other: Self) {
        let higher = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        self.received = self.received.saturating_add(other.received);
        self.transmitted = self.transmitted.saturating_add(other.transmitted);
        self.observed = self.observed.saturating_add(other.observed);
        self.peak_received = higher(self.peak_received, other.peak_received);
        self.peak_transmitted = higher(self.peak_transmitted, other.peak_transmitted);
        self.uncertain = self.uncertain.saturating_add(other.uncertain);
    }
}

impl std::iter::Sum for Usage {
    fn sum<I: Iterator<Item = Self>>(iter: I) -> Self {
        iter.fold(Self::default(), |mut total, usage| {
            total += usage;
            total
        })
    }
}

/// Which bytes a limit counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Received bytes.
    Download,
    /// Transmitted bytes.
    Upload,
    /// Both together.
    Combined,
}

impl Direction {
    /// Every direction, in display order.
    pub const ALL: [Self; 3] = [Self::Download, Self::Upload, Self::Combined];
}

/// How much of a range was measured.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Coverage {
    /// The part of the range that has passed.
    pub elapsed: Duration,
    /// Time during which traffic was measured.
    pub measured: Duration,
    /// Time during which the computer was asleep or off, and so had no traffic.
    pub off: Duration,
}

impl Coverage {
    /// Adds up `measured` and `off` spans inside the part of `range` before `now`.
    ///
    /// Spans may overlap, as they do after the clock was set back. No moment counts twice, and
    /// measured time wins over off time.
    #[must_use]
    pub fn new(range: TimeRange, now: i64, measured: &[TimeRange], off: &[TimeRange]) -> Self {
        let Some(passed) = TimeRange::new(range.start(), range.end().min(now)) else {
            return Self::default();
        };
        let known = union_length(passed, measured.iter().chain(off));
        let measured = union_length(passed, measured);
        Self {
            elapsed: millis(passed.end() - passed.start()),
            measured: millis(measured),
            off: millis(known - measured),
        }
    }

    /// Time that passed without a measurement while the computer was on, or may have been on.
    #[must_use]
    pub const fn missing(&self) -> Duration {
        self.elapsed
            .saturating_sub(self.measured)
            .saturating_sub(self.off)
    }

    /// The share of the elapsed time for which the traffic is known, from 0 to 1. `None` if no
    /// time has passed.
    #[must_use]
    pub fn known_share(&self) -> Option<f64> {
        (!self.elapsed.is_zero())
            .then(|| 1.0 - self.missing().as_secs_f64() / self.elapsed.as_secs_f64())
    }
}

fn millis(value: i64) -> Duration {
    Duration::from_millis(u64::try_from(value).unwrap_or(0))
}

/// How many milliseconds of `within` at least one of `spans` covers.
pub fn union_length<'a>(within: TimeRange, spans: impl IntoIterator<Item = &'a TimeRange>) -> i64 {
    let mut inside: Vec<(i64, i64)> = spans
        .into_iter()
        .map(|span| {
            (
                span.start().max(within.start()),
                span.end().min(within.end()),
            )
        })
        .filter(|(start, end)| start < end)
        .collect();
    inside.sort_unstable();
    let (mut total, mut reached) = (0, i64::MIN);
    for (start, end) in inside {
        let start = start.max(reached);
        if end > start {
            total += end - start;
            reached = end;
        }
    }
    total
}

/// Usage over one range, ready to compare with another.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct RangeUsage {
    /// The range.
    pub range: TimeRange,
    /// What was used.
    pub usage: Usage,
    /// How much of it was measured.
    pub coverage: Coverage,
}

impl RangeUsage {
    /// Average bytes per 24 hours for which the traffic is known. This makes ranges of different
    /// lengths comparable. `None` if nothing is known.
    #[must_use]
    pub fn per_day(&self, direction: Direction) -> Option<u64> {
        let known = self.coverage.measured + self.coverage.off;
        scale(
            self.usage.in_direction(direction),
            Duration::from_secs(86_400),
            known,
        )
    }
}

/// How two ranges differ.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Comparison {
    /// The earlier or reference range.
    pub before: RangeUsage,
    /// The range compared with it.
    pub after: RangeUsage,
}

impl Comparison {
    /// The relative change of the daily average, where 0.25 means a quarter more. `None` if
    /// either average is unknown or the reference is zero.
    #[must_use]
    pub fn change(&self, direction: Direction) -> Option<f64> {
        let (before, after) = (
            self.before.per_day(direction)?,
            self.after.per_day(direction)?,
        );
        (before > 0).then(|| (after as f64 - before as f64) / before as f64)
    }
}

/// `bytes × numerator ÷ denominator` without overflow, or `None` for an empty denominator.
pub(crate) fn scale(bytes: u64, numerator: Duration, denominator: Duration) -> Option<u64> {
    let scaled = u128::from(bytes)
        .saturating_mul(numerator.as_millis())
        .checked_div(denominator.as_millis())?;
    Some(u64::try_from(scaled).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: i64, end: i64) -> TimeRange {
        TimeRange::new(start, end).expect("valid")
    }

    #[test]
    fn overlapping_spans_count_once_and_the_future_does_not_count() {
        let coverage = Coverage::new(
            range(0, 1000),
            500,
            &[range(-50, 100), range(50, 200), range(450, 900)],
            &[range(150, 300)],
        );
        assert_eq!(coverage.elapsed, Duration::from_millis(500));
        assert_eq!(coverage.measured, Duration::from_millis(250));
        assert_eq!(coverage.off, Duration::from_millis(100));
        assert_eq!(coverage.missing(), Duration::from_millis(150));
        assert_eq!(coverage.known_share(), Some(0.7));
        assert_eq!(
            Coverage::new(range(10, 20), 5, &[], &[]).known_share(),
            None
        );
    }

    #[test]
    fn ranges_of_different_length_compare_by_day() {
        let used = |days: i64, received| RangeUsage {
            range: range(0, days * 86_400_000),
            usage: Usage {
                received,
                ..Usage::default()
            },
            coverage: Coverage {
                elapsed: millis(days * 86_400_000),
                measured: millis(days * 86_400_000),
                off: Duration::ZERO,
            },
        };
        let comparison = Comparison {
            before: used(10, 1000),
            after: used(2, 300),
        };
        assert_eq!(comparison.change(Direction::Download), Some(0.5));
        assert_eq!(comparison.change(Direction::Upload), None);
    }
}
