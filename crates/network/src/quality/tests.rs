use std::sync::atomic::{AtomicUsize, Ordering};

use slothbar_core::sample::{ConnectionState, OutageEnd};
use slothbar_core::{Clock, ManualClock};

use super::*;

/// A network in which each part can be broken.
#[derive(Default)]
struct Fixture {
    sent: AtomicUsize,
    broken: Mutex<Broken>,
}

#[derive(Clone, Copy, Default)]
struct Broken {
    internet: bool,
    first_target: bool,
    gateway: bool,
    name_servers: bool,
    system_lookup: bool,
    pings: bool,
    /// Every answer takes this much longer.
    delay: Duration,
}

const GATEWAY: [u8; 4] = [192, 0, 2, 1];
const TARGETS: [&str; 3] = ["198.51.100.1", "198.51.100.2:443", "198.51.100.3"];

impl Fixture {
    fn answer(&self, up: bool, millis: u64, timeout: Duration) -> Outcome {
        self.sent.fetch_add(1, Ordering::SeqCst);
        let delay = self.broken().delay;
        thread::sleep(delay.min(timeout));
        if up && delay <= timeout {
            Outcome::Answered(Duration::from_millis(millis) + delay)
        } else {
            Outcome::Lost
        }
    }

    fn broken(&self) -> Broken {
        *self.broken.lock().expect("not poisoned")
    }
}

impl Prober for Fixture {
    fn echo(&self, address: SocketAddr, timeout: Duration) -> Outcome {
        let broken = self.broken();
        if broken.pings {
            return Outcome::Unusable(Unavailable::new(UnavailableKind::PermissionDenied));
        }
        if address.ip() == IpAddr::from(GATEWAY) {
            return self.answer(!broken.gateway, 1, timeout);
        }
        let first = address.ip().to_string() == TARGETS[0];
        self.answer(
            !broken.internet && !(first && broken.first_target),
            20,
            timeout,
        )
    }

    fn connect(&self, address: SocketAddr, timeout: Duration) -> Outcome {
        assert_eq!(address.port(), 443);
        self.answer(!self.broken().internet, 30, timeout)
    }

    fn query(&self, server: SocketAddr, name: &str, timeout: Duration) -> Outcome {
        assert_eq!((server.port(), name), (53, "example.com"));
        let broken = self.broken();
        self.answer(!broken.internet && !broken.name_servers, 5, timeout)
    }

    fn look_up(&self, _: &str, timeout: Duration) -> Option<IpAddr> {
        let broken = self.broken();
        self.sent.fetch_add(1, Ordering::SeqCst);
        thread::sleep(broken.delay.min(timeout));
        (!broken.internet && !broken.system_lookup && broken.delay <= timeout)
            .then_some([198, 51, 100, 9].into())
    }
}

struct Harness {
    network: Arc<Fixture>,
    link: Arc<Mutex<LinkState>>,
    settings: SharedQuality,
    collector: QualityCollector,
    clock: ManualClock,
}

impl Harness {
    fn new() -> Self {
        let network = Arc::new(Fixture::default());
        let link = Arc::new(Mutex::new(LinkState {
            connected: Some(true),
            default_route: Some(true),
            gateway: Some((GATEWAY, 0).into()),
            dns_servers: vec![(GATEWAY, 53).into()],
        }));
        let settings = SharedQuality::default();
        settings.set(QualitySettings {
            enabled: true,
            targets: TARGETS.map(str::to_owned).into(),
            ..QualitySettings::default()
        });
        let read = Arc::clone(&link);
        let collector = QualityCollector::with(
            settings.clone(),
            network.clone(),
            Box::new(move || Ok(read.lock().expect("not poisoned").clone())),
        );
        Self {
            network,
            link,
            settings,
            collector,
            clock: ManualClock::new(0),
        }
    }

    fn round(&mut self, broken: Broken) -> Arc<QualitySample> {
        *self.network.broken.lock().expect("not poisoned") = broken;
        let sample = match self.collector.collect(self.clock.now()) {
            Ok(Payload::Quality(sample)) => sample,
            other => panic!("unexpected result {other:?}"),
        };
        self.clock.advance(Duration::from_secs(10));
        sample
    }
}

