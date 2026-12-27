//! Rates per process from counters that only grow.

use std::collections::HashMap;
use std::time::Duration;

use slothbar_core::Reading;
use slothbar_core::sample::ProcessKey;

/// Counters of one process since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::process) struct Usage {
    pub(in crate::process) cpu: Duration,
    pub(in crate::process) read: u64,
    pub(in crate::process) written: u64,
}

/// Rates over the latest interval.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::process) struct Rates {
    /// Share of the whole machine in percent.
    pub(in crate::process) cpu: Reading<f32>,
    pub(in crate::process) read: Reading<f64>,
    pub(in crate::process) written: Reading<f64>,
}

/// Remembers the previous counters of every process.
#[derive(Default)]
pub(in crate::process) struct Tracker {
    previous: HashMap<ProcessKey, Usage>,
    current: HashMap<ProcessKey, Usage>,
}

impl Tracker {
    /// Records one process and compares it with the previous round. A process that is new, or
    /// whose id was reused, has no rates yet.
    pub(in crate::process) fn observe(
        &mut self,
        key: ProcessKey,
        usage: Usage,
        elapsed: Option<Duration>,
        processors: usize,
    ) -> Rates {
        self.current.insert(key, usage);
        let before = self.previous.get(&key);
        let Some((before, seconds)) = before
            .zip(elapsed)
            .map(|(before, elapsed)| (before, elapsed.as_secs_f64()))
            .filter(|(_, seconds)| *seconds > 0.0)
        else {
            return Rates {
                cpu: Reading::pending(),
                read: Reading::pending(),
                written: Reading::pending(),
            };
        };
        let busy = usage.cpu.saturating_sub(before.cpu).as_secs_f64();
        let percent = busy / seconds / processors.max(1) as f64 * 100.0;
        let rate =
            |now: u64, then: u64| Reading::Available(now.saturating_sub(then) as f64 / seconds);
        Rates {
            cpu: Reading::Available(percent.clamp(0.0, 100.0) as f32),
            read: rate(usage.read, before.read),
            written: rate(usage.written, before.written),
        }
    }

    /// Ends a round and forgets processes that are gone.
    pub(in crate::process) fn finish(&mut self) {
        std::mem::swap(&mut self.previous, &mut self.current);
        self.current.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(pid: u32, started_at: u64) -> ProcessKey {
        ProcessKey { pid, started_at }
    }

    fn usage(cpu_millis: u64, read: u64) -> Usage {
        Usage {
            cpu: Duration::from_millis(cpu_millis),
            read,
            written: 0,
        }
    }

    #[test]
    fn one_busy_processor_of_eight_is_an_eighth_of_the_machine() {
        let mut tracker = Tracker::default();
        tracker.observe(key(1, 5), usage(1000, 100), None, 8);
        tracker.finish();
        let rates = tracker.observe(
            key(1, 5),
            usage(3000, 4100),
            Some(Duration::from_secs(2)),
            8,
        );
        assert_eq!(rates.cpu, Reading::Available(12.5));
        assert_eq!(rates.read, Reading::Available(2000.0));
        assert_eq!(rates.written, Reading::Available(0.0));
    }

    #[test]
    fn a_reused_process_id_starts_again() {
        let mut tracker = Tracker::default();
        tracker.observe(key(1, 5), usage(90_000, 0), None, 1);
        tracker.finish();
        let elapsed = Some(Duration::from_secs(1));
        let reused = tracker.observe(key(1, 9), usage(10, 0), elapsed, 1);
        assert_eq!(reused.cpu, Reading::pending());
        tracker.finish();
        // The first process is gone, so it would start again too.
        let returned = tracker.observe(key(1, 5), usage(90_000, 0), elapsed, 1);
        assert_eq!(returned.cpu, Reading::pending());
    }

    #[test]
    fn use_never_exceeds_the_whole_machine() {
        let mut tracker = Tracker::default();
        tracker.observe(key(1, 5), usage(0, 0), None, 1);
        tracker.finish();
        let rates = tracker.observe(
            key(1, 5),
            usage(5000, 0),
            Some(Duration::from_millis(100)),
            1,
        );
        assert_eq!(rates.cpu, Reading::Available(100.0));
    }
}
