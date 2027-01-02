use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use proptest::prelude::*;
use rusqlite::Connection;
use slothbar_core::layout::Metric;
use slothbar_core::sample::{
    ConnectionState, CpuSample, GpuDevice, GpuSample, InterfaceKind, InterfaceSample,
    NetworkSample, Outage, OutageEnd, ProcessKey, ProcessSample, ProcessTable, QualitySample,
    ResolvedSelection,
};
use slothbar_core::speed::{SpeedTestResult, SpeedTestTrigger};
use slothbar_core::usage::Retention;
use slothbar_core::{
    CounterStep, ObservationSink, Payload, Reading, SessionId, SourceId, Timestamp, Update, Uptime,
};
use slothbar_notifications::{AlertKey, Ledger};
use tempfile::TempDir;

use crate::{
    DeleteScope, History, MetricKey, Recorder, RecorderOptions, SpanKind, StorageError,
    TrafficMinute, recovery, schema,
};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
const ALL: (i64, i64) = (i64::MIN, i64::MAX);

fn folder() -> (TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().expect("creates a directory");
    let path = directory.path().join("history.db");
    (directory, path)
}

fn at(second: i64) -> Timestamp {
    Timestamp {
        unix_millis: second * 1000,
        monotonic: Duration::from_secs(u64::try_from(second).expect("positive")),
    }
}

fn update(at: Timestamp, payload: impl Into<Payload>) -> Update {
    let payload = payload.into();
    Update {
        topic: payload.topic(),
        at,
        took: Duration::ZERO,
        result: Ok(payload),
    }
}

fn adapter(name: &str, connected: bool, bytes: u64) -> InterfaceSample {
    let step = CounterStep::Delta {
        amount: bytes,
        elapsed: Duration::from_secs(1),
    };
    InterfaceSample {
        id: SourceId::new(name),
        name: name.to_owned(),
        kind: InterfaceKind::Ethernet,
        connected: Reading::Available(connected),
        connected_since: Reading::unsupported(),
        received_total: 0,
        transmitted_total: 0,
        received: step,
        transmitted: CounterStep::Baseline,
    }
}

fn network(second: i64, bytes: u64) -> Update {
    update(
        at(second),
        NetworkSample {
            interfaces: vec![adapter("a", true, bytes)],
            selection: ResolvedSelection::default(),
        },
    )
}

fn cpu(second: i64, percent: f32) -> Update {
    update(
        at(second),
        CpuSample {
            utilization: Reading::Available(percent),
            ..CpuSample::default()
        },
    )
}

fn processes(second: i64, running: &[(u32, u64, &str, f32)]) -> Update {
    let processes = running
        .iter()
        .map(|(pid, start, name, cpu)| ProcessSample {
            key: ProcessKey {
                pid: *pid,
                start: *start,
            },
            started_at: Some(1_000 + start),
            name: Arc::from(*name),
            cpu: Reading::Available(*cpu),
            memory: 1000,
            ..ProcessSample::default()
        })
        .collect();
    update(at(second), ProcessTable { processes })
}

fn row(source: &str, minute: i64, received: u64) -> TrafficMinute {
    TrafficMinute {
        session: SessionId(1),
        source: SourceId::new(source),
        name: source.to_owned(),
        kind: InterfaceKind::Ethernet,
        minute,
        received,
        transmitted: received / 3,
        observed: Duration::from_secs(60),
        peak_received: received as f64,
        peak_transmitted: 0.0,
    }
}

fn received(history: &History, from: i64, to: i64) -> u64 {
    history
        .traffic_totals(from, to)
        .expect("queries")
        .iter()
        .map(|total| total.received)
        .sum()
}

fn recorded(recorder: &Recorder) -> u64 {
    recorder.with_history(|history| received(history, ALL.0, ALL.1))
}

fn recorder(path: &Path, session: i64) -> Recorder {
    Recorder::new(History::open(path).expect("opens"), SessionId(session))
}

fn with_applications(history: History) -> Recorder {
    let options = RecorderOptions {
        applications: true,
        ..RecorderOptions::default()
    };
    Recorder::with_options(history, SessionId(1), options, || None)
}

fn count(history: &History, table: &str) -> i64 {
    history
        .connection
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("counts")
}

// Recording

#[test]
fn every_byte_is_stored_once_across_minutes_and_repeated_flushes() {
    let mut recorder = Recorder::new(History::in_memory().expect("opens"), SessionId(1));
    for second in 0..150 {
        recorder.observe(&network(second, 7)).expect("records");
        if second % 40 == 0 {
            recorder.flush().expect("writes");
        }
    }
    recorder.flush().expect("writes");
    recorder.flush().expect("writes");
    assert_eq!(recorded(&recorder), 150 * 7);
    assert_eq!(recorder.session_traffic()[0].received, 150 * 7);
}

#[test]
fn setting_the_clock_back_does_not_overwrite_a_written_minute() {
    let mut recorder = Recorder::new(History::in_memory().expect("opens"), SessionId(1));
    for second in [10, 70, 130, 10, 70, 130] {
        recorder.observe(&network(second, 100)).expect("records");
    }
    recorder.flush().expect("writes");
    assert_eq!(recorded(&recorder), 600);
}

#[test]
fn setting_the_clock_back_in_the_first_minute_does_not_stop_saving() {
    // At sign-in the clock is often corrected by hours, before the first minute was written.
    let mut recorder = Recorder::new(History::in_memory().expect("opens"), SessionId(1));
    for second in [18_010, 18_020, 30, 90, 150] {
        recorder.observe(&network(second, 100)).expect("records");
    }
    // Only the running minute may still be in memory.
    assert_eq!(recorded(&recorder), 400);
}

