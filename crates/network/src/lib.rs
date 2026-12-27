//! Network interface collection, classification and selection.

mod classify;
mod selection;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use slothbar_core::sample::{InterfaceSample, NetworkSample};
use slothbar_core::settings::InterfaceSelection;
use slothbar_core::{
    Collector, CollectorError, CounterTracker, CounterWidth, Payload, Reading, SourceId, Timestamp,
    Topic,
};
use sysinfo::{InterfaceOperationalState, Networks};

pub use classify::classify;
pub use selection::resolve;

/// Intervals longer than this are reported as gaps, because a counter may have been reset and
/// grown again in the meantime.
const MAX_INTERVAL: Duration = Duration::from_secs(60);

/// The raw counters of one interface at one moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceCounters {
    /// Stable identity.
    pub id: SourceId,
    /// Display name.
    pub name: String,
    /// Whether it is connected, where known.
    pub connected: Reading<bool>,
    /// Cumulative bytes received.
    pub received: u64,
    /// Cumulative bytes transmitted.
    pub transmitted: u64,
}

/// Reads interface counters from the operating system, or replays them in a test.
pub trait InterfaceSource: Send {
    /// Lists every interface with its current counters.
    ///
    /// # Errors
    ///
    /// Returns an error when interfaces cannot be listed at all.
    fn read(&mut self) -> Result<Vec<InterfaceCounters>, CollectorError>;
}

/// Reads interfaces through `sysinfo`.
#[derive(Default)]
pub struct SystemInterfaces {
    networks: Option<Networks>,
}

impl InterfaceSource for SystemInterfaces {
    fn read(&mut self) -> Result<Vec<InterfaceCounters>, CollectorError> {
        let networks = match &mut self.networks {
            Some(networks) => networks,
            None => self
                .networks
                .insert(Networks::new().map_err(|error| match error {
                    sysinfo::Error::Unsupported => {
                        CollectorError::Unsupported("network interfaces".to_owned())
                    }
                    _ => CollectorError::Failed("Could not read network interfaces".to_owned()),
                })?),
        };
        networks.refresh(true);
        Ok(networks
            .iter()
            .map(|(name, data)| InterfaceCounters {
                id: SourceId::from_parts("net", &[name.as_encoded_bytes(), &data.mac_address().0]),
                name: name.to_string_lossy().into_owned(),
                connected: match data.operational_state() {
                    InterfaceOperationalState::Up => Reading::Available(true),
                    InterfaceOperationalState::Down
                    | InterfaceOperationalState::NotPresent
                    | InterfaceOperationalState::LowerLayerDown => Reading::Available(false),
                    _ => Reading::unsupported(),
                },
                received: data.total_received(),
                transmitted: data.total_transmitted(),
            })
            .collect())
    }
}

/// The user's interface choice, shared so that a settings change applies to the next sample.
#[derive(Clone, Debug, Default)]
pub struct SharedSelection(Arc<Mutex<InterfaceSelection>>);

