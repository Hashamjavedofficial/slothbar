//! Tries to make the network collector count bytes that never moved, or show a speed that no
//! adapter reached.

use std::collections::VecDeque;
use std::time::Duration;

use proptest::prelude::*;
use slothbar_core::sample::{InterfaceKind, NetworkSample};
use slothbar_core::settings::InterfaceSelection;
use slothbar_core::{
    Clock, CollectorError, CounterStep, GapReason, ManualClock, Reading, SourceId,
};
use slothbar_network::{InterfaceCounters, InterfaceSource, NetworkCollector, SharedSelection};

/// The fastest that any adapter in these tests moves data, in bytes per second.
const LINE_RATE: u64 = 125_000_000;

struct Replay(VecDeque<Vec<InterfaceCounters>>);

impl InterfaceSource for Replay {
    fn read(&mut self) -> Result<Vec<InterfaceCounters>, CollectorError> {
        self.0
            .pop_front()
            .ok_or_else(|| CollectorError::Failed("the replay ended".to_owned()))
    }
}

fn adapter(id: &str, kind: InterfaceKind, received: u64) -> InterfaceCounters {
    InterfaceCounters {
        id: SourceId::new(id),
        name: "Ethernet".to_owned(),
        kind,
        connected: Reading::Available(true),
        default_route: Some(kind == InterfaceKind::Ethernet),
        received,
        transmitted: received / 7,
    }
}

/// Feeds `frames` to a collector. Each comes with the time that passes before it, and with the
/// extra time that only the wall clock sees, as during sleep.
fn replay(
    frames: Vec<(Duration, Duration, Vec<InterfaceCounters>)>,
    selection: InterfaceSelection,
) -> Vec<NetworkSample> {
    let clock = ManualClock::new(1_700_000_000_000);
    let shared = SharedSelection::default();
    shared.set(selection);
    let source = Replay(frames.iter().map(|(_, _, frame)| frame.clone()).collect());
    let mut collector = NetworkCollector::with_source(source, shared);
    frames
        .iter()
        .map(|(awake, asleep, _)| {
            clock.advance(*awake);
            let wall = clock.now().unix_millis + i64::try_from(asleep.as_millis()).expect("small");
            clock.set_wall(wall);
            collector.sample(clock.now()).expect("replays")
        })
        .collect()
}

fn amount(step: CounterStep) -> u64 {
    match step {
        CounterStep::Delta { amount, .. } => amount,
        _ => 0,
    }
}

fn second(frame: Vec<InterfaceCounters>) -> (Duration, Duration, Vec<InterfaceCounters>) {
    (Duration::from_secs(1), Duration::ZERO, frame)
}

/// What happens to the adapter before a sample.
#[derive(Clone, Debug)]
enum Event {
    Nothing,
    DriverRestart,
    /// Another device takes over the display name.
    Replaced,
    Unplugged,
    Sleep(u64),
}

fn event() -> impl Strategy<Value = Event> {
    prop_oneof![
        8 => Just(Event::Nothing),
        1 => Just(Event::DriverRestart),
        1 => Just(Event::Replaced),
        1 => Just(Event::Unplugged),
        1 => (1_u64..100_000).prop_map(Event::Sleep),
    ]
}

/// Written out, so that a mistake in the code under test is not repeated here.
fn is_hardware(kind: InterfaceKind) -> bool {
    use InterfaceKind::{Ethernet, Mobile, WiFi};
    [Ethernet, WiFi, Mobile].contains(&kind)
}