#[test]
fn a_slow_collector_can_still_add_to_the_previous_minute() {
    let mut recorder = Recorder::new(History::in_memory().expect("opens"), SessionId(1));
    recorder.observe(&network(58, 100)).expect("records");
    recorder.observe(&cpu(60, 1.0)).expect("records");
    recorder.observe(&network(59, 100)).expect("records");
    recorder.observe(&network(61, 100)).expect("records");
    recorder.flush().expect("writes");
    assert_eq!(recorded(&recorder), 300);
    recorder.with_history(|history| {
        assert_eq!(received(history, 0, MINUTE), 200);
        assert_eq!(count(history, "traffic_minute"), 2);
    });
}

#[test]
fn a_restart_within_the_same_minute_adds_to_the_earlier_session() {
    let (_directory, path) = folder();
    for session in 1..=2 {
        let mut recorder = recorder(&path, session);
        recorder.observe(&network(5, 100)).expect("records");
        recorder.flush().expect("writes");
    }
    assert_eq!(recorded(&recorder(&path, 3)), 200);
}

#[test]
fn idle_disconnected_adapters_and_impossible_rates_are_not_stored() {
    let mut recorder = Recorder::new(History::in_memory().expect("opens"), SessionId(1));
    let sample = NetworkSample {
        interfaces: vec![
            adapter("unplugged", false, 0),
            adapter("broken driver", true, u64::MAX),
            adapter("idle", true, 0),
        ],
        selection: ResolvedSelection::default(),
    };
    recorder.observe(&update(at(1), sample)).expect("records");
    recorder.flush().expect("writes");
    let totals = recorder.with_history(|history| history.traffic_totals(ALL.0, ALL.1));
    let totals = totals.expect("queries");
    assert_eq!(totals.len(), 1);
    assert_eq!((totals[0].name.as_str(), totals[0].received), ("idle", 0));
}

#[test]
fn a_full_disk_is_reported_until_it_works_again_and_loses_nothing() {
    let (_directory, path) = folder();
    let mut recorder = recorder(&path, 1);
    let limit = |pages: i64| {
        recorder.with_history(|history| {
            history
                .connection
                .query_row(&format!("PRAGMA max_page_count = {pages}"), [], |row| {
                    row.get::<_, i64>(0)
                })
                .expect("sets a limit")
        })
    };
    let pages = limit(1);
    let mut sink = recorder.clone();
    let mut failures = 0;
    for second in 0..3600 {
        let name = format!("adapter {second}");
        let sample = NetworkSample {
            interfaces: vec![adapter(&name, true, 10)],
            selection: ResolvedSelection::default(),
        };
        failures += i32::from(sink.observe(&update(at(second), sample)).is_err());
    }
    assert!(failures > 600, "the error must stay visible: {failures}");
    let before = recorded(&recorder);
    limit(pages + 10_000);
    recorder.flush().expect("writes again");
    assert!(before < 36_000);
    assert_eq!(recorded(&recorder), 36_000);
    recorder
        .observe(&network(3600, 0))
        .expect("no longer fails");
    recorder
        .observe(&network(3660, 0))
        .expect("no longer fails");
}

#[test]
fn metrics_keep_a_time_weighted_average_and_their_extremes() {
    let mut recorder = Recorder::new(History::in_memory().expect("opens"), SessionId(1));
    // 1 second at 100% and 4 seconds at 0%, after a first value with no duration.
    for (second, percent) in [(0, 50.0), (1, 100.0), (5, 0.0)] {
        recorder.observe(&cpu(second, percent)).expect("records");
    }
    // A gap is not averaged over.
    recorder.observe(&cpu(600, 80.0)).expect("records");
    recorder.observe(&cpu(601, 40.0)).expect("records");
    recorder.flush().expect("writes");
    let points = recorder
        .with_history(|history| history.metric_series(Metric::Cpu, 0, DAY, MINUTE))
        .expect("queries");
    assert_eq!(points.len(), 2);
    assert_eq!(
        (points[0].average, points[0].low, points[0].high),
        (20.0, 0.0, 100.0)
    );
    assert_eq!(points[0].observed, Duration::from_secs(5));
    assert_eq!((points[1].start, points[1].average), (600_000, 40.0));
}

#[test]
fn time_asleep_and_time_without_slothbar_are_told_apart() {
    let (_directory, path) = folder();
    let awake = Arc::new(AtomicU64::new(1000));
    let asleep = Arc::new(AtomicU64::new(0));
    let start = |session| {
        let (awake, asleep) = (Arc::clone(&awake), Arc::clone(&asleep));
        Recorder::with_options(
            History::open(&path).expect("opens"),
            SessionId(session),
            RecorderOptions::default(),
            move || {
                let awake = Duration::from_secs(awake.load(Ordering::SeqCst));
                let asleep = Duration::from_secs(asleep.load(Ordering::SeqCst));
                Some(Uptime {
                    awake,
                    total: awake + asleep,
                })
            },
        )
    };
    let mut first = start(1);
    for second in 0..30 {
        first.observe(&network(second, 1)).expect("records");
    }
    // Asleep for an hour while running.
    asleep.fetch_add(3601, Ordering::SeqCst);
    for second in 3630..3640 {
        first.observe(&network(second, 1)).expect("records");
    }
    first.flush().expect("writes");
    drop(first);
    // Not running for an hour, of which the computer slept for 40 minutes.
    awake.fetch_add(20 * 60, Ordering::SeqCst);
    let mut second = start(2);
    for second_of_day in 7239..7250 {
        second.observe(&network(second_of_day, 1)).expect("records");
    }
    second.flush().expect("writes");

    second.with_history(|history| {
        let lengths = |kind| -> Vec<i64> {
            history
                .spans(kind, 0, DAY)
                .expect("queries")
                .iter()
                .map(|span| (span.end - span.start) / 1000)
                .collect()
        };
        assert_eq!(lengths(SpanKind::Traffic), [29, 9, 10]);
        assert_eq!(lengths(SpanKind::Off), [3601, 40 * 60]);
    });
}

