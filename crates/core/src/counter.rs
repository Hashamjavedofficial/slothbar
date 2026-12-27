//! Turning cumulative operating system counters into trustworthy differences.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::clock::Timestamp;

/// The width at which an operating system counter is known to wrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CounterWidth {
    /// Wraps after `u32::MAX`, as some legacy adapter counters do.
    Bits32,
    /// A 64-bit counter. A decrease is treated as a reset, because a real wrap takes centuries.
    Bits64,
}

/// Why an interval could not be counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GapReason {
    /// The counter went backwards: a driver restart, reboot or replaced device.
    Reset,
    /// Too much time passed, as after sleep, for the difference to be trusted.
    TooLong,
}

/// The result of observing a counter once.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CounterStep {
    /// The first observation. Nothing is counted.
    Baseline,
    /// Time did not advance. Any increase is counted by the next step.
    NoElapsedTime,
    /// A counted interval.
    Delta {
        /// The increase over the interval.
        amount: u64,
        /// The monotonic length of the interval.
        elapsed: Duration,
    },
    /// An interval that was not counted. The tracker has a new baseline.
    Gap {
        /// Why it was not counted.
        reason: GapReason,
        /// The monotonic length of the interval.
        elapsed: Duration,
    },
}

/// Follows one cumulative counter.
///
/// Every byte between two trusted observations is counted exactly once, however long the
/// consumer waits between them. Ambiguous intervals become a [`CounterStep::Gap`], never a spike.
#[derive(Clone, Debug)]
pub struct CounterTracker {
    width: CounterWidth,
    max_interval: Duration,
    previous: Option<(Timestamp, u64)>,
}

impl CounterTracker {
    /// Creates a tracker. Intervals longer than `max_interval` become gaps.
    #[must_use]
    pub const fn new(width: CounterWidth, max_interval: Duration) -> Self {
        Self {
            width,
            max_interval,
            previous: None,
        }
    }

    /// Records the counter's value at `now`.
    pub fn observe(&mut self, now: Timestamp, value: u64) -> CounterStep {
        let Some((then, previous)) = self.previous else {
            self.previous = Some((now, value));
            return CounterStep::Baseline;
        };
        let elapsed = now.elapsed_since(then);
        if elapsed.is_zero() {
            return CounterStep::NoElapsedTime;
        }
        self.previous = Some((now, value));

        // Sleep can stop the monotonic clock while the wall clock keeps going.
        let wall = u64::try_from(now.unix_millis.saturating_sub(then.unix_millis)).unwrap_or(0);
        if elapsed.max(Duration::from_millis(wall)) > self.max_interval {
            return CounterStep::Gap {
                reason: GapReason::TooLong,
                elapsed,
            };
        }
        let amount = match (value.checked_sub(previous), self.width) {
            (Some(amount), _) => amount,
            (None, CounterWidth::Bits32) => match wrapped_32(previous, value) {
                Some(amount) => amount,
                None => {
                    return CounterStep::Gap {
                        reason: GapReason::Reset,
                        elapsed,
                    };
                }
            },
            (None, CounterWidth::Bits64) => {
                return CounterStep::Gap {
                    reason: GapReason::Reset,
                    elapsed,
                };
            }
        };
        CounterStep::Delta { amount, elapsed }
    }

    /// Forgets the baseline, as when a device disconnects.
    pub fn reset(&mut self) {
        self.previous = None;
    }
}

