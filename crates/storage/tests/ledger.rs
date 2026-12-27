//! Tries to lose or duplicate traffic between the collector and the database.

use std::time::Duration;

use proptest::prelude::*;
use slothbar_core::sample::{InterfaceKind, InterfaceSample, NetworkSample, ResolvedSelection};
use slothbar_core::{
    CounterStep, GapReason, ObservationSink, Reading, SessionId, SourceId, Timestamp, Topic, Update,
};
use slothbar_storage::{History, Recorder};

fn update(wall: i64, monotonic: Duration, steps: &[CounterStep]) -> Update {
    let interfaces = steps
        .iter()
        .enumerate()
        .map(|(index, step)| InterfaceSample {
            id: SourceId::new(format!("adapter-{index}")),
            name: "Ethernet".to_owned(),
            kind: InterfaceKind::Ethernet,
            connected: Reading::Available(true),
            connected_since: Reading::pending(),
            received_total: u64::MAX,
            transmitted_total: u64::MAX,
            received: *step,
            transmitted: *step,
        });
    Update {
        topic: Topic::Network,
        at: Timestamp {
            unix_millis: wall,
            monotonic,
        },
        took: Duration::ZERO,
        result: Ok(NetworkSample {
            interfaces: interfaces.collect(),
            selection: ResolvedSelection::default(),
        }
        .into()),
    }
}

fn step() -> impl Strategy<Value = CounterStep> {
    prop_oneof![
        // The recorder drops anything faster than a terabyte per second as a driver error.
        8 => (0_u64..=1_000_000_000_000).prop_map(|amount| CounterStep::Delta {
            amount,
            elapsed: Duration::from_secs(1),
        }),
        1 => Just(CounterStep::Baseline),
        1 => Just(CounterStep::NoElapsedTime),
        1 => Just(CounterStep::Gap {
            reason: GapReason::Reset,
            elapsed: Duration::from_secs(1),
        }),
    ]
}

#[derive(Clone, Copy, Debug)]
enum Between {
    Nothing,
    Flush,
    /// The program ends and starts again.
    Restart,
    /// Somebody or a time server sets the clock, by this many seconds.
    SetClock(i64),
}

fn between() -> impl Strategy<Value = Between> {
    prop_oneof![
        8 => Just(Between::Nothing),
        1 => Just(Between::Flush),
        1 => Just(Between::Restart),
        1 => (-7200_i64..7200).prop_map(Between::SetClock),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn the_database_holds_exactly_the_counted_bytes(
        rounds in prop::collection::vec(
            (between(), 1_i64..40, prop::collection::vec(step(), 1..4)),
            1..60,
        ),
    ) {
        let directory = tempfile::tempdir().expect("creates a directory");
        let path = directory.path().join("history.db");
        let open = |session| {
            Recorder::new(History::open(&path).expect("opens"), SessionId(session))
        };
        let (mut wall, mut monotonic) = (1_700_000_000_000_i64, Duration::ZERO);
        let mut session = wall;
        let mut recorder = open(session);
        let mut expected = [0_u64; 3];
        for (between, seconds, steps) in rounds {
            match between {
                Between::Nothing => {}
                Between::Flush => recorder.flush().expect("writes"),
                Between::Restart => {
                    recorder.flush().expect("writes");
                    drop(recorder);
                    session += 1_000;
                    recorder = open(session);
                }
                Between::SetClock(by) => wall += by * 1000,
            }
            wall += seconds * 1000;
            monotonic += Duration::from_secs(seconds.unsigned_abs());
            recorder.observe(&update(wall, monotonic, &steps)).expect("records");
            for (total, step) in expected.iter_mut().zip(&steps) {
                if let CounterStep::Delta { amount, .. } = step {
                    *total += amount;
                }
            }
        }
        recorder.flush().expect("writes");
        recorder.flush().expect("writes again");
        for (index, expected) in expected.into_iter().enumerate() {
            let id = SourceId::new(format!("adapter-{index}"));
            let stored = recorder
                .with_history(|history| history.traffic_total(&id, i64::MIN, i64::MAX))
                .expect("reads");
            prop_assert_eq!(stored, (expected, expected));
        }
    }
}

#[test]
fn an_impossible_speed_is_not_counted() {
    let mut recorder = Recorder::new(History::in_memory().expect("opens"), SessionId(1));
    let delta = |amount| CounterStep::Delta {
        amount,
        elapsed: Duration::from_secs(1),
    };
    let steps = [delta(1_000_000_000_001), delta(1_000)];
    recorder
        .observe(&update(1_700_000_000_000, Duration::from_secs(1), &steps))
        .expect("records");
    recorder.flush().expect("writes");
    let stored = |id| {
        recorder
            .with_history(|history| history.traffic_total(&SourceId::new(id), i64::MIN, i64::MAX))
            .expect("reads")
    };
    assert_eq!(stored("adapter-0"), (0, 0));
    assert_eq!(stored("adapter-1"), (1_000, 1_000));
}