// Applications

#[test]
fn a_past_moment_lists_what_ran_then() {
    let mut recorder = with_applications(History::in_memory().expect("opens"));
    for second in 0..60 {
        let running = [(1, 5, "editor", 2.0), (2, 6, "game", 90.0)];
        recorder
            .observe(&processes(second, &running))
            .expect("records");
    }
    // The game exits, and its process ID is used again.
    for second in 60..200 {
        let running = [(1, 5, "editor", 2.0), (2, 70, "updater", 1.0)];
        recorder
            .observe(&processes(second, &running))
            .expect("records");
    }
    recorder.flush().expect("writes");
    recorder.with_history(|history| {
        let names = |moment| -> Vec<String> {
            let sample = history.activity_at(moment).expect("queries");
            let rows = sample.expect("was recorded").rows;
            rows.iter().map(|row| row.name.to_string()).collect()
        };
        assert_eq!(names(30_000), ["game", "editor"]);
        assert_eq!(names(90_000), ["editor", "updater"]);
        assert_eq!(history.activity_at(10 * MINUTE).expect("queries"), None);
        let game = history.process_history("game", 0, DAY).expect("queries");
        assert_eq!(game.len(), 1);
        assert_eq!(game[0].1.cpu, Some(90.0));
        assert_eq!(game[0].1.process.start, 6);
        assert_eq!(game[0].1.started_at, Some(1_006));
        assert_eq!(
            history
                .spans(SpanKind::Applications, 0, DAY)
                .expect("queries")
                .len(),
            1
        );
    });
}

#[test]
fn a_restart_of_the_computer_can_repeat_ids_and_start_stamps() {
    let mut recorder = with_applications(History::in_memory().expect("opens"));
    for (from, started_at) in [(0, 1_000), (600, 1_600)] {
        for second in from..from + 60 {
            let sample = ProcessSample {
                key: ProcessKey { pid: 1, start: 5 },
                started_at: Some(started_at),
                name: Arc::from("init"),
                cpu: Reading::Available(1.0),
                ..ProcessSample::default()
            };
            let processes = vec![sample];
            recorder
                .observe(&update(at(second), ProcessTable { processes }))
                .expect("records");
        }
    }
    recorder.flush().expect("writes");
    recorder.with_history(|history| {
        let found = history.process_history("init", 0, DAY).expect("queries");
        let started: Vec<_> = found.iter().map(|(_, row)| row.started_at).collect();
        assert_eq!(started, [Some(1_000), Some(1_600)]);
    });
}

#[test]
fn applications_are_only_saved_with_consent_and_expire_on_their_own() {
    let running = [(1, 5, "editor", 2.0)];
    let mut off = Recorder::new(History::in_memory().expect("opens"), SessionId(1));
    for second in 0..10 {
        off.observe(&processes(second, &running)).expect("records");
    }
    off.flush().expect("writes");
    off.with_history(|history| assert_eq!(count(history, "process"), 0));

    let mut on = with_applications(History::in_memory().expect("opens"));
    for second in 0..10 {
        on.observe(&processes(second, &running)).expect("records");
        on.observe(&network(second, 5)).expect("records");
    }
    on.flush().expect("writes");
    let mut state = on.state();
    state
        .history
        .maintain(5 * DAY, Retention::default())
        .expect("maintains");
    assert_eq!(count(&state.history, "process_minute"), 1);
    state
        .history
        .maintain(9 * DAY, Retention::default())
        .expect("maintains");
    for table in ["process", "process_minute", "process_minute_summary"] {
        assert_eq!(count(&state.history, table), 0, "{table}");
    }
    assert_eq!(received(&state.history, ALL.0, ALL.1), 50);
}

#[test]
fn a_minute_never_holds_more_than_the_busiest_processes() {
    let mut recorder = with_applications(History::in_memory().expect("opens"));
    let names: Vec<String> = (0..300).map(|index| format!("process {index}")).collect();
    let running: Vec<_> = (0..300_u32)
        .zip(&names)
        .map(|(pid, name)| (pid, 1, name.as_str(), pid as f32 / 1000.0))
        .collect();
    for second in 0..5 {
        recorder
            .observe(&processes(second, &running))
            .expect("records");
    }
    recorder.flush().expect("writes");
    let sample = recorder
        .with_history(|history| history.activity_at(0))
        .expect("queries")
        .expect("was recorded");
    assert_eq!(sample.rows.len(), 24);
    assert_eq!(sample.omitted.processes, 276);
    assert_eq!(&*sample.rows[0].name, "process 299");
    let listed: f32 = sample.rows.iter().filter_map(|row| row.cpu).sum();
    let all: f32 = running.iter().map(|process| process.3).sum();
    assert!((listed + sample.omitted.cpu - all).abs() < 0.01);
}

// Aggregation

