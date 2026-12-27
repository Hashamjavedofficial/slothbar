//! Bounded in-memory history.

use std::collections::VecDeque;

use crate::clock::Timestamp;

/// A fixed-capacity series that discards its oldest entry when full.
#[derive(Clone, Debug)]
pub struct History<T> {
    entries: VecDeque<(Timestamp, T)>,
    capacity: usize,
}

impl<T> History<T> {
    /// Creates a series that holds at most `capacity` entries, and always at least one.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            entries: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    /// Adds an entry.
    pub fn push(&mut self, at: Timestamp, value: T) {
        if self.entries.len() == self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back((at, value));
    }

    /// Entries from oldest to newest.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &(Timestamp, T)> + ExactSizeIterator {
        self.entries.iter()
    }

    /// The newest entry.
    #[must_use]
    pub fn latest(&self) -> Option<&(Timestamp, T)> {
        self.entries.back()
    }

    /// The number of entries held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether nothing has been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn capacity_is_never_exceeded() {
        let mut history = History::new(3);
        for index in 0..10_u8 {
            let at = Timestamp {
                unix_millis: i64::from(index),
                monotonic: Duration::from_secs(u64::from(index)),
            };
            history.push(at, index);
        }
        assert_eq!(
            history.iter().map(|(_, value)| *value).collect::<Vec<_>>(),
            [7, 8, 9]
        );
    }
}
