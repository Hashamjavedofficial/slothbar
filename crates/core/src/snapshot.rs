//! The one consistent view that every surface reads.

use std::collections::BTreeMap;
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;

use crate::clock::Timestamp;
pub use crate::collector::Slots;
use crate::collector::{Topic, Update};
use crate::reading::{Reading, Unavailable, UnavailableKind};
use crate::source::SessionId;

/// The latest state of one topic.
#[derive(Debug, Serialize)]
pub struct Slot<T> {
    /// The result of the latest collection.
    pub reading: Reading<Arc<T>>,
    /// When the latest collection started.
    pub attempted_at: Option<Timestamp>,
    /// The latest successful value, kept through later failures so a view can show its age.
    #[serde(skip)]
    pub last_good: Option<(Timestamp, Arc<T>)>,
}

impl<T> Slot<T> {
    /// The value if it was measured within `max_age` of `now`, and otherwise the reason.
    #[must_use]
    pub fn fresh(&self, now: Timestamp, max_age: Duration) -> Reading<Arc<T>> {
        match (&self.reading, self.attempted_at) {
            (Reading::Available(_), Some(at)) if now.elapsed_since(at) > max_age => {
                Unavailable::new(UnavailableKind::Stale)
                    .with_detail("No recent measurement")
                    .into()
            }
            _ => self.reading.clone(),
        }
    }

    pub(crate) fn succeed(&mut self, at: Timestamp, value: Arc<T>) {
        self.reading = Reading::Available(Arc::clone(&value));
        self.attempted_at = Some(at);
        self.last_good = Some((at, value));
    }

    pub(crate) fn fail(&mut self, at: Timestamp, reason: Unavailable) {
        self.reading = Reading::Unavailable(reason);
        self.attempted_at = Some(at);
    }
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self {
            reading: Reading::pending(),
            attempted_at: None,
            last_good: None,
        }
    }
}

// Derived `Clone` would needlessly require `T: Clone`.
impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        Self {
            reading: self.reading.clone(),
            attempted_at: self.attempted_at,
            last_good: self.last_good.clone(),
        }
    }
}

/// How a collector is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct CollectorHealth {
    /// Completed runs.
    pub runs: u64,
    /// Failed runs.
    pub failures: u64,
    /// Failed runs since the last success.
    pub consecutive_failures: u32,
    /// Duration of the latest run.
    pub last_duration: Duration,
}

/// An immutable view of all measurements. Cloning is cheap: samples are shared.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Snapshot {
    /// The engine run that produced it.
    pub session: SessionId,
    /// Increases with every update.
    pub sequence: u64,
    /// The latest state of each topic. Fields are also reachable directly on the snapshot.
    #[serde(flatten)]
    pub slots: Slots,
    /// Health per collector.
    pub health: BTreeMap<Topic, CollectorHealth>,
    /// The latest failure to record history, if recording is currently failing.
    pub recording_error: Option<String>,
}

impl Snapshot {
    /// Applies one collector run.
    pub fn apply(&mut self, update: &Update) {
        self.sequence += 1;
        self.slots.apply(update);
        let health = self.health.entry(update.topic).or_default();
        health.runs += 1;
        health.last_duration = update.took;
        if update.result.is_ok() {
            health.consecutive_failures = 0;
        } else {
            health.failures += 1;
            health.consecutive_failures = health.consecutive_failures.saturating_add(1);
        }
    }
}

impl Deref for Snapshot {
    type Target = Slots;

    fn deref(&self) -> &Slots {
        &self.slots
    }
}
