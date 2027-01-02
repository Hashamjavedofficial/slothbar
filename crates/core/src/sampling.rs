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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SamplingPolicy {
    /// The preset.
    pub mode: SamplingMode,
    /// Milliseconds per topic, used by [`SamplingMode::Custom`].
    pub custom_millis: BTreeMap<Topic, u64>,
    /// Use [`SamplingMode::MaximumEfficiency`] while the computer runs on its battery. Totals stay
    /// complete, because counters keep counting between measurements. Custom intervals are the
    /// user's explicit choice and stay as they are.
    pub save_on_battery: bool,
}

impl Default for SamplingPolicy {
    fn default() -> Self {
        Self {
            mode: SamplingMode::default(),
            custom_millis: BTreeMap::new(),
            save_on_battery: true,
        }
    }
}

impl SamplingPolicy {
    /// The mode in effect for the current power source.
    #[must_use]
    pub fn effective_mode(&self, on_battery: bool) -> SamplingMode {
        if on_battery && self.save_on_battery && self.mode != SamplingMode::Custom {
            SamplingMode::MaximumEfficiency
        } else {
            self.mode
        }
    }

    /// The interval between the starts of two measurements.
    #[must_use]
    pub fn interval(&self, topic: Topic, on_battery: bool) -> Duration {
        let default = default_interval(topic);
        let live = default <= Duration::from_secs(3);
        match self.effective_mode(on_battery) {
            SamplingMode::Balanced => default,
            SamplingMode::MaximumEfficiency => default * if live { 3 } else { 2 },
            SamplingMode::RealTime if live => default / 2,
            SamplingMode::RealTime => default,
            SamplingMode::Custom => self
                .custom_millis
                .get(&topic)
                .map_or(default, |millis| Duration::from_millis(*millis)),
        }
        .clamp(MIN_INTERVAL, longest(topic))
    }

    /// The age at which a reading of `topic` is no longer current: three missed measurements at
    /// the slower of the two power sources, and at least ten seconds.
    #[must_use]
    pub fn max_age(&self, topic: Topic) -> Duration {
        let slowest = self.interval(topic, true).max(self.interval(topic, false));
        (slowest * 3).max(Duration::from_secs(10))
    }
}

/// Network counters, and those of what programs read and write, must be read well within a minute.
/// After a longer interval a sleeping computer, a pause or a restarted driver cannot be told apart
/// from use, and the bytes would not be counted.
/// The helper for traffic per application ends if nobody collects its reports for two minutes.
const fn longest(topic: Topic) -> Duration {
    match topic {
        Topic::Network | Topic::Processes | Topic::ProcessNetwork => Duration::from_secs(30),
        _ => MAX_INTERVAL,
    }
}

const fn default_interval(topic: Topic) -> Duration {
    Duration::from_secs(match topic {
        Topic::Cpu | Topic::Memory | Topic::Network | Topic::Gpu | Topic::ProcessNetwork => 1,
        Topic::DiskActivity | Topic::Processes | Topic::ProcessGpu | Topic::Connections => 2,
        Topic::Sensors => 3,
        Topic::Battery | Topic::AdapterDetails | Topic::Quality => 10,
        Topic::StorageCapacity => 30,
        // It changes slowly, and every question can wake a resting disk.
        Topic::DiskHealth => 300,
        // The collector asks the service far less often, unless the network changes.
        Topic::PublicAddress => 60,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_intervals_are_bounded_and_fall_back_to_defaults() {
        let policy = SamplingPolicy {
            mode: SamplingMode::Custom,
            custom_millis: BTreeMap::from([
                (Topic::Cpu, 1),
                (Topic::Gpu, u64::MAX),
                (Topic::Network, 300_000),
                (Topic::Processes, 300_000),
            ]),
            ..SamplingPolicy::default()
        };
        assert_eq!(policy.interval(Topic::Cpu, false), MIN_INTERVAL);
        assert_eq!(policy.interval(Topic::Gpu, false), MAX_INTERVAL);
        for counted in [Topic::Network, Topic::Processes] {
            assert_eq!(
                policy.interval(counted, false),
                Duration::from_secs(30),
                "a longer interval would not be counted"
            );
        }
        assert_eq!(
            policy.interval(Topic::Battery, false),
            Duration::from_secs(10)
        );
    }

    #[test]
    fn a_battery_slows_presets_but_not_custom_intervals() {
        let mut policy = SamplingPolicy {
            mode: SamplingMode::RealTime,
            ..SamplingPolicy::default()
        };
        assert_eq!(
            policy.interval(Topic::Cpu, false),
            Duration::from_millis(500)
        );
        assert_eq!(policy.interval(Topic::Cpu, true), Duration::from_secs(3));
        policy.save_on_battery = false;
        assert_eq!(
            policy.interval(Topic::Cpu, true),
            Duration::from_millis(500)
        );
        policy = SamplingPolicy {
            mode: SamplingMode::Custom,
            custom_millis: BTreeMap::from([(Topic::Cpu, 700)]),
            save_on_battery: true,
        };
        assert_eq!(
            policy.interval(Topic::Cpu, true),
            Duration::from_millis(700)
        );
    }

    #[test]
    fn a_reading_stays_current_for_longer_than_its_slowest_interval() {
        for mode in [
            SamplingMode::MaximumEfficiency,
            SamplingMode::Balanced,
            SamplingMode::RealTime,
            SamplingMode::Custom,
        ] {
            let policy = SamplingPolicy {
                mode,
                custom_millis: BTreeMap::from([(Topic::Cpu, 60_000)]),
                ..SamplingPolicy::default()
            };
            for topic in Topic::ALL {
                for on_battery in [false, true] {
                    assert!(policy.max_age(*topic) >= policy.interval(*topic, on_battery) * 3);
                }
            }
        }
    }

    #[test]
    fn default_schedule_matches_the_documented_one() {
        let policy = SamplingPolicy::default();
        assert_eq!(
            policy.interval(Topic::Network, false),
            Duration::from_secs(1)
        );
        assert_eq!(
            policy.interval(Topic::DiskActivity, false),
            Duration::from_secs(2)
        );
        assert_eq!(
            policy.interval(Topic::Sensors, false),
            Duration::from_secs(3)
        );
        assert_eq!(
            policy.interval(Topic::StorageCapacity, false),
            Duration::from_secs(30)
        );
    }
}
