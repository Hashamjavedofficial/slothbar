//! Which topics are needed right now, and the signal that wakes their workers.

use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::collector::Topic;
use crate::sampling::SamplingPolicy;

/// The least time between two measurements when a view closes and opens again.
const RESUME_GAP: Duration = Duration::from_millis(500);

#[derive(Debug, Default)]
struct State {
    consumers: BTreeMap<Topic, usize>,
    policy: SamplingPolicy,
    paused: bool,
    stopping: bool,
    on_battery: bool,
}

#[derive(Debug)]
struct Shared {
    /// Where the common beat of all collectors begins.
    epoch: Instant,
    state: Mutex<State>,
    changed: Condvar,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            state: Mutex::default(),
            changed: Condvar::default(),
        }
    }
}

/// Counts the consumers of each topic. Clones share the same counts.
///
/// A collector runs only while something holds a [`DemandGuard`] for its topic. An overlay takes
/// guards when it opens and drops them when it closes.
#[derive(Clone, Debug, Default)]
pub struct Demand {
    shared: Arc<Shared>,
}

/// Keeps one topic measured until dropped.
#[derive(Debug)]
#[must_use = "collection stops when the guard is dropped"]
pub struct DemandGuard {
    demand: Demand,
    topic: Topic,
}

/// What a worker should do next.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Next {
    Collect,
    Suspend,
    Stop,
}

impl Demand {
    /// Starts measuring `topic`, or keeps it measured.
    pub fn request(&self, topic: Topic) -> DemandGuard {
        *self.lock().consumers.entry(topic).or_default() += 1;
        self.shared.changed.notify_all();
        DemandGuard {
            demand: self.clone(),
            topic,
        }
    }

    /// The number of live guards for `topic`.
    #[must_use]
    pub fn consumers(&self, topic: Topic) -> usize {
        self.lock().consumers.get(&topic).copied().unwrap_or(0)
    }

    pub(crate) fn set_policy(&self, policy: SamplingPolicy) {
        self.lock().policy = policy;
        self.shared.changed.notify_all();
    }

    pub(crate) fn set_paused(&self, paused: bool) {
        self.lock().paused = paused;
        self.shared.changed.notify_all();
    }

    pub(crate) fn set_on_battery(&self, on_battery: bool) {
        let mut state = self.lock();
        if state.on_battery != on_battery {
            state.on_battery = on_battery;
            self.shared.changed.notify_all();
        }
    }

    pub(crate) fn stop(&self) {
        self.lock().stopping = true;
        self.shared.changed.notify_all();
    }

    /// Blocks until `topic` is due, no longer needed, or the engine stops.
    ///
    /// `active` says whether the worker is running rather than already suspended, so that a
    /// suspended worker sleeps here without waking. `warm_up` shortens one interval. A worker that
    /// resumes has nothing recent to show, so it waits only for [`RESUME_GAP`]. Otherwise all
    /// workers keep one beat, so that their results arrive together and are drawn together.
    pub(crate) fn wait(
        &self,
        topic: Topic,
        last_start: Option<Instant>,
        active: bool,
        warm_up: Option<Duration>,
    ) -> Next {
        let mut state = self.lock();
        loop {
            if state.stopping {
                return Next::Stop;
            }
            let wanted =
                !state.paused && state.consumers.get(&topic).is_some_and(|count| *count > 0);
            if !wanted {
                if active {
                    return Next::Suspend;
                }
                state = self
                    .shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            let remaining = last_start.map_or(Duration::ZERO, |start| {
                let interval = state.policy.interval(topic, state.on_battery);
                let shorter = if active { warm_up } else { Some(RESUME_GAP) };
                shorter
                    .map_or_else(
                        || until_next_beat(start.duration_since(self.shared.epoch), interval),
                        |delay| delay.min(interval),
                    )
                    .saturating_sub(start.elapsed())
            });
            if remaining.is_zero() {
                return Next::Collect;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The time from a measurement that began at `start` to the next multiple of `interval`, both
/// counted from the same epoch. It is between half and one and a half intervals, so that a worker
/// that woke a little early or late neither measures twice nor misses a beat.
fn until_next_beat(start: Duration, interval: Duration) -> Duration {
    let (start, interval) = (start.as_nanos(), interval.as_nanos().max(1));
    let beat = (start + interval / 2) / interval + 1;
    u64::try_from(beat * interval - start).map_or(Duration::MAX, Duration::from_nanos)
}

impl DemandGuard {
    /// The topic being kept alive.
    #[must_use]
    pub const fn topic(&self) -> Topic {
        self.topic
    }
}

impl Drop for DemandGuard {
    fn drop(&mut self) {
        if let Some(count) = self.demand.lock().consumers.get_mut(&self.topic) {
            *count = count.saturating_sub(1);
        }
        self.demand.shared.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collectors_settle_on_one_beat() {
        let millis = Duration::from_millis;
        let second = millis(1000);
        // On the beat, a little late and a little early all lead to the next beat.
        assert_eq!(until_next_beat(millis(4000), second), millis(1000));
        assert_eq!(until_next_beat(millis(4030), second), millis(970));
        assert_eq!(until_next_beat(millis(3999), second), millis(1001));
        // Two that began at different moments meet, also with different intervals.
        for (start, interval) in [(4400, 1000), (4700, 1000), (4400, 2000), (5900, 2000)] {
            let interval = millis(interval);
            let wait = until_next_beat(millis(start), interval);
            assert_eq!((millis(start) + wait).as_millis() % interval.as_millis(), 0);
            assert!(wait >= interval / 2 && wait <= interval * 3 / 2, "{wait:?}");
        }
    }

    #[test]
    fn reopening_a_view_returns_consumer_counts_to_the_baseline() {
        let demand = Demand::default();
        let strip = demand.request(Topic::Cpu);
        for _ in 0..100 {
            let _overlay = (demand.request(Topic::Cpu), demand.request(Topic::Processes));
        }
        assert_eq!(demand.consumers(Topic::Cpu), 1);
        assert_eq!(demand.consumers(Topic::Processes), 0);
        drop(strip);
        assert_eq!(demand.consumers(Topic::Cpu), 0);
    }
}
