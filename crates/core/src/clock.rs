//! Wall-clock and monotonic time behind an injectable [`Clock`].

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// A moment recorded on both the wall clock and a monotonic clock.
///
/// Use [`Timestamp::elapsed_since`] for rates and intervals, because the wall clock can move
/// backwards. Use [`Timestamp::unix_millis`] for storage and display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timestamp {
    /// Milliseconds since the Unix epoch, in UTC.
    pub unix_millis: i64,
    /// Time since an arbitrary origin that is fixed for the life of the process.
    pub monotonic: Duration,
}

/// How long the computer has been running since it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Uptime {
    /// Without the time it was asleep.
    pub awake: Duration,
    /// With the time it was asleep. Unlike the wall clock, nobody can set it.
    pub total: Duration,
}

impl Timestamp {
    /// Monotonic time since `earlier`, or zero if `earlier` is later.
    #[must_use]
    pub fn elapsed_since(self, earlier: Self) -> Duration {
        self.monotonic.saturating_sub(earlier.monotonic)
    }
}

/// A source of time.
pub trait Clock: Send + Sync {
    /// Returns the current time.
    fn now(&self) -> Timestamp;
}

/// How far before its creation the origin of a [`SystemClock`] lies. Saved history of the last day
/// can then be placed on the monotonic time line, which has no negative times.
const HEAD_START: Duration = Duration::from_secs(2 * 24 * 60 * 60);

/// The operating system clock.
#[derive(Debug)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    /// Creates a clock whose monotonic origin is two days ago, so that recent moments before
    /// `SlothBar` started have a monotonic time too.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let unix_millis = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
            Err(before) => {
                i64::try_from(before.duration().as_millis()).map_or(i64::MIN, |millis| -millis)
            }
        };
        Timestamp {
            unix_millis,
            monotonic: HEAD_START + self.origin.elapsed(),
        }
    }
}

/// A clock that moves only when told to, for deterministic tests.
#[derive(Debug)]
pub struct ManualClock {
    now: Mutex<Timestamp>,
}

impl ManualClock {
    /// Creates a clock that reads `unix_millis` and a monotonic time of zero.
    #[must_use]
    pub fn new(unix_millis: i64) -> Self {
        Self {
            now: Mutex::new(Timestamp {
                unix_millis,
                monotonic: Duration::ZERO,
            }),
        }
    }

    /// Moves both clocks forward together.
    pub fn advance(&self, by: Duration) {
        let mut now = self
            .now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        now.monotonic += by;
        now.unix_millis = now
            .unix_millis
            .saturating_add(i64::try_from(by.as_millis()).unwrap_or(i64::MAX));
    }

    /// Changes only the wall clock, as a user or time server would.
    pub fn set_wall(&self, unix_millis: i64) {
        self.now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .unix_millis = unix_millis;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        *self
            .now
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_clock_changes_do_not_affect_elapsed_time() {
        let clock = ManualClock::new(1_000_000);
        let start = clock.now();
        clock.advance(Duration::from_secs(2));
        clock.set_wall(0);
        assert_eq!(clock.now().elapsed_since(start), Duration::from_secs(2));
        assert_eq!(start.elapsed_since(clock.now()), Duration::ZERO);
    }
}