#[test]
fn old_history_becomes_coarser_and_finally_expires() {
    let mut history = History::in_memory().expect("opens");
    let minutes: Vec<_> = (0..3 * 24 * 60)
        .map(|minute| row("a", minute, 10))
        .collect();
    history.write_minutes(&minutes).expect("writes");
    let retention = Retention {
        minute_days: 2,
        hour_days: 4,
        day_days: 6,
        application_days: 1,
        program_days: 6,
    };
    let mut levels = |day: i64| {
        history.maintain(day * DAY, retention).expect("maintains");
        ["traffic_minute", "traffic_hour", "traffic_day"].map(|table| count(&history, table))
    };
    assert_eq!(levels(3), [2 * 24 * 60, 24, 0]);
    assert_eq!(levels(5), [0, 48, 1]);
    assert_eq!(levels(7), [0, 0, 2]);
    assert_eq!(levels(20), [0, 0, 0]);
}

#[test]
fn a_range_that_splits_an_old_hour_reports_the_uncertain_bytes() {
    let mut history = History::in_memory().expect("opens");
    let minutes: Vec<_> = (0..180).map(|minute| row("a", minute, 30)).collect();
    history.write_minutes(&minutes).expect("writes");
    // Half past one, where a day starts in India.
    let split = 90 * MINUTE;
    let both = |history: &History| {
        [(0, split), (split, DAY)].map(|(from, to)| {
            let total = &history.traffic_totals(from, to).expect("queries")[0];
            (total.received, total.uncertain)
        })
    };
    assert_eq!(both(&history), [(2700, 0), (2700, 0)]);
    history
        .maintain(100 * DAY, Retention::default())
        .expect("maintains");
    let hour = 60 * (30 + 10);
    assert_eq!(both(&history), [(3600, hour), (1800, hour)]);
}

#[test]
fn charts_cover_every_level_with_gaps() {
    let mut history = History::in_memory().expect("opens");
    let minutes = [
        row("a", 0, 1),
        row("a", 1, 2),
        row("b", 1, 4),
        row("a", 200, 8),
    ];
    history.write_minutes(&minutes).expect("writes");
    let sources = ["a", "b"].map(SourceId::new);
    let series = |history: &History, step| -> Vec<(i64, i64, u64)> {
        history
            .traffic_series(&sources, 0, DAY, step)
            .expect("queries")
            .iter()
            .map(|point| (point.start / MINUTE, point.width / MINUTE, point.received))
            .collect()
    };
    assert_eq!(
        series(&history, MINUTE),
        [(0, 1, 1), (1, 1, 6), (200, 1, 8)]
    );
    assert_eq!(series(&history, HOUR), [(0, 60, 7), (180, 60, 8)]);
    history
        .maintain(100 * DAY, Retention::default())
        .expect("maintains");
    assert_eq!(series(&history, MINUTE), [(0, 60, 7), (180, 60, 8)]);
}