#[test]
fn nothing_is_sent_while_the_checks_are_off() {
    let mut harness = Harness::new();
    harness.settings.set(QualitySettings::default());
    let result = harness.collector.collect(harness.clock.now());
    assert!(matches!(result, Err(CollectorError::Disabled(_))));
    assert_eq!(harness.network.sent.load(Ordering::SeqCst), 0);
}

#[test]
fn a_working_connection_is_measured() {
    let sample = Harness::new().round(Broken::default());
    assert_eq!(sample.state, ConnectionState::Online);
    assert_eq!(sample.latency_millis, Reading::Available(20.0));
    assert_eq!(sample.jitter_millis, Reading::Available(0.0));
    assert_eq!(sample.loss_percent, Reading::Available(0.0));
    assert_eq!(sample.dns_millis, Reading::Available(5.0));
    assert_eq!(sample.gateway_millis, Reading::Available(1.0));
    assert_eq!(sample.targets.len(), 3);
    assert_eq!(sample.targets[1].latency_millis, Reading::Available(30.0));
}

#[test]
fn each_kind_of_failure_is_told_apart() {
    let working = Broken::default();
    for (broken, expected) in [
        (
            Broken {
                internet: true,
                ..working
            },
            ConnectionState::Offline,
        ),
        (
            Broken {
                internet: true,
                gateway: true,
                ..working
            },
            ConnectionState::GatewayUnreachable,
        ),
        (
            Broken {
                name_servers: true,
                system_lookup: true,
                ..working
            },
            ConnectionState::DnsFailure,
        ),
        // The system resolves names in a way it does not list, such as an encrypted server.
        (
            Broken {
                name_servers: true,
                ..working
            },
            ConnectionState::Online,
        ),
        (
            Broken {
                first_target: true,
                ..working
            },
            ConnectionState::EndpointFailure,
        ),
        // Many routers ignore pings.
        (
            Broken {
                gateway: true,
                ..working
            },
            ConnectionState::Online,
        ),
    ] {
        let mut harness = Harness::new();
        harness.round(working);
        let first = harness.round(broken);
        assert!(
            matches!(
                first.state,
                ConnectionState::Online | ConnectionState::Uncertain
            ),
            "one round confirms nothing"
        );
        assert_eq!(harness.round(broken).state, expected);
        let recovered = harness.round(working);
        assert_eq!(recovered.state, ConnectionState::Online);
        assert!(
            recovered
                .outages
                .iter()
                .all(|outage| outage.end == OutageEnd::Recovered)
        );
    }
}

#[test]
fn a_failure_is_checked_again_soon_and_only_until_it_is_confirmed() {
    let down = Broken {
        internet: true,
        ..Broken::default()
    };
    let mut harness = Harness::new();
    harness.round(Broken::default());
    assert_eq!(harness.collector.warm_up(), None);
    harness.round(down);
    assert_eq!(harness.collector.warm_up(), Some(RECHECK));
    harness.round(down);
    assert_eq!(harness.collector.warm_up(), None);
}

#[test]
fn one_dead_target_does_not_look_like_packet_loss() {
    let mut harness = Harness::new();
    harness.round(Broken::default());
    let sample = harness.round(Broken {
        first_target: true,
        ..Broken::default()
    });
    assert_eq!(sample.loss_percent, Reading::Available(0.0));
    assert!(sample.targets[0].latency_millis.value().is_none());
}

#[test]
fn loss_counts_probes_of_an_outage() {
    let mut harness = Harness::new();
    harness.round(Broken::default());
    let sample = harness.round(Broken {
        internet: true,
        ..Broken::default()
    });
    assert_eq!(sample.loss_percent, Reading::Available(50.0));
    assert!(sample.latency_millis.value().is_none());
}

#[test]
fn without_a_network_nothing_is_sent() {
    let mut harness = Harness::new();
    harness.link.lock().expect("not poisoned").connected = Some(false);
    let sample = harness.round(Broken::default());
    assert_eq!(sample.state, ConnectionState::LocalDown);
    assert_eq!(harness.network.sent.load(Ordering::SeqCst), 0);
}

