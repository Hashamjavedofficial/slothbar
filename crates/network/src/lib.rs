//! Network interface collection, classification and selection.

mod app_traffic;
mod classify;
mod connections;
mod details;
mod http;
#[cfg(target_os = "linux")]
mod linux;
mod public_address;
pub mod quality;
mod selection;
pub mod speed;
#[cfg(not(windows))]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

pub use app_traffic::{AppTraffic, AppTrafficStatus, AppTrafficView};
pub use classify::classify;
pub use connections::{ConnectionCollector, ProcessNetworkCollector};
pub use details::{AdapterDetailsCollector, SharedWifiName};
pub use public_address::{PublicAddressCollector, SharedPublicAddress};
pub use quality::{QualityCollector, SharedQuality};
pub use selection::resolve;
use slothbar_core::sample::{InterfaceKind, InterfaceSample, NetworkSample};
use slothbar_core::settings::{InterfaceSelection, Settings};
use slothbar_core::{
    Collector, CollectorError, CounterStep, CounterTracker, CounterWidth, Payload, Reading,
    SourceId, Timestamp, Topic, Unavailable, UnavailableKind,
};
pub use speed::{SpeedTester, TestRunning};
pub use system::SystemInterfaces;

/// Everything that the user can change about the collectors of this crate. Clones share the values,
/// so keep one and call [`Self::set`] after a change in the settings.
#[derive(Clone, Default)]
pub struct Shared {
    /// Which adapters make up the headline rate.
    pub selection: SharedSelection,
    /// Internet quality checks.
    pub quality: SharedQuality,
    /// Lookup of the public address.
    pub public_address: SharedPublicAddress,
    /// Whether to read the name of the Wi-Fi network.
    pub wifi_name: SharedWifiName,
    /// Speeds per application, which are measured only while a view asks for them.
    pub app_traffic: AppTraffic,
    /// Set by the [`SpeedTester`] that gets a clone of it.
    pub test_running: TestRunning,
}

impl Shared {
    /// Applies the user's settings to the next samples.
    pub fn set(&self, settings: &Settings) {
        self.selection.set(settings.network.clone());
        self.quality.set(settings.quality.clone());
        self.public_address.set(settings.public_address.clone());
        self.wifi_name.set(settings.wifi_name);
    }

    /// The topics that must be measured even while no view shows them, because they report events:
    /// outages and changes of the public address. The caller holds a demand for each.
    pub fn background_topics(settings: &Settings) -> impl Iterator<Item = Topic> {
        [
            (settings.quality.enabled, Topic::Quality),
            (settings.public_address.enabled, Topic::PublicAddress),
        ]
        .into_iter()
        .filter_map(|(enabled, topic)| enabled.then_some(topic))
    }
}

/// Every collector of this crate. Those that contact other computers send nothing until the
/// settings in `shared` turn them on.
#[must_use]
pub fn all(shared: &Shared) -> Vec<Box<dyn Collector>> {
    vec![
        Box::new(NetworkCollector::new(shared.selection.clone())),
        Box::new(AdapterDetailsCollector::new(shared.wifi_name.clone())),
        Box::new(ConnectionCollector::default()),
        Box::new(ProcessNetworkCollector::new(shared.app_traffic.clone())),
        Box::new(QualityCollector::new(
            shared.quality.clone(),
            shared.test_running.clone(),
        )),
        Box::new(PublicAddressCollector::new(shared.public_address.clone())),
    ]
}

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
    /// What kind of interface it is.
    pub kind: InterfaceKind,
    /// Whether it is connected, where known.
    pub connected: Reading<bool>,
    /// Whether it has a default route, or `None` if routes are not known.
    pub default_route: Option<bool>,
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
    trackers: HashMap<SourceId, Tracker>,
    last: Option<Timestamp>,
    baseline: bool,
}

struct Tracker {
    received: CounterTracker,
    transmitted: CounterTracker,
    /// Whether it was seen without a connection, so that the next one is seen from its start.
    disconnected: bool,
    connected_since: Option<i64>,
}

impl Tracker {
    /// `appeared` says that the adapter was not there a moment ago.
    fn new(appeared: bool) -> Self {
        let counter = || CounterTracker::new(CounterWidth::Bits64, MAX_INTERVAL);
        Self {
            received: counter(),
            transmitted: counter(),
            disconnected: appeared,
            connected_since: None,
        }
    }