#[test]
fn range_queries_use_the_primary_key() {
    let history = History::in_memory().expect("opens");
    let mut plan = history
        .connection
        .prepare(
            "EXPLAIN QUERY PLAN SELECT sum(received) FROM source CROSS JOIN traffic_minute
             WHERE source_id = source.id AND minute >= 1 AND minute < 9 GROUP BY source.id",
        )
        .expect("prepares");
    let steps: Vec<String> = plan
        .query_map([], |row| row.get(3))
        .expect("explains")
        .collect::<Result<_, _>>()
        .expect("reads");
    assert!(
        steps
            .iter()
            .any(|step| step.contains("PRIMARY KEY (source_id=? AND minute>? AND minute<?)")),
        "{steps:?}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever arrives late or is moved when, no byte is lost, repeated or shared by ranges.
    #[test]
    fn aggregation_conserves_every_byte(
        batches in prop::collection::vec(
            (prop::collection::vec((0_i64..40 * 24 * 60, 0_u64..1 << 40, 0_usize..3), 1..40), 0_i64..60),
            1..8,
        ),
        cuts in prop::collection::vec(0_i64..41 * DAY, 0..5),
    ) {
        let mut history = History::in_memory().expect("opens");
        let retention = Retention { minute_days: 2, hour_days: 5, ..Retention::default() };
        let mut expected = 0_u64;
        for (session, (rows, day)) in (1..).zip(batches) {
            let mut minutes: std::collections::BTreeMap<_, _> = Default::default();
            for (minute, bytes, source) in rows {
                let mut row = row(["a", "b", "c"][source], minute, bytes);
                row.session = SessionId(session);
                minutes.insert((minute, source), row);
            }
            let minutes: Vec<_> = minutes.into_values().collect();
            expected += minutes.iter().map(|row| row.received + row.transmitted).sum::<u64>();
            history.write_minutes(&minutes).expect("writes");
            // Writing the same rows again changes nothing.
            history.write_minutes(&minutes).expect("writes");
            history.maintain(day * DAY, retention).expect("maintains");
            history.maintain(day * DAY, retention).expect("maintains");
        }
        let total = |from, to| -> u64 {
            let totals = history.traffic_totals(from, to).expect("queries");
            totals.iter().map(|total| total.received + total.transmitted).sum()
        };
        prop_assert_eq!(total(ALL.0, ALL.1), expected);
        let mut bounds = cuts;
        bounds.extend([0, 41 * DAY]);
        bounds.sort_unstable();
        let parts: u64 = bounds.windows(2).map(|pair| total(pair[0], pair[1])).sum();
        prop_assert_eq!(parts, expected);
        let charted: u64 = history
            .traffic_series(&["a", "b", "c"].map(SourceId::new), 0, 41 * DAY, HOUR)
            .expect("queries")
            .iter()
            .map(|point| point.received + point.transmitted)
            .sum();
        prop_assert_eq!(charted, expected);
    }
}

// Versions, backups and damage

#[test]
fn a_newer_database_is_refused() {
    let (_directory, path) = folder();
    Connection::open(&path)
        .and_then(|connection| connection.pragma_update(None, "user_version", 999))
        .expect("prepares");
    for result in [
        History::open(&path).map(|_| ()),
        History::open_read_only(&path).map(|_| ()),
        History::open_or_recover(&path).map(|_| ()),
    ] {
        assert!(matches!(
            result,
            Err(StorageError::NewerSchema { found: 999, .. })
        ));
    }
}

#[test]
fn the_first_version_is_upgraded_after_a_backup() {
    let (_directory, path) = folder();
    let mut old = Connection::open(&path).expect("opens");
    schema::migrate_to(&mut old, 1).expect("creates the first version");
    old.execute_batch(
        "INSERT INTO source VALUES (1, 'a', 'eth0');
         INSERT INTO traffic_minute VALUES (1, 5, 1, 700, 30, 60000, 9.0, 1.0);",
    )
    .expect("fills it");
    drop(old);
    assert!(matches!(
        History::open_read_only(&path).map(|_| ()),
        Err(StorageError::OlderSchema)
    ));

    let history = History::open(&path).expect("upgrades");
    let total = &history.traffic_totals(ALL.0, ALL.1).expect("queries")[0];
    assert_eq!((total.received, total.transmitted), (700, 30));
    assert_eq!(total.kind, InterfaceKind::Unknown);
    let backup = Connection::open(recovery::migration_backup(&path, 1)).expect("exists");
    assert_eq!(schema::version(&backup).expect("reads"), 1);
    let kept: i64 = backup
        .query_row("SELECT received FROM traffic_minute", [], |row| row.get(0))
        .expect("reads");
    assert_eq!(kept, 700);
}

#[test]
fn an_interrupted_write_leaves_only_whole_transactions() {
    let (_directory, path) = folder();
    let mut history = History::open(&path).expect("opens");
    for minute in 0..5 {
        history
            .write_minutes(&[row("a", minute, 100), row("b", minute, 100)])
            .expect("writes");
    }
    let (database, log) = (
        fs::read(&path).expect("reads"),
        fs::read(recovery::with_suffix(&path, "-wal")).expect("reads"),
    );
    // Power fails at every possible point of the log.
    let mut seen = std::collections::BTreeSet::new();
    for length in (0..log.len()).step_by(512).chain([log.len()]) {
        let (_directory, copy) = folder();
        fs::write(&copy, &database).expect("writes");
        fs::write(recovery::with_suffix(&copy, "-wal"), &log[..length]).expect("writes");
        let (history, recovery) = History::open_or_recover(&copy).expect("opens");
        assert_eq!(recovery, None);
        let bytes = received(&history, ALL.0, ALL.1);
        assert_eq!(bytes % 200, 0, "half a transaction after {length} bytes");
        seen.insert(bytes);
    }
    assert_eq!(seen.first(), Some(&0));
    assert_eq!(seen.last(), Some(&1000));
}

/// Fills a database, closes it and overwrites its content after the first page.
fn damage(path: &Path) {
    let mut history = History::open(path).expect("opens");
    let minutes: Vec<_> = (0..2000).map(|minute| row("a", minute, 1)).collect();
    history.write_minutes(&minutes).expect("writes");
    drop(history);
    let mut bytes = fs::read(path).expect("reads");
    let length = bytes.len();
    bytes[4096..length].fill(0x5a);
    fs::write(path, bytes).expect("writes");
}

#[test]
fn a_damaged_database_is_replaced_by_the_last_good_backup() {
    let (_directory, path) = folder();
    let mut history = History::open(&path).expect("opens");
    history.write_minutes(&[row("a", 5, 70)]).expect("writes");
    assert_eq!(history.backed_up_at(), None);
    history.back_up().expect("backs up");
    assert!(history.backed_up_at().expect("exists") > 0);
    drop(history);
    damage(&path);

    // A damaged database cannot replace the good backup.
    if let Ok(history) = History::open_read_only(&path) {
        assert!(history.check().is_err());
        assert!(history.back_up().is_err());
    }
    let (history, recovery) = History::open_or_recover(&path).expect("recovers");
    assert!(recovery.expect("recovered").restored_from.is_some());
    assert_eq!(received(&history, ALL.0, ALL.1), 70);
    assert!(path.with_file_name("history.damaged.db").exists());
    assert!(history.size().copies > 0);
}

#[test]
fn an_emptied_database_is_replaced_by_the_last_good_backup() {
    // A full disk while the backup is copied into place leaves an empty file.
    let (_directory, path) = folder();
    {
        let mut history = History::open(&path).expect("opens");
        history.write_minutes(&[row("a", 0, 900)]).expect("writes");
        history.back_up().expect("backs up");
    }
    fs::write(&path, []).expect("empties the file");
    let (history, recovery) = History::open_or_recover(&path).expect("recovers");
    assert_eq!(received(&history, ALL.0, ALL.1), 900);
    assert!(recovery.is_some(), "the user has to be told");
}

#[test]
fn a_missing_or_unfinished_database_is_replaced_by_the_last_good_backup() {
    let lose: [fn(&Path); 2] = [
        |path| fs::remove_file(path).expect("removes the file"),
        // SlothBar stopped before the first table was created.
        |path| {
            fs::remove_file(path).expect("removes the file");
            let connection = Connection::open(path).expect("creates it");
            connection
                .pragma_update(None, "journal_mode", "WAL")
                .expect("writes the first page");
        },
    ];
    for lose in lose {
        let (_directory, path) = folder();
        let mut history = History::open(&path).expect("opens");
        history.write_minutes(&[row("a", 0, 900)]).expect("writes");
        history.back_up().expect("backs up");
        drop(history);
        fs::write(path.with_file_name("history.damaged.db"), "evidence").expect("writes");
        lose(&path);
        let (history, recovery) = History::open_or_recover(&path).expect("recovers");
        assert_eq!(received(&history, ALL.0, ALL.1), 900);
        assert!(recovery.is_some_and(|recovery| recovery.restored_from.is_some()));
        // What an earlier recovery set aside is still there.
        let evidence = fs::read(path.with_file_name("history.damaged.db")).expect("reads");
        assert_eq!(evidence, b"evidence");
    }
}

#[test]
fn a_failed_restoration_changes_nothing_and_is_tried_again() {
    let (_directory, path) = folder();
    let mut history = History::open(&path).expect("opens");
    history.write_minutes(&[row("a", 0, 900)]).expect("writes");
    history.back_up().expect("backs up");
    drop(history);
    damage(&path);
    let before = fs::read(&path).expect("reads");
    // A folder in the way stops the copy, as a full disk would.
    let obstacle = path.with_file_name("history.db.new");
    fs::create_dir(&obstacle).expect("creates it");
    assert!(History::open_or_recover(&path).is_err());
    assert_eq!(fs::read(&path).expect("reads"), before);

    fs::remove_dir(&obstacle).expect("removes it");
    let (history, recovery) = History::open_or_recover(&path).expect("recovers");
    assert!(recovery.is_some());
    assert_eq!(received(&history, ALL.0, ALL.1), 900);
}

#[test]
fn deleted_history_does_not_return_when_the_database_is_lost() {
    let (_directory, path) = folder();
    let mut recorder = Recorder::new(History::open(&path).expect("opens"), SessionId(1));
    recorder.observe(&network(1, 900)).expect("records");
    recorder.write().expect("writes");
    recorder.with_history(History::back_up).expect("backs up");
    // An interrupted restoration can leave a copy behind.
    let leftover = path.with_file_name("history.db.new");
    fs::write(&leftover, "a copy").expect("writes");
    recorder.delete(&DeleteScope::Everything).expect("deletes");
    assert!(!leftover.exists());
    drop(recorder);

    fs::write(&path, []).expect("empties the file");
    let (history, recovery) = History::open_or_recover(&path).expect("opens");
    assert_eq!(received(&history, ALL.0, ALL.1), 0);
    assert_eq!(recovery, None);
}

#[test]
fn a_damaged_database_without_a_backup_starts_again() {
    for damage in [damage, |path: &Path| {
        fs::write(path, "not a database").expect("writes")
    }] {
        let (_directory, path) = folder();
        damage(&path);
        let (history, recovery) = History::open_or_recover(&path).expect("recovers");
        assert_eq!(recovery.expect("recovered").restored_from, None);
        assert_eq!(received(&history, ALL.0, ALL.1), 0);
    }
}

#[test]
fn restoring_a_backup_keeps_what_is_not_written_yet() {
    let (_directory, path) = folder();
    assert!(matches!(
        recorder(&path, 1).restore_backup(),
        Err(StorageError::NoBackup)
    ));
    let mut recorder = recorder(&path, 1);
    recorder.observe(&network(5, 100)).expect("records");
    recorder.flush().expect("writes");
    recorder.with_history(History::back_up).expect("backs up");
    recorder.observe(&network(300, 20)).expect("records");
    recorder.observe(&network(600, 3)).expect("records");
    recorder.restore_backup().expect("restores");
    recorder.flush().expect("writes");
    // The minute at 300 seconds was written after the backup, so it is in the other copy.
    assert_eq!(recorded(&recorder), 103);
    let replaced = History::open(&path.with_file_name("history.before-restore.db"));
    assert_eq!(received(&replaced.expect("opens"), ALL.0, ALL.1), 120);
}

#[test]
fn a_reader_sees_history_while_it_is_recorded() {
    let (_directory, path) = folder();
    let mut recorder = recorder(&path, 1);
    let reader = History::open_read_only(&path).expect("opens");
    recorder.observe(&network(5, 100)).expect("records");
    recorder.flush().expect("writes");
    assert_eq!(received(&reader, ALL.0, ALL.1), 100);
    assert!(reader.connection.execute("DELETE FROM source", []).is_err());
    reader
        .back_up()
        .expect("backs up from a read-only connection");
}

// Deletion

#[test]
fn deleting_everything_reaches_backups_memory_and_free_space() {
    let (_directory, path) = folder();
    let mut recorder = with_applications(History::open(&path).expect("opens"));
    for second in 0..130 {
        let running = [(1, 5, "secret-program", 2.0)];
        recorder
            .observe(&processes(second, &running))
            .expect("records");
        recorder.observe(&network(second, 10)).expect("records");
        recorder.observe(&cpu(second, 1.0)).expect("records");
    }
    recorder.flush().expect("writes");
    recorder.with_history(History::back_up).expect("backs up");
    let preview = recorder
        .with_history(|history| history.preview_deletion(DeleteScope::Everything))
        .expect("counts");
    assert_eq!((preview.traffic_rows, preview.traffic_bytes), (3, 1300));
    assert_eq!((preview.metric_rows, preview.application_rows), (3, 3));

    recorder.delete(&preview.scope).expect("deletes");
    recorder.flush().expect("writes");
    assert_eq!(recorded(&recorder), 0);
    assert!(recorder.session_traffic().is_empty());
    assert_eq!(recorder.size().copies, 0);
    for file in fs::read_dir(path.parent().expect("has a parent")).expect("lists") {
        let bytes = fs::read(file.expect("lists").path()).expect("reads");
        let found = bytes.windows(14).any(|part| part == b"secret-program");
        assert!(!found, "deleted content is still on disk");
    }
    // Recording continues.
    recorder.observe(&network(131, 9)).expect("records");
    recorder.flush().expect("writes");
    assert_eq!(recorded(&recorder), 9);
}

#[test]
fn a_deletion_stays_within_its_scope() {
    let recorder = || {
        let mut recorder = with_applications(History::in_memory().expect("opens"));
        for second in 0..180 {
            let sample = NetworkSample {
                interfaces: vec![adapter("a", true, 1), adapter("b", true, 100)],
                selection: ResolvedSelection::default(),
            };
            recorder
                .observe(&update(at(second), sample))
                .expect("records");
            recorder
                .observe(&processes(second, &[(1, 5, "editor", 2.0)]))
                .expect("records");
        }
        recorder.flush().expect("writes");
        recorder
    };
    let after = |scope: DeleteScope| {
        let mut recorder = recorder();
        let preview = recorder.with_history(|history| history.preview_deletion(scope.clone()));
        recorder.delete(&scope).expect("deletes");
        recorder.flush().expect("writes");
        let applications = recorder.with_history(|history| count(history, "process_minute"));
        (
            recorded(&recorder),
            applications,
            preview.expect("counts").traffic_bytes,
        )
    };
    assert_eq!(
        after(DeleteScope::Source(SourceId::new("b"))),
        (180, 3, 18_000)
    );
    assert_eq!(after(DeleteScope::Applications), (18_180, 0, 0));
    assert_eq!(after(DeleteScope::Before(2 * MINUTE)), (6060, 1, 12_120));
    assert_eq!(after(DeleteScope::Before(0)), (18_180, 3, 0));
}

// Alerts

#[test]
fn delivered_alerts_are_remembered_after_a_restart() {
    let (_directory, path) = folder();
    let key = |period_start| AlertKey {
        rule: "quota.combined".to_owned(),
        source: None,
        period_start,
        threshold: 75,
    };
    let mut first = recorder(&path, 1);
    assert_eq!(first.contains(&key(0)), Ok(false));
    first.insert(&[key(0)]).expect("saves");
    first.set_reported_until(5).expect("saves");
    drop(first);
    let second = recorder(&path, 2);
    assert_eq!(second.contains(&key(0)), Ok(true));
    assert_eq!(second.contains(&key(1)), Ok(false));
    let reported = second.with_history(History::reported_until);
    assert_eq!(reported.expect("reads"), Some(5));
}

fn quality(second: i64, outages: &[Outage]) -> Update {
    update(
        at(second),
        QualitySample {
            latency_millis: Reading::pending(),
            jitter_millis: Reading::pending(),
            loss_percent: Reading::pending(),
            dns_millis: Reading::pending(),
            gateway_millis: Reading::pending(),
            state: ConnectionState::Offline,
            explanation: String::new(),
            state_since: 0,
            up_since: None,
            targets: Vec::new(),
            outages: outages.to_vec(),
        },
    )
}

fn outage(started: i64, until: i64, end: OutageEnd) -> Outage {
    Outage {
        started_at: started * 1000,
        until: until * 1000,
        cause: ConnectionState::GatewayUnreachable,
        end,
    }
}

fn outages(recorder: &Recorder) -> Vec<Outage> {
    recorder
        .with_history(|history| history.outages(ALL.0, ALL.1))
        .expect("reads")
}

#[test]
fn an_outage_is_saved_once_and_its_end_replaces_the_open_one() {
    let (_directory, path) = folder();
    let mut recorder = Recorder::new(History::open(&path).expect("opens"), SessionId(1));
    let mut send = |second, list: &[Outage]| {
        recorder.observe(&quality(second, list)).expect("records");
        recorder.write().expect("writes");
        outages(&recorder)
    };
    let open = outage(100, 110, OutageEnd::Ongoing);
    assert_eq!(send(110, &[open]), [open]);
    let closed = outage(100, 130, OutageEnd::Recovered);
    assert_eq!(send(130, &[closed]), [closed]);
    let second = outage(140, 150, OutageEnd::Ongoing);
    assert_eq!(send(150, &[closed, second]), [closed, second]);

    // SlothBar ends during the second outage, so nobody sees its real end.
    drop(recorder);
    let recorder = Recorder::new(History::open(&path).expect("opens"), SessionId(2));
    let unseen = outage(140, 150, OutageEnd::Unknown);
    assert_eq!(outages(&recorder), [closed, unseen]);
}

#[test]
fn a_deleted_outage_does_not_return_with_the_next_check() {
    let mut recorder = recorder_in_memory();
    let old = outage(100, 110, OutageEnd::Recovered);
    let open = outage(200, 210, OutageEnd::Ongoing);
    recorder
        .observe(&quality(210, &[old, open]))
        .expect("records");
    recorder.write().expect("writes");
    recorder
        .delete(&DeleteScope::Before(150_000))
        .expect("deletes");
    assert_eq!(outages(&recorder), [open]);
    recorder.delete(&DeleteScope::Everything).expect("deletes");

    let later = outage(300, 310, OutageEnd::Ongoing);
    let still_open = outage(200, 220, OutageEnd::Ongoing);
    recorder
        .observe(&quality(310, &[old, still_open, later]))
        .expect("records");
    recorder.write().expect("writes");
    assert_eq!(outages(&recorder), [later]);
}

fn recorder_in_memory() -> Recorder {
    Recorder::new(History::in_memory().expect("opens"), SessionId(1))
}

#[test]
fn each_graphics_processor_has_its_own_history() {
    let mut recorder = recorder_in_memory();
    let device = |name: &str, percent| GpuDevice {
        id: SourceId::new(name),
        name: name.to_owned(),
        class: Reading::unsupported(),
        utilization: Reading::Available(percent),
        engines: Vec::new(),
        dedicated_used: Reading::unsupported(),
        dedicated_total: Reading::unsupported(),
        shared_used: Reading::unsupported(),
        temperature_celsius: Reading::unsupported(),
        clock_mhz: Reading::unsupported(),
        power_watts: Reading::unsupported(),
        fan_rpm: Reading::unsupported(),
    };
    for second in 0..10 {
        let devices = vec![device("integrated", 10.0), device("dedicated", 70.0)];
        recorder
            .observe(&update(at(second), GpuSample { devices }))
            .expect("records");
    }
    recorder.write().expect("writes");
    let average = |key: MetricKey| {
        recorder
            .with_history(|history| history.metric_series(key, 0, DAY, MINUTE))
            .expect("reads")[0]
            .average
            .round()
    };
    assert_eq!(average(MetricKey::Gpu(SourceId::new("integrated"))), 10.0);
    assert_eq!(average(MetricKey::Gpu(SourceId::new("dedicated"))), 70.0);
    // The headline metric follows the busiest device.
    assert_eq!(average(Metric::Gpu.into()), 70.0);
}

fn speed_test(second: i64) -> SpeedTestResult {
    SpeedTestResult {
        finished_at: second * 1000,
        trigger: SpeedTestTrigger::Scheduled,
        server: "M-Lab".to_owned(),
        download: Reading::Available(93_500_000.5),
        upload: Reading::Available(0.0),
        latency_millis: Reading::Available(12.25),
        received: 150_000_000,
        transmitted: 0,
        limited: true,
    }
}

fn speed_tests(recorder: &Recorder) -> Vec<SpeedTestResult> {
    recorder
        .with_history(|history| history.speed_tests(ALL.0, ALL.1))
        .expect("reads")
}

#[test]
fn speed_tests_survive_a_restart() {
    let (_directory, path) = folder();
    let recorder = Recorder::new(History::open(&path).expect("opens"), SessionId(1));
    let scheduled = speed_test(200);
    let manual = SpeedTestResult {
        trigger: SpeedTestTrigger::Manual,
        upload: Reading::pending(),
        limited: false,
        ..speed_test(100)
    };
    recorder.save_speed_test(&scheduled).expect("saves");
    recorder.save_speed_test(&manual).expect("saves");
    recorder.save_speed_test(&manual).expect("saves");
    drop(recorder);

    let recorder = Recorder::new(History::open(&path).expect("opens"), SessionId(2));
    let saved = speed_tests(&recorder);
    assert_eq!(saved.len(), 2);
    assert_eq!(saved[1], scheduled);
    // A missing speed stays missing, and is not zero.
    assert!(saved[0].upload.value().is_none());
    let restored = SpeedTestResult {
        upload: Reading::pending(),
        ..saved[0].clone()
    };
    assert_eq!(restored, manual);
}

#[test]
fn a_speed_test_is_written_later_when_the_disk_is_full() {
    let recorder = recorder_in_memory();
    let limit = |pages: i64| {
        recorder.with_history(|history| {
            history
                .connection
                .pragma_update(None, "max_page_count", pages)
                .expect("sets the limit");
        });
    };
    let used: i64 = recorder.with_history(|history| {
        history
            .connection
            .pragma_query_value(None, "page_count", |row| row.get(0))
            .expect("reads")
    });
    limit(used);
    let large = SpeedTestResult {
        server: "x".repeat(20_000),
        ..speed_test(1)
    };
    assert!(recorder.save_speed_test(&large).is_err());
    assert!(speed_tests(&recorder).is_empty());
    limit(used + 1000);
    recorder.write().expect("writes what is pending");
    assert_eq!(speed_tests(&recorder), [large]);
}

#[test]
fn speed_tests_are_deleted_with_the_history() {
    let recorder = recorder_in_memory();
    for second in [100, 200, 300] {
        recorder
            .save_speed_test(&speed_test(second))
            .expect("saves");
    }
    let rows = |scope| {
        recorder
            .with_history(|history| history.preview_deletion(scope))
            .expect("counts")
            .connection_rows
    };
    assert_eq!(rows(DeleteScope::Applications), 0);
    assert_eq!(rows(DeleteScope::Before(200_000)), 1);
    recorder
        .delete(&DeleteScope::Before(200_000))
        .expect("deletes");
    assert_eq!(speed_tests(&recorder), [speed_test(200), speed_test(300)]);
    assert_eq!(rows(DeleteScope::Everything), 2);
    recorder.delete(&DeleteScope::Everything).expect("deletes");
    assert!(speed_tests(&recorder).is_empty());

    // Retention applies to them too.
    let mut history = History::in_memory().expect("opens");
    let batch = crate::history::Batch {
        speed_tests: vec![speed_test(100)],
        ..Default::default()
    };
    history.write(&batch).expect("writes");
    history
        .maintain(4000 * DAY, Retention::default())
        .expect("maintains");
    assert!(history.speed_tests(ALL.0, ALL.1).expect("reads").is_empty());
}
