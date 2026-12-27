use std::time::Duration;

use slothbar_core::Timestamp;

use crate::{Span, SpanKind};

/// Longer gaps between measurements are not counted, matching the limit in the counters.
pub(super) const MAX_GAP: Duration = Duration::from_secs(60);
const MAX_GAP_MILLIS: i64 = 60_000;

/// The last moment at which something was measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Seen {
    pub at: i64,
    /// How long the computer had been awake since it started.
    pub awake: Option<Duration>,
}

/// Joins measurements into stretches of continuous recording.
#[derive(Debug, Default)]
pub(super) struct SpanTracker {
    current: Option<Span>,
    changed: Vec<Span>,
}

impl SpanTracker {
    pub fn observe(&mut self, kind: SpanKind, at: i64) {
        match &mut self.current {
            Some(span) if at >= span.end && at - span.end <= MAX_GAP_MILLIS => span.end = at,
            _ => {
                self.changed.extend(self.current.take().filter(is_real));
                self.current = Some(Span {
                    kind,
                    start: at,
                    end: at,
                });
            }
        }
    }

    pub fn add(&mut self, span: Span) {
        self.changed.push(span);
    }

    /// Spans to write, including the one that is still growing.
    pub fn to_write(&self) -> Vec<Span> {
        self.changed
            .iter()
            .copied()
            .chain(self.current.filter(is_real))
            .collect()
    }

    /// Forgets finished spans after they were written. The growing one is written again.
    pub fn written(&mut self) {
        self.changed.clear();
    }

    /// Forgets everything before `moment`.
    pub fn start_at(&mut self, moment: i64) {
        self.changed.retain(|span| span.end > moment);
        for span in self.changed.iter_mut().chain(&mut self.current) {
            span.start = span.start.max(moment);
            span.end = span.end.max(span.start);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

fn is_real(span: &Span) -> bool {
    span.end > span.start
}

/// The time the computer was asleep or off between two measurements.
///
/// The computer's awake time grows only while it runs. Whatever part of the gap it does not
/// account for was spent asleep or off. After a restart it begins at zero, which is recognized
/// when it is less than before. `None` if there is no evidence or no such time.
pub(super) fn off_between(before: Seen, now: Timestamp, awake: Option<Duration>) -> Option<Span> {
    let gap = now.unix_millis.checked_sub(before.at)?;
    let (was, is) = (before.awake?, awake?);
    let ran = is.checked_sub(was).unwrap_or(is);
    let off = gap - i64::try_from(ran.as_millis()).ok()?;
    (off > MAX_GAP_MILLIS).then_some(Span {
        kind: SpanKind::Off,
        start: before.at,
        end: before.at + off,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 3_600_000;

    fn off(gap: i64, was: Option<i64>, is: Option<i64>) -> Option<i64> {
        let awake = |hours: Option<i64>| {
            hours.map(|hours| Duration::from_millis(u64::try_from(hours * HOUR).expect("positive")))
        };
        let now = Timestamp {
            unix_millis: gap * HOUR,
            monotonic: Duration::ZERO,
        };
        let before = Seen {
            at: 0,
            awake: awake(was),
        };
        off_between(before, now, awake(is)).map(|span| (span.end - span.start) / HOUR)
    }

    #[test]
    fn sleep_and_shutdown_are_told_apart_from_a_closed_application() {
        // Asleep for all 8 hours.
        assert_eq!(off(8, Some(5), Some(5)), Some(8));
        // Closed for 2 hours, then asleep for 6.
        assert_eq!(off(8, Some(5), Some(7)), Some(6));
        // Closed, with the computer running all the time.
        assert_eq!(off(8, Some(5), Some(13)), None);
        // Restarted an hour ago.
        assert_eq!(off(8, Some(5), Some(1)), Some(7));
        // No evidence, or a clock that was set back.
        assert_eq!(off(8, None, Some(1)), None);
        assert_eq!(off(-8, Some(5), Some(5)), None);
    }
}
