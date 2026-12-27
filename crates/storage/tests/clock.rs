//! Breaks, wrong dates and the rules that decide when old history may expire.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::Connection;
use slothbar_core::sample::{
    InterfaceKind, InterfaceSample, NetworkSample, ProcessKey, ProcessSample, ProcessTable,
    ResolvedSelection,
};
use slothbar_core::{
    CounterStep, ObservationSink, Reading, SessionId, SourceId, Timestamp, Topic, Update,
};
use slothbar_storage::{DeleteScope, History, Recorder, RecorderOptions, TrafficMinute};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;
/// 1 June 2027.
const NOW: i64 = 1_811_808_000_000;

/// A history with one row that leaves the default retention of ten years 16 days after [`NOW`].
fn with_old_row() -> History {
    let mut history = History::in_memory().expect("opens");
    history
        .write_minutes(&[TrafficMinute {
            session: SessionId(1),
            source: SourceId::new("wifi"),
            name: "Wi-Fi".to_owned(),
            kind: InterfaceKind::WiFi,
            minute: (NOW - 3635 * DAY).div_euclid(MINUTE),
            received: 500,
            transmitted: 0,
            observed: Duration::from_secs(60),
            peak_received: 1.0,
            peak_transmitted: 0.0,
        }])
        .expect("writes");
    history
}

