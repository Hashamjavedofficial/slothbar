//! Notices applications whose memory keeps growing.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use slothbar_core::Timestamp;
use slothbar_core::applications::Application;
use slothbar_core::sample::ProcessKey;

/// The observed time, in equal parts.
const PARTS: u32 = 5;
const PART: Duration = Duration::from_secs(60);
/// Time between two stored points.
const SPACING: Duration = Duration::from_secs(10);
/// The smallest growth worth a mark.
const MIN_GROWTH: u64 = 50 << 20;

/// Memory of each application over the last five minutes in which an overlay was open.
///
/// Growth is marked when the average of nearly every minute is higher than that of the minute
/// before, and the total rise is at least 50 MiB and 10%. A short spike does neither. Growth is
/// not proof of a leak, because a program may simply be loading something large.
#[derive(Default)]
pub(crate) struct MemoryTrend {
    points: HashMap<ProcessKey, VecDeque<(Duration, u64)>>,
    last: Option<Duration>,
}

impl MemoryTrend {
    /// Adds one sample of every application.
    pub fn record(&mut self, at: Timestamp, apps: &[Application]) {
        let at = at.monotonic;
        if let Some(last) = self.last {
            let elapsed = at.saturating_sub(last);
            if elapsed < SPACING {
                return;
            }
            // Nobody knows what happened in a long pause, so start over.
            if elapsed > PART {
                self.points.clear();
            }
        }
        self.last = Some(at);
        let mut points = HashMap::with_capacity(apps.len());
        for app in apps {
            let mut series = self.points.remove(&app.root).unwrap_or_default();
            series.push_back((at, app.usage.memory));
            while series
                .front()
                .is_some_and(|(then, _)| at.saturating_sub(*then) > PART * PARTS)
            {
                series.pop_front();
            }
            points.insert(app.root, series);
        }
        // Applications that exited are left behind here.
        self.points = points;
    }

    /// How many bytes the application grew by, if it grew steadily for the whole time.
    pub fn growth(&self, app: ProcessKey) -> Option<u64> {
        let series = self.points.get(&app)?;
        let (end, _) = *series.back()?;
        let start = end.checked_sub(PART * PARTS)?;
        let mut parts = [(0_u64, 0_u64); PARTS as usize];
        for (at, bytes) in series {
            let index = at.saturating_sub(start).as_secs() / PART.as_secs();
            let part = &mut parts[(index as usize).min(PARTS as usize - 1)];
            part.0 += bytes;
            part.1 += 1;
        }
        let averages = parts.map(|(sum, count)| sum.checked_div(count));
        let mut rises = 0;
        for pair in averages.windows(2) {
            if pair[1]? > pair[0]? {
                rises += 1;
            }
        }
        let (first, last) = (averages[0]?, averages[PARTS as usize - 1]?);
        let growth = last.saturating_sub(first);
        (rises + 1 >= PARTS - 1 && growth >= MIN_GROWTH && growth >= first / 10).then_some(growth)
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::Reading;
    use slothbar_core::applications::group;
    use slothbar_core::sample::{ProcessSample, ProcessTable};

    use super::*;

    const KEY: ProcessKey = ProcessKey {
        pid: 1,
        started_at: 1,
    };
    const MIB: u64 = 1 << 20;

    /// Feeds one value every ten seconds, starting well after the clock's origin.
    fn trend(values: impl Iterator<Item = u64>) -> MemoryTrend {
        let mut trend = MemoryTrend::default();
        for (index, memory) in values.enumerate() {
            let table = ProcessTable {
                processes: vec![ProcessSample {
                    key: KEY,
                    memory,
                    ..ProcessSample::default()
                }],
            };
            let none = (Reading::unsupported(), Reading::unsupported());
            let at = Timestamp {
                unix_millis: 0,
                monotonic: Duration::from_secs(1000 + 10 * index as u64),
            };
            trend.record(at, &group(&table, &none.0, &none.1, None));
        }
        trend
    }

    #[test]
    fn steady_growth_is_marked() {
        let trend = trend((0..32).map(|index| (500 + 10 * index) * MIB));
        assert!(trend.growth(KEY).is_some_and(|bytes| bytes > 200 * MIB));
    }

    #[test]
    fn a_spike_a_step_and_a_short_observation_are_not_growth() {
        let spike = |index| if index == 28 { 3000 * MIB } else { 500 * MIB };
        let step = |index| if index > 15 { 900 * MIB } else { 500 * MIB };
        assert_eq!(trend((0..32).map(spike)).growth(KEY), None);
        assert_eq!(trend((0..32).map(step)).growth(KEY), None);
        let short = trend((0..12).map(|index| (500 + 50 * index) * MIB));
        assert_eq!(short.growth(KEY), None);
    }
}
