//! Tries to lose or misdate history through interrupted recovery, full disks and wrong clocks.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use slothbar_core::sample::{InterfaceKind, InterfaceSample, NetworkSample, ResolvedSelection};
use slothbar_core::{
    CounterStep, ObservationSink, Reading, SessionId, SourceId, Timestamp, Topic, Update, Uptime,
};
use slothbar_notifications::{AlertKey, Ledger};
use slothbar_storage::{DeleteScope, History, Recorder, RecorderOptions, SpanKind, TrafficMinute};
use tempfile::TempDir;

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
/// 1 June 2027.
const NOW: i64 = 1_811_808_000_000;

fn folder() -> (TempDir, PathBuf) {
    let directory = tempfile::tempdir().expect("creates a directory");
    let path = directory.path().join("history.db");
    (directory, path)
}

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

fn network(wall: i64, monotonic: u64, bytes: u64) -> Update {
    let step = CounterStep::Delta {
        amount: bytes,
        elapsed: Duration::from_secs(1),
    };
    Update {
        topic: Topic::Network,
        at: Timestamp {
            unix_millis: wall,
            monotonic: Duration::from_secs(monotonic),
        },
        took: Duration::ZERO,
        result: Ok(NetworkSample {
            interfaces: vec![InterfaceSample {
                id: SourceId::new("wifi"),
                name: "Wi-Fi".to_owned(),
                kind: InterfaceKind::WiFi,
                connected: Reading::Available(true),
                connected_since: Reading::unsupported(),
                received_total: 0,
                transmitted_total: 0,
                received: step,
                transmitted: CounterStep::Baseline,
            }],
            selection: ResolvedSelection::default(),
        }
        .into()),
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

/// A history of 1000 minutes with a good backup.
fn with_backup(path: &Path) -> u64 {
    let mut history = History::open(path).expect("opens");
    let rows: Vec<_> = (0..1000).map(|i| row(NOW + i * MINUTE, 7)).collect();
    history.write_minutes(&rows).expect("writes");
    history.back_up().expect("backs up");
    received(&history)
}

fn damage(path: &Path, fill: u8) {
    let mut bytes = fs::read(path).expect("reads");
    bytes[4096..].fill(fill);
    fs::write(path, bytes).expect("writes");
}

/// The program can stop between moving the damaged file away and copying the backup, and a full
/// disk can leave the copy empty.
#[test]
fn an_interrupted_recovery_is_finished_at_the_next_start() {
    for left_behind in [None, Some(0_usize), Some(4096), Some(20_000)] {
        let (_directory, path) = folder();
        let saved = with_backup(&path);
        let backup = fs::read(path.with_file_name("history.backup.db")).expect("reads");
        damage(&path, 0x5a);
        fs::rename(&path, path.with_file_name("history.damaged.db")).expect("moves");
        if let Some(length) = left_behind {
            fs::write(&path, &backup[..length]).expect("writes");
        }
        let (history, recovery) = History::open_or_recover(&path).expect("opens");
        assert_eq!(
            received(&history),
            saved,
            "lost with {left_behind:?} bytes copied, recovery: {recovery:?}"
        );
    }
}

#[test]
fn a_second_damaged_database_does_not_replace_the_first() {
    let (_directory, path) = folder();
    with_backup(&path);
    for fill in [0x5a, 0xa5] {
        damage(&path, fill);
        History::open_or_recover(&path).expect("recovers");
    }
    let mut kept = 0;
    for entry in fs::read_dir(path.parent().expect("has a folder")).expect("lists") {
        let entry = entry.expect("lists");
        let name = entry.file_name().into_string().expect("text");
        if name.contains("damaged") && !name.ends_with("-wal") && !name.ends_with("-shm") {
            kept += 1;
        }
    }
    assert_eq!(kept, 2, "a damaged database was deleted");
}

/// A dead battery sets the clock to an old date, until the time server corrects it.
#[test]
fn a_corrected_clock_is_not_time_that_the_computer_was_off() {
    let awake = AtomicU64::new(100);
    let mut recorder = Recorder::with_options(
        History::in_memory().expect("opens"),
        SessionId(1),
        RecorderOptions::default(),
        move || {
            let awake = Duration::from_secs(awake.fetch_add(1, Ordering::Relaxed));
            Some(Uptime {
                awake,
                total: awake,
            })
        },
    );
    let year_2000 = 946_684_800_000;
    for second in 0..30 {
        let wall = year_2000 + second * 1000;
        recorder
            .observe(&network(wall, second.unsigned_abs(), 1))
            .expect("records");
    }
    for second in 30..90 {
        let wall = NOW + second * 1000;
        recorder
            .observe(&network(wall, second.unsigned_abs(), 1))
            .expect("records");
    }
    recorder.flush().expect("writes");
    let off = recorder
        .with_history(|history| history.spans(SpanKind::Off, i64::MIN, i64::MAX))
        .expect("reads");
    assert!(off.is_empty(), "counted as off: {off:?}");
}

/// Some people set the clock ahead, and a wrong time server does it too.
#[test]
fn a_clock_that_is_wrong_for_a_while_does_not_expire_history() {
    let mut history = History::in_memory().expect("opens");
    history
        .write_minutes(&[row(NOW - DAY, 500)])
        .expect("writes");
    let mut recorder = Recorder::new(history, SessionId(2));
    recorder.observe(&network(NOW, 0, 1)).expect("records");
    let ahead = NOW + 12 * 366 * DAY;
    for minute in 1..15_u32 {
        let seconds = u64::from(minute) * 60;
        recorder
            .observe(&network(ahead + i64::from(minute) * MINUTE, seconds, 0))
            .expect("records");
    }
    recorder.flush().expect("writes");
    let left = recorder.with_history(received);
    assert_eq!(left, 501, "history expired while the clock was wrong");
}

#[test]
fn restoring_a_backup_does_not_repeat_alerts() {
    let (_directory, path) = folder();
    with_backup(&path);
    let mut recorder = Recorder::new(History::open(&path).expect("opens"), SessionId(3));
    let key = AlertKey {
        rule: "quota.combined.100".to_owned(),
        source: None,
        period_start: NOW,
        threshold: 90,
    };
    recorder.insert(std::slice::from_ref(&key)).expect("saves");
    recorder.restore_backup().expect("restores");
    assert_eq!(recorder.contains(&key), Ok(true), "the alert would repeat");
}

#[test]
fn restoring_twice_keeps_the_history_that_was_replaced() {
    let (_directory, path) = folder();
    let saved = with_backup(&path);
    let mut history = History::open(&path).expect("opens");
    history.write_minutes(&[row(NOW + DAY, 9)]).expect("writes");
    let recorder = Recorder::new(history, SessionId(3));
    for _ in 0..2 {
        recorder.restore_backup().expect("restores");
    }
    assert_eq!(recorder.with_history(received), saved);
    let kept = fs::read_dir(path.parent().expect("has a folder"))
        .expect("lists")
        .map(|entry| entry.expect("lists").path())
        .filter(|file| file.extension().is_some_and(|name| name == "db"))
        .filter_map(|file| History::open(&file).ok())
        .map(|history| received(&history))
        .max();
    assert_eq!(kept, Some(saved + 9), "no copy has the replaced history");
}

/// The clock is set back while recording, so two recorded stretches overlap. Then older history
/// is deleted.
#[test]
fn deleting_old_history_keeps_the_coverage_of_the_rest() {
    let mut recorder = Recorder::new(History::in_memory().expect("opens"), SessionId(1));
    let (mut monotonic, hour) = (0, 60);
    for minute in (0..10 * hour).chain(3 * hour..5 * hour) {
        let update = network(NOW + minute * MINUTE, monotonic, 1);
        recorder.observe(&update).expect("records");
        monotonic += 60;
    }
    recorder.flush().expect("writes");
    let start = NOW + 4 * hour * MINUTE;
    recorder
        .delete(&DeleteScope::Before(start))
        .expect("deletes");
    let latest = recorder
        .with_history(|history| history.spans(SpanKind::Traffic, start, i64::MAX))
        .expect("reads")
        .iter()
        .map(|span| span.end)
        .max();
    assert_eq!(latest, Some(NOW + (10 * hour - 1) * MINUTE));
}

/// Someone moves the date for good, or did not use the computer for months.
#[test]
fn a_clock_that_stays_elsewhere_is_trusted_on_the_third_day() {
    let mut history = History::in_memory().expect("opens");
    history
        .write_minutes(&[row(NOW - DAY, 500)])
        .expect("writes");
    let mut recorder = Recorder::new(history, SessionId(2));
    recorder.observe(&network(NOW, 0, 1)).expect("records");
    let ahead = NOW + 12 * 366 * DAY;
    let mut left = Vec::new();
    for hour in 1..=50_u32 {
        let at = ahead + i64::from(hour) * 60 * MINUTE;
        recorder
            .observe(&network(at, u64::from(hour) * 3600, 0))
            .expect("records");
        left.push(recorder.with_history(received));
    }
    assert_eq!(left[46], 501, "expired too early");
    assert_eq!(left[49], 0, "never expired");
}

#[test]
fn nothing_expires_while_the_settings_are_unknown() {
    let mut history = History::in_memory().expect("opens");
    history
        .write_minutes(&[row(NOW - 5000 * DAY, 500)])
        .expect("writes");
    let mut recorder = Recorder::new(history, SessionId(2));
    recorder.keep_everything(true);
    // Three days, after which a date is trusted.
    let mut run = |from: u64| {
        for hour in from..from + 72 {
            let at = NOW + i64::try_from(hour).expect("fits") * 60 * MINUTE;
            recorder
                .observe(&network(at, hour * 3600, 0))
                .expect("records");
        }
        recorder.keep_everything(false);
        recorder.with_history(received)
    };
    assert_eq!(run(0), 500);
    assert_eq!(run(72), 0);
}

/// Copies under every name go away with the history, and nothing else does.
#[test]
fn deleting_history_removes_every_copy() {
    let (directory, path) = folder();
    with_backup(&path);
    for fill in [1, 2, 3] {
        damage(&path, fill);
        History::open_or_recover(&path).expect("recovers");
    }
    let recorder = Recorder::new(History::open(&path).expect("opens"), SessionId(3));
    for _ in 0..3 {
        recorder.restore_backup().expect("restores");
    }
    for unrelated in [
        "history.notes.db",
        "history.damaged-old.db",
        "my history.db",
    ] {
        fs::write(directory.path().join(unrelated), "mine").expect("writes");
    }
    let names = || {
        let mut names: Vec<_> = fs::read_dir(directory.path())
            .expect("lists")
            .map(|entry| {
                entry
                    .expect("lists")
                    .file_name()
                    .into_string()
                    .expect("text")
            })
            .filter(|name| !name.ends_with("-wal") && !name.ends_with("-shm"))
            .collect();
        names.sort();
        names
    };
    assert_eq!(names().len(), 11, "{:?}", names());
    recorder.delete(&DeleteScope::Everything).expect("deletes");
    assert_eq!(
        names(),
        [
            "history.damaged-old.db",
            "history.db",
            "history.notes.db",
            "my history.db"
        ]
    );
}