impl SharedSelection {
    /// Replaces the choice.
    pub fn set(&self, selection: InterfaceSelection) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = selection;
    }

    fn get(&self) -> InterfaceSelection {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Turns interface counters into counted intervals.
pub struct NetworkCollector<S = SystemInterfaces> {
    source: S,
    selection: SharedSelection,
    trackers: HashMap<SourceId, [CounterTracker; 2]>,
}

impl NetworkCollector {
    /// Creates a collector that reads this computer's interfaces.
    #[must_use]
    pub fn new(selection: SharedSelection) -> Self {
        Self::with_source(SystemInterfaces::default(), selection)
    }
}

impl<S: InterfaceSource> NetworkCollector<S> {
    /// Creates a collector with a replacement source.
    pub fn with_source(source: S, selection: SharedSelection) -> Self {
        Self {
            source,
            selection,
            trackers: HashMap::new(),
        }
    }

    /// Takes one sample.
    ///
    /// # Errors
    ///
    /// Returns an error when interfaces cannot be listed.
    pub fn sample(&mut self, now: Timestamp) -> Result<NetworkSample, CollectorError> {
        let mut counters = self.source.read()?;
        counters.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        // A returning interface starts from a new baseline.
        self.trackers
            .retain(|id, _| counters.iter().any(|interface| interface.id == *id));
        let interfaces: Vec<_> = counters
            .into_iter()
            .map(|interface| {
                let [received, transmitted] = self
                    .trackers
                    .entry(interface.id.clone())
                    .or_insert_with(|| {
                        [(); 2].map(|()| CounterTracker::new(CounterWidth::Bits64, MAX_INTERVAL))
                    });
                InterfaceSample {
                    kind: classify(&interface.name),
                    received: received.observe(now, interface.received),
                    transmitted: transmitted.observe(now, interface.transmitted),
                    id: interface.id,
                    name: interface.name,
                    connected: interface.connected,
                    connected_since: Reading::pending(),
                    received_total: interface.received,
                    transmitted_total: interface.transmitted,
                }
            })
            .collect();
        let selection = resolve(&self.selection.get(), &interfaces);
        Ok(NetworkSample {
            interfaces,
            selection,
        })
    }
}

impl<S: InterfaceSource> Collector for NetworkCollector<S> {
    fn topic(&self) -> Topic {
        Topic::Network
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        self.sample(now).map(Payload::from)
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, CounterStep, GapReason, ManualClock};

    use super::*;

    struct Replay(Vec<Vec<InterfaceCounters>>);
    impl InterfaceSource for Replay {
        fn read(&mut self) -> Result<Vec<InterfaceCounters>, CollectorError> {
            Ok(self.0.remove(0))
        }
    }

    fn interface(id: &str, name: &str, received: u64) -> InterfaceCounters {
        InterfaceCounters {
            id: SourceId::new(id),
            name: name.to_owned(),
            connected: Reading::Available(true),
            received,
            transmitted: 0,
        }
    }

    fn replay(frames: Vec<Vec<InterfaceCounters>>, step: Duration) -> Vec<NetworkSample> {
        let clock = ManualClock::new(0);
        let count = frames.len();
        let mut collector =
            NetworkCollector::with_source(Replay(frames), SharedSelection::default());
        (0..count)
            .map(|_| {
                let sample = collector.sample(clock.now()).expect("replays");
                clock.advance(step);
                sample
            })
            .collect()
    }

    #[test]
    fn a_vpn_copy_of_the_same_transfer_is_not_counted_twice() {
        let samples = replay(
            vec![
                vec![interface("a", "eth0", 0), interface("b", "tun0", 0)],
                vec![
                    interface("a", "eth0", 6_000_000),
                    interface("b", "tun0", 5_900_000),
                ],
            ],
            Duration::from_millis(1500),
        );
        assert!(
            samples[0].selected_rate().value().is_none(),
            "the first sample is a baseline"
        );
        let rate = *samples[1].selected_rate().value().expect("has a rate");
        assert!((rate.received * 8.0 - 32_000_000.0).abs() < 1e-6);
    }

    #[test]
    fn a_replaced_adapter_with_the_same_name_causes_no_spike() {
        let samples = replay(
            vec![
                vec![interface("old", "eth0", 1_000)],
                vec![interface("new", "eth0", 9_000_000_000)],
            ],
            Duration::from_secs(1),
        );
        assert_eq!(samples[1].interfaces[0].received, CounterStep::Baseline);
        assert!(samples[1].selected_rate().value().is_none());
    }

    #[test]
    fn a_driver_reset_is_a_visible_gap() {
        let samples = replay(
            vec![
                vec![interface("a", "eth0", 5_000)],
                vec![interface("a", "eth0", 10)],
            ],
            Duration::from_secs(1),
        );
        assert_eq!(
            samples[1].interfaces[0].received,
            CounterStep::Gap {
                reason: GapReason::Reset,
                elapsed: Duration::from_secs(1)
            }
        );
    }
}
