//! Months of random use with restarts, breaks and wrong dates, checked against what may expire.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use proptest::prelude::*;
use slothbar_core::sample::{
    InterfaceKind, InterfaceSample, NetworkSample, ProcessKey, ProcessSample, ProcessTable,
    ResolvedSelection,
};
use slothbar_core::usage::Retention;
use slothbar_core::{
    CounterStep, ObservationSink, Payload, Reading, SessionId, SourceId, Timestamp, Topic, Update,
};
use slothbar_storage::{DeleteScope, DeletionPreview, History, Recorder, RecorderOptions};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// 1 June 2027.
const NOW: i64 = 1_811_808_000_000;
/// Traffic is kept for this many days, and application history for [`APPLICATION_DAYS`].
const TRAFFIC_DAYS: i64 = 40;
const APPLICATION_DAYS: i64 = 7;

/// One start of the program that lasts long enough for exactly one cleanup.
#[derive(Clone, Debug)]
struct Session {
    /// Minutes between the start of the session before and this one.
    after: i64,
    length: i64,
    /// How many days the clock is off for the whole session.
    wrong_by: Option<i64>,
}

fn sessions(wrong: bool) -> impl Strategy<Value = Vec<Session>> {
    let after = prop_oneof![
        4 => 60..2 * 24 * 60_i64,
        2 => 2 * 24 * 60..12 * 24 * 60_i64,
        1 => 12 * 24 * 60..59 * 24 * 60_i64,
    ];
    // Few different dates, so that the clock is often wrong by the same twice in a row.
    let wrong_by = if wrong {
        prop_oneof![
            3 => Just(None),
            1 => proptest::sample::select(vec![-3_000, 500, 8_000]).prop_map(Some),
        ]
        .boxed()
    } else {
        Just(None).boxed()
    };
    let session = (after, 12..55_i64, wrong_by).prop_map(|(after, length, wrong_by)| Session {
        after,
        length,
        wrong_by,
    });
    proptest::collection::vec(session, 1..40)
}

fn update(topic: Topic, wall: i64, minute: i64, payload: impl Into<Payload>) -> Update {
    Update {
        topic,
        at: Timestamp {
            unix_millis: wall,
            monotonic: Duration::from_secs(60 * minute.unsigned_abs()),
        },
        took: Duration::ZERO,
        result: Ok(payload.into()),
    }
}

/// Uses the computer from `wall` on, and measures 7 bytes a minute on the adapter `source`.
fn record(path: &Path, number: i64, source: &str, wall: i64, minutes: i64) {
    let options = RecorderOptions {
        disk_health: false,
        applications: true,
        disk_use: false,
        retention: Retention {
            minute_days: 20,
            hour_days: 30,
            day_days: TRAFFIC_DAYS.try_into().expect("fits"),
            application_days: APPLICATION_DAYS.try_into().expect("fits"),
            ..Retention::default()
        },
    };
    let history = History::open(path).expect("opens");
    let mut recorder = Recorder::with_options(history, SessionId(number), options, || None);
    for minute in 0..minutes {
        let at = wall + minute * MINUTE;
        let traffic = NetworkSample {
            interfaces: vec![InterfaceSample {
                id: SourceId::new(source),
                name: "Ethernet".to_owned(),
                kind: InterfaceKind::Ethernet,
                connected: Reading::Available(true),
                connected_since: Reading::unsupported(),
                received_total: 0,
                transmitted_total: 0,
                received: CounterStep::Delta {
                    amount: 7,
                    elapsed: Duration::from_secs(1),
                },
                transmitted: CounterStep::Baseline,
            }],
            selection: ResolvedSelection::default(),
        };
        let programs = ProcessTable {
            processes: vec![ProcessSample {
                key: ProcessKey { pid: 1, start: 1 },
                name: "editor".into(),
                ..ProcessSample::default()
            }],
        };
        recorder
            .observe(&update(Topic::Processes, at, minute, programs))
            .expect("records");
        recorder
            .observe(&update(Topic::Network, at, minute, traffic))
            .expect("records");
    }
    recorder.flush().expect("writes");
}

fn before(path: &Path, moment: i64) -> DeletionPreview {
    History::open(path)
        .expect("opens")
        .preview_deletion(DeleteScope::Before(moment))
        .expect("counts")
}

fn received(path: &Path, from: i64, until: i64) -> u64 {
    History::open(path)
        .expect("opens")
        .traffic_total(
            &SourceId::new("lan"),
            from.div_euclid(MINUTE),
            until.div_euclid(MINUTE),
        )
        .expect("reads")
        .0
}

fn midnight(moment: i64) -> i64 {
    moment.div_euclid(DAY) * DAY
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// With a correct clock, traffic goes by the third day of use, and applications at once.
    #[test]
    fn history_goes_on_time_however_rarely_the_computer_is_used(sessions in sessions(false)) {
        let folder = tempfile::tempdir().expect("creates");
        let path = folder.path().join("history.db");
        let mut start = NOW;
        let mut cleanups = BTreeSet::new();
        for (number, session) in (1..).zip(&sessions) {
            start += session.after * MINUTE;
            record(&path, number, "lan", start, session.length);
            let cleanup = midnight(start + 10 * MINUTE);
            cleanups.insert(cleanup);

            let applications = before(&path, cleanup - APPLICATION_DAYS * DAY).application_rows;
            prop_assert_eq!(applications, 0, "applications stayed after session {}", number);
            if let Some(third) = cleanups.iter().rev().nth(2) {
                let rows = before(&path, third - TRAFFIC_DAYS * DAY).traffic_rows;
                prop_assert_eq!(rows, 0, "traffic stayed after session {}", number);
            }
        }
    }

    /// Dates far away on fewer than three days in a row never cost traffic that is not old yet.
    #[test]
    fn a_date_that_is_wrong_now_and_then_costs_no_recent_traffic(sessions in sessions(true)) {
        let folder = tempfile::tempdir().expect("creates");
        let path = folder.path().join("history.db");
        let mut start = NOW;
        let mut recorded = Vec::new();
        let mut wrong_in_a_row = 0;
        for (number, session) in (1..).zip(&sessions) {
            start += session.after * MINUTE;
            let wrong_by = session.wrong_by.filter(|_| wrong_in_a_row < 2);
            wrong_in_a_row = if wrong_by.is_some() { wrong_in_a_row + 1 } else { 0 };
            if let Some(days) = wrong_by {
                record(&path, number, "elsewhere", start + days * DAY, session.length);
            } else {
                record(&path, number, "lan", start, session.length);
                recorded.push((start, session.length));
            }

            let oldest = midnight(start) - (TRAFFIC_DAYS - 1) * DAY;
            let expected: usize = recorded
                .iter()
                .flat_map(|(start, length)| (0..*length).map(move |minute| start + minute * MINUTE))
                .filter(|at| *at >= oldest)
                .count();
            let today = midnight(start) + 2 * DAY;
            let found = received(&path, oldest, today);
            prop_assert_eq!(found, 7 * expected as u64, "after session {}", number);
        }
    }
}