#[test]
fn refused_pings_are_explained_and_are_not_an_outage() {
    let mut harness = Harness::new();
    harness.settings.set(QualitySettings {
        enabled: true,
        targets: vec![TARGETS[0].to_owned(), TARGETS[2].to_owned()],
        ..QualitySettings::default()
    });
    let refused = Broken {
        pings: true,
        ..Broken::default()
    };
    harness.round(refused);
    let sample = harness.round(refused);
    assert_eq!(sample.state, ConnectionState::Uncertain);
    assert!(sample.outages.is_empty());
    assert_eq!(
        sample.latency_millis.reason().map(|reason| reason.kind),
        Some(UnavailableKind::PermissionDenied)
    );
}

#[test]
fn a_mistyped_target_does_not_stop_the_others() {
    let mut harness = Harness::new();
    harness.settings.set(QualitySettings {
        enabled: true,
        targets: vec!["https://a.example/".to_owned(), TARGETS[0].to_owned()],
        ..QualitySettings::default()
    });
    let sample = harness.round(Broken::default());
    assert_eq!(sample.state, ConnectionState::Online);
    assert!(sample.targets[0].latency_millis.reason().is_some());
    assert_eq!(sample.latency_millis, Reading::Available(20.0));
}

#[test]
fn the_number_of_targets_is_limited() {
    let mut harness = Harness::new();
    harness.settings.set(QualitySettings {
        enabled: true,
        targets: (1..=20).map(|host| format!("198.51.100.{host}")).collect(),
        ..QualitySettings::default()
    });
    let sample = harness.round(Broken::default());
    assert_eq!(sample.targets.len(), QualitySettings::MAX_TARGETS);
}

#[test]
fn checks_pause_during_a_speed_test_without_ending_the_uptime() {
    let mut harness = Harness::new();
    let before = harness.round(Broken::default());
    let sent = harness.network.sent.load(Ordering::SeqCst);

    harness.collector.test_running.set(true);
    // Longer than the time after which missing rounds count as a gap in monitoring.
    for _ in 0..12 {
        let paused = harness.round(Broken::default());
        assert!(paused.explanation.contains("speed test"));
    }
    assert_eq!(harness.network.sent.load(Ordering::SeqCst), sent);

    harness.collector.test_running.set(false);
    let after = harness.round(Broken::default());
    assert_eq!(after.up_since, before.up_since);
    assert!(!after.explanation.contains("speed test"));
}

#[test]
fn a_target_that_loses_whole_rounds_shows_its_loss() {
    let one_down = Broken {
        first_target: true,
        ..Broken::default()
    };
    let mut harness = Harness::new();
    harness.round(Broken::default());
    let half = harness.round(one_down);
    assert_eq!(half.targets[0].loss_percent, Reading::Available(50.0));
    assert_eq!(half.targets[1].loss_percent, Reading::Available(0.0));

    let mut last = half;
    for _ in 0..LOSS_ROUNDS {
        last = harness.round(one_down);
    }
    assert_ne!(
        last.targets[0].loss_percent,
        Reading::Available(0.0),
        "nothing has answered for {LOSS_ROUNDS} rounds"
    );
    assert_eq!(
        last.loss_percent,
        Reading::Available(0.0),
        "the connection itself lost nothing"
    );
}

#[test]
fn a_slow_connection_is_not_an_outage() {
    let mut harness = Harness::new();
    let slow = Broken {
        delay: Duration::from_millis(1000),
        ..Broken::default()
    };
    harness.round(slow);
    let sample = harness.round(slow);
    assert_eq!(sample.state, ConnectionState::Online);
    assert_eq!(sample.loss_percent, Reading::Available(0.0));
    assert!(sample.dns_millis.value().is_some());
}

#[test]
fn a_slow_name_lookup_is_not_a_lost_probe() {
    let mut harness = Harness::new();
    harness.settings.set(QualitySettings {
        enabled: true,
        targets: vec!["a.example".to_owned(), "b.example".to_owned()],
        ..QualitySettings::default()
    });
    let slow = Broken {
        delay: Duration::from_millis(1000),
        ..Broken::default()
    };
    harness.round(Broken::default());
    harness.round(slow);
    let sample = harness.round(slow);
    assert_eq!(sample.loss_percent, Reading::Available(0.0));
    assert!(sample.outages.is_empty(), "{:?}", sample.outages);
}