/// Accepts a 32-bit wrap only when it moved less than half the range, so that a reset to a small
/// value is not mistaken for nearly 4 GiB of traffic.
fn wrapped_32(previous: u64, value: u64) -> Option<u64> {
    const MODULUS: u64 = 1 << 32;
    if previous >= MODULUS || value >= MODULUS {
        return None;
    }
    let amount = MODULUS - previous + value;
    (amount < MODULUS / 2).then_some(amount)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const LIMIT: Duration = Duration::from_secs(30);

    fn at(millis: u64) -> Timestamp {
        Timestamp {
            unix_millis: i64::try_from(millis).expect("small"),
            monotonic: Duration::from_millis(millis),
        }
    }

    fn tracker(width: CounterWidth) -> CounterTracker {
        CounterTracker::new(width, LIMIT)
    }

    #[test]
    fn first_observation_counts_nothing() {
        assert_eq!(
            tracker(CounterWidth::Bits64).observe(at(0), 9_000_000),
            CounterStep::Baseline
        );
    }

    #[test]
    fn counts_the_difference_over_real_elapsed_time() {
        let mut counter = tracker(CounterWidth::Bits64);
        counter.observe(at(0), 100);
        assert_eq!(
            counter.observe(at(1500), 6_000_100),
            CounterStep::Delta {
                amount: 6_000_000,
                elapsed: Duration::from_millis(1500)
            }
        );
    }

    #[test]
    fn zero_elapsed_time_defers_bytes_instead_of_losing_them() {
        let mut counter = tracker(CounterWidth::Bits64);
        counter.observe(at(0), 100);
        assert_eq!(counter.observe(at(0), 150), CounterStep::NoElapsedTime);
        assert_eq!(
            counter.observe(at(1000), 200),
            CounterStep::Delta {
                amount: 100,
                elapsed: Duration::from_secs(1)
            }
        );
    }

    #[test]
    fn known_32_bit_wrap_is_counted_and_a_reset_is_not() {
        let mut counter = tracker(CounterWidth::Bits32);
        counter.observe(at(0), u64::from(u32::MAX) - 9);
        assert_eq!(
            counter.observe(at(1000), 10),
            CounterStep::Delta {
                amount: 20,
                elapsed: Duration::from_secs(1)
            }
        );
        counter.observe(at(2000), 1_000_000);
        assert_eq!(
            counter.observe(at(3000), 5),
            CounterStep::Gap {
                reason: GapReason::Reset,
                elapsed: Duration::from_secs(1)
            }
        );
    }

    #[test]
    fn sleep_becomes_a_gap_even_if_the_monotonic_clock_stopped() {
        let mut counter = tracker(CounterWidth::Bits64);
        counter.observe(at(0), 0);
        let resumed = Timestamp {
            unix_millis: 3_600_000,
            monotonic: Duration::from_millis(1000),
        };
        assert_eq!(
            counter.observe(resumed, 5_000_000_000),
            CounterStep::Gap {
                reason: GapReason::TooLong,
                elapsed: Duration::from_secs(1)
            }
        );
    }

    proptest! {
        #[test]
        fn increasing_counters_conserve_every_byte(
            steps in prop::collection::vec((0_u64..5_000, 0_u64..1_u64 << 40), 1..60)
        ) {
            let mut counter = tracker(CounterWidth::Bits64);
            let (mut time, mut value) = (0, 0);
            counter.observe(at(0), 0);
            let mut counted = 0;
            for (millis, bytes) in steps {
                time += millis;
                value += bytes;
                if let CounterStep::Delta { amount, .. } = counter.observe(at(time), value) {
                    counted += amount;
                }
            }
            if let CounterStep::Delta { amount, .. } = counter.observe(at(time + 1), value) {
                counted += amount;
            }
            prop_assert_eq!(counted, value);
        }

        #[test]
        fn arbitrary_values_never_exceed_the_observed_increase(
            values in prop::collection::vec(any::<u64>(), 2..40)
        ) {
            let mut counter = tracker(CounterWidth::Bits64);
            let mut previous = None;
            for (index, value) in values.into_iter().enumerate() {
                let step = counter.observe(at(1000 * index as u64), value);
                if let CounterStep::Delta { amount, .. } = step {
                    prop_assert_eq!(previous.map(|last: u64| last + amount), Some(value));
                }
                previous = Some(value);
            }
        }
    }
}