proptest! {
    #[test]
    fn no_event_invents_bytes_or_speed(
        steps in prop::collection::vec((event(), 1_u64..70_000, 0_u64..=LINE_RATE), 2..60),
        start in 0_u64..1 << 50,
    ) {
        let (mut device, mut counter) = (0, start);
        let mut frames = Vec::new();
        // The bytes that really moved before each sample, whether all of them can be counted, and
        // whether too much time passed to trust the difference.
        let mut moved = Vec::new();
        for (event, millis, speed) in steps {
            let bytes = speed * millis / 1000;
            let (mut asleep, mut present) = (0, true);
            match event {
                Event::Nothing => {}
                Event::DriverRestart => counter = 0,
                Event::Replaced => {
                    device += 1;
                    counter = start / 3;
                }
                Event::Unplugged => present = false,
                Event::Sleep(more) => asleep = more,
            }
            counter += bytes;
            let clean = matches!(event, Event::Nothing) && millis <= 60_000;
            let after_absence = frames.last().is_none_or(
                |(_, _, frame): &(Duration, Duration, Vec<InterfaceCounters>)| frame.is_empty(),
            );
            let too_long = millis + asleep > 60_000 && !after_absence && present;
            let same_device = !matches!(event, Event::Replaced);
            moved.push((bytes, clean && !after_absence, too_long && same_device));
            frames.push((
                Duration::from_millis(millis),
                Duration::from_millis(asleep),
                if present {
                    vec![adapter(&format!("device-{device}"), InterfaceKind::Ethernet, counter)]
                } else {
                    Vec::new()
                },
            ));
        }
        let samples = replay(frames, InterfaceSelection::Automatic);
        for (sample, (bytes, countable, too_long)) in samples.iter().zip(moved) {
            if too_long {
                let step = sample.interfaces[0].received;
                let gap = matches!(step, CounterStep::Gap { reason: GapReason::TooLong, .. });
                prop_assert!(gap, "{:?}", step);
                prop_assert!(sample.selected_rate().value().is_none());
            }
            let counted: u64 = sample.interfaces.iter().map(|i| amount(i.received)).sum();
            prop_assert!(counted <= bytes, "counted {} of {} bytes", counted, bytes);
            if countable {
                prop_assert_eq!(counted, bytes);
            }
            if let Reading::Available(rate) = sample.selected_rate() {
                prop_assert!(rate.received <= LINE_RATE as f64 * 1.000_001, "{:?}", rate);
            }
        }
    }

    #[test]
    fn automatic_selection_never_mixes_a_copy_with_the_original(
        adapters in prop::collection::vec((0_usize..7, any::<bool>(), any::<bool>()), 1..12),
        excluded in 0_usize..12,
    ) {
        use InterfaceKind::{Ethernet, Loopback, Mobile, Unknown, Virtual, Vpn, WiFi};
        let kinds = [Ethernet, WiFi, Mobile, Vpn, Virtual, Loopback, Unknown];
        let frame: Vec<_> = adapters
            .iter()
            .enumerate()
            .map(|(index, (kind, connected, routed))| InterfaceCounters {
                connected: Reading::Available(*connected),
                default_route: Some(*routed),
                ..adapter(&index.to_string(), kinds[*kind], 0)
            })
            .collect();
        let excluded = SourceId::new(excluded.to_string());
        for (choice, barred) in [
            (InterfaceSelection::Automatic, None),
            (InterfaceSelection::Except(vec![excluded.clone()]), Some(&excluded)),
        ] {
            let samples = replay(vec![second(frame.clone())], choice);
            let chosen: Vec<_> = samples[0]
                .interfaces
                .iter()
                .filter(|i| samples[0].selection.ids.contains(&i.id))
                .collect();
            let physical = chosen.iter().filter(|i| is_hardware(i.kind)).count();
            prop_assert!(physical == 0 || physical == chosen.len(), "{:?}", chosen);
            for interface in &chosen {
                prop_assert!(interface.kind != Loopback);
                prop_assert_eq!(interface.connected.value(), Some(&true));
                prop_assert!(Some(&interface.id) != barred);
            }
            let available = samples[0].interfaces.iter().any(|i| {
                is_hardware(i.kind) && i.connected.value() == Some(&true) && Some(&i.id) != barred
            });
            prop_assert!(!available || physical > 0, "a connected adapter was left out");
        }
    }
}

#[test]
fn six_million_bytes_in_one_and_a_half_seconds_reach_the_headline_as_32_megabits() {
    let samples = replay(
        vec![
            second(vec![adapter("a", InterfaceKind::Ethernet, 1 << 40)]),
            (
                Duration::from_millis(1500),
                Duration::ZERO,
                vec![adapter("a", InterfaceKind::Ethernet, (1 << 40) + 6_000_000)],
            ),
        ],
        InterfaceSelection::Automatic,
    );
    let rate = *samples[1].selected_rate().value().expect("has a rate");
    let text = slothbar_core::units::UnitFormat::default().rate(rate.received);
    assert_eq!(text, "32.0 Mbps");
}

#[test]
fn a_vpn_that_reconnects_changes_neither_the_headline_nor_the_count() {
    let cable = |bytes| adapter("cable", InterfaceKind::Ethernet, bytes);
    let tunnel = |id, bytes| InterfaceCounters {
        default_route: Some(true),
        ..adapter(id, InterfaceKind::Vpn, bytes)
    };
    let samples = replay(
        vec![
            second(vec![cable(0), tunnel("vpn", 0)]),
            second(vec![cable(1_000_000), tunnel("vpn", 950_000)]),
            second(vec![cable(2_000_000)]),
            // The same tunnel returns, and its counter began again.
            second(vec![cable(3_000_000), tunnel("vpn", 400_000)]),
            second(vec![cable(4_000_000), tunnel("vpn", 1_350_000)]),
        ],
        InterfaceSelection::Automatic,
    );
    for sample in &samples[1..] {
        let rate = sample.selected_rate().value().map(|rate| rate.received);
        assert_eq!(rate, Some(1_000_000.0));
    }
    let tunnel = |index: usize| {
        let sample: &NetworkSample = &samples[index];
        let tunnel = sample.interfaces.iter().find(|i| i.id.as_str() == "vpn");
        tunnel.map(|tunnel| tunnel.received)
    };
    assert_eq!(tunnel(2), None);
    assert_eq!(tunnel(3), Some(CounterStep::Baseline));
    assert_eq!(tunnel(4).map(amount), Some(950_000));
}