/// Recent traffic, which no correct clock expires.
fn add_recent_row(recorder: &mut Recorder, wall: i64, monotonic: i64) {
    let step = CounterStep::Delta {
        amount: 7,
        elapsed: Duration::from_secs(1),
    };
    let update = Update {
        topic: Topic::Network,
        at: Timestamp {
            unix_millis: wall,
            monotonic: Duration::from_millis(u64::try_from(monotonic).expect("positive")),
        },
        took: Duration::ZERO,
        result: Ok(NetworkSample {
            interfaces: vec![InterfaceSample {
                id: SourceId::new("lan"),
                name: "Ethernet".to_owned(),
                kind: InterfaceKind::Ethernet,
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
    };
    recorder.observe(&update).expect("records");
}

fn received(recorder: &Recorder, source: &str) -> u64 {
    recorder
        .with_history(|history| history.traffic_total(&SourceId::new(source), i64::MIN, i64::MAX))
        .expect("reads")
        .0
}

/// Records for `minutes`, starting at `wall`.
fn run(recorder: &mut Recorder, monotonic: &mut i64, wall: i64, minutes: i64) {
    for minute in 0..minutes {
        *monotonic += MINUTE;
        add_recent_row(recorder, wall + minute * MINUTE, *monotonic);
    }
}

/// A computer that is used for an hour each weekend, with a correct clock.
#[test]
fn history_expires_on_a_computer_that_is_used_once_a_week() {
    let mut recorder = Recorder::new(with_old_row(), SessionId(2));
    let mut monotonic = 0;
    for week in 0..12 {
        run(&mut recorder, &mut monotonic, NOW + week * 7 * DAY, 60);
    }
    assert_eq!(received(&recorder, "wifi"), 0, "still there 9 weeks later");
}

/// The doubts about the date after a holiday must not make a wrong date trusted.
#[test]
fn doubts_about_one_date_do_not_count_for_another() {
    let mut recorder = Recorder::new(with_old_row(), SessionId(2));
    let mut monotonic = 0;
    run(&mut recorder, &mut monotonic, NOW, 30);
    let after_holiday = NOW + 10 * DAY;
    // Nearly a day of recording, then the clock is 12 years ahead for two hours.
    run(&mut recorder, &mut monotonic, after_holiday, 22 * 60 + 50);
    let before = received(&recorder, "lan");
    run(&mut recorder, &mut monotonic, NOW + 12 * 366 * DAY, 120);
    assert!(before > 0);
    assert!(
        received(&recorder, "lan") >= before,
        "the wrong date expired recent history"
    );
}

/// A dead battery sets an old date at each start, and a time server corrects it.
#[test]
fn an_old_date_at_each_start_neither_expires_nor_blocks() {
    let mut recorder = Recorder::new(with_old_row(), SessionId(2));
    let mut monotonic = 0;
    for day in 0..30 {
        run(&mut recorder, &mut monotonic, 946_684_800_000, 5);
        run(&mut recorder, &mut monotonic, NOW + day * DAY, 120);
    }
    assert_eq!(received(&recorder, "wifi"), 0, "old history never expired");
    assert!(received(&recorder, "lan") >= 7 * 30 * 119);
}

/// The clock is ahead for a few hours every day.
#[test]
fn a_clock_that_is_often_wrong_does_not_become_trusted() {
    let mut recorder = Recorder::new(with_old_row(), SessionId(2));
    let mut monotonic = 0;
    for day in 0..12 {
        run(&mut recorder, &mut monotonic, NOW + day * DAY, 130);
        let before = received(&recorder, "lan");
        let ahead = NOW + (12 * 366 + day) * DAY;
        run(&mut recorder, &mut monotonic, ahead, 180);
        assert!(received(&recorder, "lan") >= before, "lost on day {day}");
    }
}

/// SlothBar is used for the first time while the date is wrong, and the same date comes back.
#[test]
fn a_wrong_date_at_the_first_use_is_not_trusted() {
    let mut recorder = Recorder::new(History::in_memory().expect("opens"), SessionId(2));
    let mut monotonic = 0;
    let wrong = NOW + 8000 * DAY;
    run(&mut recorder, &mut monotonic, wrong, 70);
    run(&mut recorder, &mut monotonic, NOW + 60 * MINUTE, 70);
    let before = received(&recorder, "lan");
    run(&mut recorder, &mut monotonic, wrong + 120 * MINUTE, 70);
    assert!(
        received(&recorder, "lan") >= before,
        "recent history expired"
    );
}

/// Records `history` for two minutes from [`NOW`] on, while a program with a telling name runs.
fn record_applications(history: History) -> Recorder {
    let options = RecorderOptions {
        applications: true,
        ..RecorderOptions::default()
    };
    let mut recorder = Recorder::with_options(history, SessionId(2), options, || None);
    for second in 0..120_i64 {
        let payload = ProcessTable {
            processes: vec![ProcessSample {
                key: ProcessKey { pid: 1, start: 1 },
                name: "telling-name".into(),
                ..ProcessSample::default()
            }],
        };
        let update = Update {
            topic: Topic::Processes,
            at: Timestamp {
                unix_millis: NOW + second * 1000,
                monotonic: Duration::from_secs(second.unsigned_abs()),
            },
            took: Duration::ZERO,
            result: Ok(payload.into()),
        };
        recorder.observe(&update).expect("records");
    }
    recorder.flush().expect("writes");
    recorder
}

fn application_rows(history: &History) -> u64 {
    history
        .preview_deletion(DeleteScope::Applications)
        .expect("reads")
        .application_rows
}

/// Which programs ran is private, so it goes on time even after a break.
#[test]
fn application_history_expires_while_the_date_is_in_doubt() {
    let mut recorder = record_applications(with_old_row());
    assert!(recorder.with_history(application_rows) > 0);
    let mut monotonic = 120_000;
    run(&mut recorder, &mut monotonic, NOW + 30 * DAY, 30);
    assert_eq!(recorder.with_history(application_rows), 0);
    assert_eq!(received(&recorder, "wifi"), 500, "the date was trusted");
}

/// Copies stay until the user deletes history, so the private part must go from them too.
#[test]
fn application_history_expires_in_copies() {
    let folder = tempfile::tempdir().expect("creates a directory");
    let path = folder.path().join("history.db");
    let mut recorder = record_applications(History::open(&path).expect("opens"));
    let mut monotonic = 120_000;
    run(&mut recorder, &mut monotonic, NOW + 2 * MINUTE, 3);
    recorder.flush().expect("writes");
    recorder
        .with_history(History::back_up)
        .expect("makes a backup");
    recorder.restore_backup().expect("restores");
    let copy = path.with_file_name("history.before-restore.db");
    let update_copy = path.with_file_name("history.v2.db");
    let damaged = path.with_file_name("history.damaged.db");
    for other in [&update_copy, &damaged] {
        fs::copy(&copy, other).expect("copies");
    }
    // Not a database at all, which must not stop the cleanup.
    fs::write(path.with_file_name("history.v1.db"), "nonsense").expect("writes");
    let mentions = |file: &Path| {
        let bytes = fs::read(file).expect("reads");
        bytes
            .windows("telling-name".len())
            .any(|part| part == b"telling-name")
    };
    let traffic = |file: &Path| {
        History::open_read_only(file)
            .and_then(|history| history.traffic_total(&SourceId::new("lan"), i64::MIN, i64::MAX))
            .expect("reads")
            .0
    };
    let evidence = fs::read(&damaged).expect("reads");
    assert!(mentions(&copy) && mentions(&update_copy));
    let before = traffic(&copy);
    assert!(before > 0);

    run(&mut recorder, &mut monotonic, NOW + 6 * DAY, 70);
    assert!(mentions(&copy), "too early");
    run(&mut recorder, &mut monotonic, NOW + 8 * DAY, 70);
    assert_eq!(recorder.with_history(application_rows), 0);
    for file in [&copy, &update_copy] {
        assert!(!mentions(file), "{} still has it", file.display());
        assert_eq!(traffic(file), before);
    }
    assert!(fs::read(&damaged).expect("reads") == evidence);
}

/// Leaves `file` as it is when the program is killed while it deletes from it. SQLite keeps what it
/// needs to undo the deletion in a journal next to the file.
fn interrupt_a_deletion(file: &Path) -> PathBuf {
    let journal = PathBuf::from(format!("{}-journal", file.display()));
    let aside = |path: &Path| PathBuf::from(format!("{}.aside", path.display()));
    let connection = Connection::open(file).expect("opens");
    connection
        .execute_batch(
            "PRAGMA cache_size = 1; BEGIN; DELETE FROM process_minute; DELETE FROM process;
             CREATE TABLE filler AS WITH RECURSIVE number (n) AS
             (SELECT 1 UNION ALL SELECT n + 1 FROM number WHERE n < 200)
             SELECT randomblob(4000) FROM number;",
        )
        .expect("deletes");
    fs::copy(file, aside(file)).expect("copies");
    fs::copy(&journal, aside(&journal)).expect("copies the journal");
    drop(connection);
    fs::rename(aside(file), file).expect("moves");
    fs::rename(aside(&journal), &journal).expect("moves the journal");
    journal
}

/// A history with a copy from before a restore, whose cleanup was interrupted.
fn with_interrupted_copy(folder: &Path) -> (Recorder, PathBuf, PathBuf) {
    let path = folder.join("history.db");
    let recorder = record_applications(History::open(&path).expect("opens"));
    recorder
        .with_history(History::back_up)
        .expect("makes a backup");
    recorder.restore_backup().expect("restores");
    let copy = path.with_file_name("history.before-restore.db");
    let journal = interrupt_a_deletion(&copy);
    (recorder, copy, journal)
}

/// The next cleanup must finish what the interrupted one began.
#[test]
fn an_interrupted_cleanup_of_a_copy_is_repeated() {
    let folder = tempfile::tempdir().expect("creates a directory");
    let (mut recorder, copy, _) = with_interrupted_copy(folder.path());
    let mut monotonic = 120_000;
    run(&mut recorder, &mut monotonic, NOW + 8 * DAY, 200);
    let rows: i64 = Connection::open(&copy)
        .and_then(|copy| {
            copy.query_row("SELECT count(*) FROM process_minute", [], |row| row.get(0))
        })
        .expect("reads");
    assert_eq!(rows, 0, "the copy keeps application history");
}

/// The journal of an interrupted cleanup can contain the names of programs.
#[test]
fn deleting_history_removes_the_journal_of_a_copy() {
    let folder = tempfile::tempdir().expect("creates a directory");
    let (recorder, copy, journal) = with_interrupted_copy(folder.path());
    recorder.delete(&DeleteScope::Everything).expect("deletes");
    assert!(!copy.exists());
    assert!(!journal.exists(), "the journal stays");
}

/// A restore that is killed leaves the unfinished copy of the history, with everything in it.
#[test]
fn an_unfinished_copy_does_not_keep_application_history() {
    let folder = tempfile::tempdir().expect("creates a directory");
    let path = folder.path().join("history.db");
    let recorder = record_applications(History::open(&path).expect("opens"));
    recorder
        .with_history(History::back_up)
        .expect("makes a backup");
    drop(recorder);
    let unfinished = path.with_file_name("history.before-restore.db.new");
    fs::copy(path.with_file_name("history.backup.db"), &unfinished).expect("copies");

    let mut recorder = Recorder::new(History::open(&path).expect("opens"), SessionId(3));
    let mut monotonic = 0;
    run(&mut recorder, &mut monotonic, NOW + 8 * DAY, 200);
    let mentions = fs::read(&unfinished).is_ok_and(|bytes| {
        bytes
            .windows("telling-name".len())
            .any(|part| part == b"telling-name")
    });
    assert!(!mentions, "the unfinished copy keeps the names of programs");
}
