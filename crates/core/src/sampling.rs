//! How often each topic is measured.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::collector::Topic;

/// The shortest allowed interval.
pub const MIN_INTERVAL: Duration = Duration::from_millis(250);
/// The longest allowed interval.
pub const MAX_INTERVAL: Duration = Duration::from_secs(3600);

/// A sampling preset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SamplingMode {
    /// Fewer wakeups, for battery life.
    MaximumEfficiency,
    /// The defaults.
    #[default]
    Balanced,
    /// Twice as often for live metrics.
    RealTime,
    /// User-defined intervals, with the defaults for anything not listed.
    Custom,
}

/// Chooses the interval for each topic.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SamplingPolicy {
    /// The preset.
    pub mode: SamplingMode,
    /// Milliseconds per topic, used by [`SamplingMode::Custom`].
    pub custom_millis: BTreeMap<Topic, u64>,
}

impl SamplingPolicy {
    /// The interval between the starts of two measurements.
    #[must_use]
    pub fn interval(&self, topic: Topic) -> Duration {
        let default = default_interval(topic);
        let live = default <= Duration::from_secs(3);
        match self.mode {
            SamplingMode::Balanced => default,
            SamplingMode::MaximumEfficiency => default * if live { 3 } else { 2 },
            SamplingMode::RealTime if live => default / 2,
            SamplingMode::RealTime => default,
            SamplingMode::Custom => self
                .custom_millis
                .get(&topic)
                .map_or(default, |millis| Duration::from_millis(*millis)),
        }
        .clamp(MIN_INTERVAL, MAX_INTERVAL)
    }
}

const fn default_interval(topic: Topic) -> Duration {
    Duration::from_secs(match topic {
        Topic::Cpu | Topic::Memory | Topic::Network | Topic::Gpu | Topic::ProcessNetwork => 1,
        Topic::DiskActivity | Topic::Processes | Topic::ProcessGpu | Topic::Connections => 2,
        Topic::Sensors => 3,
        Topic::Battery | Topic::AdapterDetails | Topic::Quality => 10,
        Topic::StorageCapacity => 30,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_intervals_are_bounded_and_fall_back_to_defaults() {
        let policy = SamplingPolicy {
            mode: SamplingMode::Custom,
            custom_millis: BTreeMap::from([(Topic::Cpu, 1), (Topic::Gpu, u64::MAX)]),
        };
        assert_eq!(policy.interval(Topic::Cpu), MIN_INTERVAL);
        assert_eq!(policy.interval(Topic::Gpu), MAX_INTERVAL);
        assert_eq!(policy.interval(Topic::Battery), Duration::from_secs(10));
    }

    #[test]
    fn default_schedule_matches_the_documented_one() {
        let policy = SamplingPolicy::default();
        assert_eq!(policy.interval(Topic::Network), Duration::from_secs(1));
        assert_eq!(policy.interval(Topic::DiskActivity), Duration::from_secs(2));
        assert_eq!(policy.interval(Topic::Sensors), Duration::from_secs(3));
        assert_eq!(
            policy.interval(Topic::StorageCapacity),
            Duration::from_secs(30)
        );
    }
}