    fn observe(&mut self, now: Timestamp, interface: InterfaceCounters) -> InterfaceSample {
        let received = self.received.observe(now, interface.received);
        let transmitted = self.transmitted.observe(now, interface.transmitted);
        // After a gap nobody knows whether the connection lasted.
        if matches!(received, CounterStep::Gap { .. }) {
            self.connected_since = None;
            self.disconnected = false;
        }
        let connected_since = match &interface.connected {
            Reading::Available(true) => {
                if std::mem::take(&mut self.disconnected) {
                    self.connected_since = Some(now.unix_millis);
                }
                self.connected_since.map_or_else(
                    || {
                        Unavailable::new(UnavailableKind::Unsupported)
                            .with_detail("It was connected before SlothBar started to watch it")
                            .into()
                    },
                    Reading::Available,
                )
            }
            Reading::Available(false) => {
                self.connected_since = None;
                self.disconnected = true;
                Unavailable::new(UnavailableKind::Disconnected).into()
            }
            Reading::Unavailable(reason) => reason.clone().into(),
        };
        InterfaceSample {
            id: interface.id,
            name: interface.name,
            kind: interface.kind,
            connected: interface.connected,
            connected_since,
            received_total: interface.received,
            transmitted_total: interface.transmitted,
            received,
            transmitted,
        }
    }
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
            last: None,
            baseline: false,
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
        let watched = self
            .last
            .replace(now)
            .is_some_and(|last| now.elapsed_since(last) <= MAX_INTERVAL);
        let routed: Vec<_> = counters
            .iter()
            .filter(|interface| interface.default_route == Some(true))
            .map(|interface| interface.id.clone())
            .collect();
        let interfaces: Vec<_> = counters
            .into_iter()
            .map(|interface| {
                self.trackers
                    .entry(interface.id.clone())
                    .or_insert_with(|| Tracker::new(watched))
                    .observe(now, interface)
            })
            .collect();
        let selection = resolve(&self.selection.get(), &interfaces, &routed);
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
        let sample = self.sample(now)?;
        self.baseline = sample
            .interfaces
            .iter()
            .all(|interface| interface.received == CounterStep::Baseline);
        Ok(sample.into())
    }

    fn warm_up(&self) -> Option<Duration> {
        self.baseline.then_some(Duration::from_millis(500))
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, GapReason, ManualClock};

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
            kind: classify(name),
            connected: Reading::Available(true),
            default_route: None,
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

    #[test]
    fn a_reconnect_restarts_the_connection_time() {
        let with = |connected| InterfaceCounters {
            connected: Reading::Available(connected),
            ..interface("a", "eth0", 0)
        };
        let samples = replay(
            [true, true, false, true].map(|up| vec![with(up)]).into(),
            Duration::from_secs(1),
        );
        let since: Vec<_> = samples
            .iter()
            .map(|sample| sample.interfaces[0].connected_since.value().copied())
            .collect();
        // It was up already, so nobody knows since when until it reconnects.
        assert_eq!(since, [None, None, None, Some(3000)]);
    }

    #[test]
    fn an_adapter_that_appears_has_just_connected() {
        let old = || interface("a", "eth0", 0);
        let new = || interface("b", "tun0", 0);
        let since = |step| {
            let samples = replay(vec![vec![old()], vec![old(), new()]], step);
            samples[1]
                .interfaces
                .iter()
                .map(|interface| interface.connected_since.value().copied())
                .collect::<Vec<_>>()
        };
        assert_eq!(since(Duration::from_secs(1)), [None, Some(1000)]);
        // After a long pause it may have appeared at any time.
        assert_eq!(since(Duration::from_secs(600)), [None, None]);
    }

    #[test]
    fn a_route_change_moves_the_headline_without_a_spike() {
        let routed = |id: &str, received, default_route| InterfaceCounters {
            default_route: Some(default_route),
            ..interface(id, id, received)
        };
        let samples = replay(
            vec![
                vec![routed("eth0", 0, true), routed("wlan0", 7_000_000, false)],
                vec![
                    routed("eth0", 1000, true),
                    routed("wlan0", 7_000_010, false),
                ],
                vec![
                    routed("eth0", 1000, false),
                    routed("wlan0", 7_000_510, true),
                ],
            ],
            Duration::from_secs(1),
        );
        let rate = |index: usize| samples[index].selected_rate().value().map(|r| r.received);
        assert_eq!(rate(1), Some(1000.0));
        assert_eq!(rate(2), Some(500.0));
    }
}
