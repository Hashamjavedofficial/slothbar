//! When automatic tests run.

use std::hash::{BuildHasher, RandomState};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// A test that is this late was slept through. The network may not be back yet.
const LATE: i64 = 15 * MINUTE;
/// How long to wait when a test cannot run right now.
const POSTPONED: i64 = 30 * MINUTE;

/// Spreads tests over the day.
///
/// Waiting times are random with an exponential distribution, which Measurement Lab recommends: it
/// keeps many computers from testing at the same moment, and shows the connection at any hour.
#[derive(Debug, Default)]
pub(super) struct Schedule {
    per_day: u8,
    next: Option<i64>,
    /// Starts of automatic tests in the last day.
    recent: Vec<i64>,
}

impl Schedule {
    /// Continues after the automatic tests that started at `recent`.
    pub(super) fn new(recent: Vec<i64>) -> Self {
        Self {
            per_day: 0,
            next: None,
            recent,
        }
    }

    pub(super) fn next(&self) -> Option<i64> {
        self.next
    }

    /// Changes the number of tests per day. Zero turns them off.
    pub(super) fn set(&mut self, per_day: u8, now: i64) {
        if per_day != self.per_day {
            self.per_day = per_day;
            self.plan(now, random());
        }
    }

    /// Whether a test should start now.
    pub(super) fn is_due(&mut self, now: i64) -> bool {
        let Some(next) = self.next else {
            return false;
        };
        // After the clock was set back, `next` can be far away.
        if now > next + LATE || next > now + 3 * DAY {
            self.plan(now, random());
            return false;
        }
        now >= next
    }

    /// Records an automatic test and plans the next one.
    pub(super) fn started(&mut self, now: i64) {
        self.recent.push(now);
        self.plan(now, random());
    }

    /// Tries again a little later.
    pub(super) fn postpone(&mut self, now: i64) {
        self.next = Some(now + POSTPONED);
    }

    /// `random` is above 0 and at most 1.
    fn plan(&mut self, now: i64, random: f64) {
        self.recent
            .retain(|start| (now - DAY..=now).contains(start));
        if self.per_day == 0 {
            self.next = None;
            return;
        }
        let mean = DAY as f64 / f64::from(self.per_day);
        let wait = (-random.ln() * mean).clamp(mean / 10.0, mean * 2.5);
        let mut next = now + wait as i64;
        // Chance must not put more tests into any 24 hours than the user allowed.
        let allowed = usize::from(self.per_day);
        if let Some(index) = self.recent.len().checked_sub(allowed) {
            next = next.max(self.recent[index] + DAY + 1);
        }
        self.next = Some(next);
    }
}

fn random() -> f64 {
    // The keys of a hasher are random, which saves a dependency. This needs no secrecy.
    let bits = RandomState::new().hash_one(0_u8) >> 11;
    (bits + 1) as f64 / (1_u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_planned_until_the_user_asks() {
        let mut schedule = Schedule::default();
        assert!(!schedule.is_due(i64::MAX));
        schedule.set(2, 0);
        assert!(schedule.next().is_some());
        schedule.set(0, 0);
        assert_eq!(schedule.next(), None);
    }

    #[test]
    fn no_day_has_more_tests_than_allowed() {
        for per_day in 1..=4 {
            let mut schedule = Schedule::default();
            schedule.set(per_day, 0);
            let mut starts = Vec::new();
            let mut now = 0;
            while now < 400 * DAY {
                now = schedule.next().expect("planned");
                assert!(schedule.is_due(now));
                schedule.started(now);
                starts.push(now);
            }
            let allowed = usize::from(per_day);
            for window in starts.windows(allowed + 1) {
                assert!(window[allowed] - window[0] > DAY, "{per_day} a day");
            }
            let average = starts.len() as f64 / 400.0;
            assert!(
                average > f64::from(per_day) * 0.5,
                "only {average} tests on an average day instead of {per_day}"
            );
        }
    }

    #[test]
    fn earlier_tests_count_after_a_restart() {
        let mut schedule = Schedule::new(vec![1_000]);
        schedule.set(1, 2_000);
        assert!(schedule.next().expect("planned") > 1_000 + DAY);
    }

    #[test]
    fn a_test_that_was_slept_through_is_planned_again() {
        let mut schedule = Schedule::default();
        schedule.set(1, 0);
        let missed = schedule.next().expect("planned") + LATE + 1;
        assert!(!schedule.is_due(missed));
        assert!(schedule.next().expect("planned") > missed);
    }

    #[test]
    fn random_numbers_stay_in_range_and_differ() {
        let numbers: Vec<f64> = (0..100).map(|_| random()).collect();
        assert!(numbers.iter().all(|n| *n > 0.0 && *n <= 1.0));
        assert!(numbers.iter().any(|n| *n != numbers[0]));
    }
}
