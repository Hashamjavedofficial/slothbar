//! Moves and deletes random history, and checks that no byte is lost, doubled or kept.

use std::time::Duration;

use proptest::prelude::*;
use slothbar_core::sample::InterfaceKind;
use slothbar_core::usage::Retention;
use slothbar_core::{SessionId, SourceId};
use slothbar_storage::{DeleteScope, History, Recorder, TrafficMinute};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// 1 June 2027.
const NOW: i64 = 1_811_808_000_000;

fn row(moment: i64, received: u64) -> TrafficMinute {
    TrafficMinute {
        session: SessionId(1),
        source: SourceId::new("wifi"),
        name: "Wi-Fi".to_owned(),
        kind: InterfaceKind::WiFi,
        minute: moment.div_euclid(MINUTE),
        received,
        transmitted: 0,
        observed: Duration::from_secs(60),
        peak_received: 1.0,
        peak_transmitted: 0.0,
    }
}

fn received(history: &History) -> u64 {
    history
        .traffic_totals(i64::MIN, i64::MAX)
        .expect("queries")
        .iter()
        .map(|total| total.received)
        .sum()
}

/// The same rows go through every level in many small steps, also with the clock set back.
#[test]
fn maintenance_can_run_at_any_time_and_any_number_of_times() {
    let mut history = History::in_memory().expect("opens");
    let rows: Vec<_> = (0..3000)
        .map(|index| {
            row(
                NOW - 1000 * DAY + index * 11 * 60 * MINUTE,
                1 + index.unsigned_abs(),
            )
        })
        .collect();
    history.write_minutes(&rows).expect("writes");
    let mut expected = received(&history);
    for days in (0..1200).step_by(37).chain([0, 5, 400]) {
        history
            .maintain(NOW - 1000 * DAY + days * DAY, Retention::default())
            .expect("maintains");
        // A row can come late, after its hour or day was moved.
        let late = 100 * DAY + days * 7 * MINUTE;
        history
            .write_minutes(&[row(NOW - 1000 * DAY + late, 1_000_000)])
            .expect("writes");
        expected += 1_000_000;
        assert_eq!(received(&history), expected, "after {days} days");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The user confirms the number in the preview, so the deletion must remove exactly that.
    #[test]
    fn a_deletion_removes_what_its_preview_says(
        minutes in prop::collection::btree_map(0_i64..900 * 1440, 1_u64..1 << 40, 1..80),
        near in any::<prop::sample::Index>(),
        offset in prop_oneof![-MINUTE..MINUTE, -60 * MINUTE..60 * MINUTE, -DAY..DAY],
        aged in 0_i64..900,
        scope in 0..8,
    ) {
        let rows: Vec<_> = minutes
            .iter()
            .map(|(minute, bytes)| TrafficMinute {
                source: SourceId::new(if minute % 3 == 0 { "lan" } else { "wifi" }),
                ..row(NOW + minute * MINUTE, *bytes)
            })
            .collect();
        let mut history = History::in_memory().expect("opens");
        history.write_minutes(&rows).expect("writes");
        history.maintain(NOW + aged * DAY, Retention::default()).expect("maintains");
        let before = received(&history);
        prop_assert_eq!(before, minutes.values().sum::<u64>());
        let scope = match scope {
            0 => DeleteScope::Everything,
            1 => DeleteScope::Source(SourceId::new("lan")),
            2 => DeleteScope::Applications,
            _ => DeleteScope::Before(rows[near.index(rows.len())].minute * MINUTE + offset),
        };
        let preview = history.preview_deletion(scope.clone()).expect("counts");
        let recorder = Recorder::new(history, SessionId(1));
        recorder.delete(&scope).expect("deletes");
        prop_assert_eq!(before - recorder.with_history(received), preview.traffic_bytes);
    }
}
