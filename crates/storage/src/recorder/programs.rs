use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use slothbar_core::sample::{ProcessKey, ProcessSample, ProcessTable};
use slothbar_core::units::bytes_per_second;
use slothbar_core::{Payload, Timestamp, Update};

use super::{MAX_GAP, MAX_PENDING, MAX_PLAUSIBLE_RATE};
use crate::history::ProgramUse;
use crate::query::QUARTER;

/// A process that is new in the list can have started this many seconds before the list was last
/// read. Start times are whole seconds.
const START_TOLERANCE: u64 = 2;

/// Bytes read and written.
type Bytes = (u64, u64);

/// Adds up what each program reads and writes, by its name and the quarter of an hour.
///
/// Totals come from the counters of the processes and not from their rates, so nothing is lost
/// between two samples. What a process does between the last sample and its end is missing.
#[derive(Default)]
pub(super) struct Programs {
    /// The counters of every process in the previous sample, or `None` if they were not readable.
    previous: HashMap<ProcessKey, Option<Bytes>>,
    sampled: Option<Timestamp>,
    unwritten: BTreeMap<(i64, Arc<str>), Bytes>,
}

impl Programs {
    /// Adds an update. Returns whether it measured processes.
    pub fn observe(&mut self, update: &Update) -> bool {
        let Ok(Payload::Processes(table)) = &update.result else {
            return false;
        };
        self.add(update.at, table);
        true
    }

    fn add(&mut self, at: Timestamp, table: &ProcessTable) {
        // Measuring was paused, or the computer slept. Nobody knows when the bytes in between moved.
        if self
            .sampled
            .is_some_and(|before| at.elapsed_since(before) > MAX_GAP)
        {
            self.pause();
        }
        let before = self.sampled.replace(at);
        let mut previous = std::mem::take(&mut self.previous);
        self.previous.reserve(table.processes.len());
        let quarter = at.unix_millis.div_euclid(QUARTER);
        for process in &table.processes {
            let now = process
                .disk_read_total
                .value()
                .zip(process.disk_write_total.value())
                .map(|(read, written)| (*read, *written));
            let then = previous.remove(&process.key);
            self.previous.insert(process.key, now);
            let (Some(now), Some(before)) = (now, before) else {
                continue;
            };
            let then = match then {
                Some(Some(then)) => then,
                // Everything that a new process did, it did since the previous sample.
                None if is_new(process, before) => (0, 0),
                _ => continue,
            };
            let used = (now.0.saturating_sub(then.0), now.1.saturating_sub(then.1));
            if used == (0, 0) || !is_plausible(used, at.elapsed_since(before)) {
                continue;
            }
            let total = self
                .unwritten
                .entry((quarter, Arc::clone(&process.name)))
                .or_default();
            total.0 = total.0.saturating_add(used.0);
            total.1 = total.1.saturating_add(used.1);
        }
        // The disk can fail for long. Losing the oldest totals is better than filling the memory.
        while self.unwritten.len() > MAX_PENDING {
            self.unwritten.pop_first();
        }
    }

    /// Stops for now. What happens until the next sample does not count.
    pub fn pause(&mut self) {
        self.previous.clear();
        self.sampled = None;
    }

    /// What to add to the saved totals.
    pub fn unwritten(&self) -> Vec<ProgramUse> {
        self.unwritten
            .iter()
            .map(|((quarter, name), (read, written))| ProgramUse {
                quarter: *quarter,
                name: Arc::clone(name),
                read: *read,
                written: *written,
            })
            .collect()
    }

    /// Notes that [`Programs::unwritten`] was saved.
    pub fn written(&mut self) {
        self.unwritten.clear();
    }

    /// Forgets what is not saved yet from before `moment`.
    pub fn start_at(&mut self, moment: i64) {
        self.unwritten
            .retain(|(quarter, _), _| quarter.saturating_mul(QUARTER) >= moment);
    }
}

/// Whether `process` started after the sample at `before`. If it is only new in the list, nobody
/// knows when it read and wrote what it did.
fn is_new(process: &ProcessSample, before: Timestamp) -> bool {
    process.started_at.is_none_or(|started| {
        let before = u64::try_from(before.unix_millis / 1000).unwrap_or(0);
        started.saturating_add(START_TOLERANCE) >= before
    })
}

fn is_plausible(used: Bytes, elapsed: Duration) -> bool {
    bytes_per_second(used.0.max(used.1), elapsed).is_some_and(|rate| rate <= MAX_PLAUSIBLE_RATE)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use slothbar_core::usage::Retention;
    use slothbar_core::{ObservationSink, Reading, SessionId, Topic};

    use super::*;
    use crate::{DeleteScope, History, ProgramDisk, Recorder, RecorderOptions, SpanKind};

    const HOUR: i64 = 3_600_000;
    const DAY: i64 = 24 * HOUR;

    /// Process id, start in seconds since the epoch, name, and bytes read and written.
    type Running<'a> = (u32, u64, &'a str, Option<Bytes>);

    fn processes(second: i64, running: &[Running<'_>]) -> Update {
        let reading = |bytes: Option<u64>| Reading::from_option(bytes);
        let processes = running
            .iter()
            .map(|(pid, start, name, bytes)| ProcessSample {
                key: ProcessKey {
                    pid: *pid,
                    start: *start,
                },
                started_at: Some(*start),
                name: Arc::from(*name),
                disk_read_total: reading(bytes.map(|bytes| bytes.0)),
                disk_write_total: reading(bytes.map(|bytes| bytes.1)),
                ..ProcessSample::default()
            })
            .collect();
        Update {
            topic: Topic::Processes,
            at: Timestamp {
                unix_millis: second * 1000,
                monotonic: Duration::from_secs(u64::try_from(second).expect("positive")),
            },
            took: Duration::ZERO,
            result: Ok(ProcessTable { processes }.into()),
        }
    }

    fn recorder(history: History) -> Recorder {
        let options = RecorderOptions {
            disk_use: true,
            ..RecorderOptions::default()
        };
        Recorder::with_options(history, SessionId(1), options, || None)
    }

    fn used(recorder: &Recorder, from: i64, to: i64) -> Vec<(String, u64, u64)> {
        recorder
            .with_history(|history| history.program_disk_use(from, to))
            .expect("reads")
            .into_iter()
            .map(
                |ProgramDisk {
                     name,
                     read,
                     written,
                 }| (name, read, written),
            )
            .collect()
    }

    fn all(recorder: &Recorder) -> Vec<(String, u64, u64)> {
        used(recorder, i64::MIN, i64::MAX)
    }

    fn entry(name: &str, read: u64, written: u64) -> (String, u64, u64) {
        (name.to_owned(), read, written)
    }

    #[test]
    fn only_what_happens_while_recording_counts() {
        let mut recorder = recorder(History::in_memory().expect("opens"));
        let samples: [&[Running<'_>]; 4] = [
            // It had read much before anyone looked.
            &[(1, 10, "editor", Some((5_000, 700)))],
            // The second program started in between, and the third is older but was not listed.
            &[
                (1, 10, "editor", Some((5_100, 700))),
                (2, 1_001, "backup", Some((30, 400))),
                (3, 20, "service", Some((9_000, 9_000))),
            ],
            // Process id 2 was given to another program.
            &[
                (1, 10, "editor", Some((5_100, 750))),
                (2, 1_004, "backup", Some((8, 0))),
                (3, 20, "service", Some((9_001, 9_000))),
            ],
            &[(1, 10, "editor", None)],
        ];
        for (second, running) in (1_000..).step_by(2).zip(samples) {
            recorder
                .observe(&processes(second, running))
                .expect("records");
        }
        // The counters were hidden for a moment, so nobody knows when this was read.
        recorder
            .observe(&processes(1_008, &[(1, 10, "editor", Some((8_000, 750)))]))
            .expect("records");
        recorder.flush().expect("writes");
        recorder.flush().expect("writes nothing twice");
        assert_eq!(
            all(&recorder),
            [
                entry("backup", 38, 400),
                entry("editor", 100, 50),
                entry("service", 1, 0)
            ]
        );
        let recorded = recorder
            .with_history(|history| history.spans(SpanKind::Programs, i64::MIN, i64::MAX))
            .expect("reads");
        assert_eq!((recorded[0].start, recorded[0].end), (1_000_000, 1_008_000));
    }

    #[test]
    fn nothing_is_saved_without_consent_or_counted_from_a_pause() {
        let mut recorder = recorder(History::in_memory().expect("opens"));
        let record = |recorder: &mut Recorder, second, read| {
            let running = [(1, 10, "editor", Some((read, 0)))];
            recorder
                .observe(&processes(second, &running))
                .expect("records");
        };
        recorder.set_options(RecorderOptions::default());
        record(&mut recorder, 1_000, 0);
        record(&mut recorder, 1_002, 50);
        let on = RecorderOptions {
            disk_use: true,
            ..RecorderOptions::default()
        };
        recorder.set_options(on);
        record(&mut recorder, 1_004, 100);
        record(&mut recorder, 1_006, 103);
        recorder.set_options(RecorderOptions::default());
        record(&mut recorder, 1_008, 1_000);
        recorder.set_options(on);
        record(&mut recorder, 1_010, 2_000);
        record(&mut recorder, 1_012, 2_004);
        recorder.flush().expect("writes");
        assert_eq!(all(&recorder), [entry("editor", 7, 0)]);
    }

    #[test]
    fn what_happens_while_measuring_is_paused_does_not_count() {
        let mut recorder = recorder(History::in_memory().expect("opens"));
        // Two samples, an hour without any, and two more. A program started in that hour.
        for (second, read) in [(1_000, 0), (1_002, 5), (4_602, 9_000), (4_604, 9_003)] {
            let editor = (1, 10, "editor", Some((read, 0)));
            let backup = (2, 2_000, "backup", Some((700, 0)));
            let running = [editor, backup];
            let listed = if second < 2_000 {
                &running[..1]
            } else {
                &running[..]
            };
            recorder
                .observe(&processes(second, listed))
                .expect("records");
        }
        recorder.flush().expect("writes");
        assert_eq!(all(&recorder), [entry("editor", 8, 0)]);
    }

    #[test]
    fn a_failed_write_is_repeated_and_nothing_counts_twice() {
        let mut recorder = recorder(History::in_memory().expect("opens"));
        let deny = |recorder: &Recorder, deny: &str| {
            recorder.with_history(|history| {
                history.connection.execute_batch(deny).expect("changes");
            });
        };
        let mut read = 0;
        for second in 0..200_i64 {
            if second == 50 {
                deny(
                    &recorder,
                    "CREATE TEMP TRIGGER full BEFORE INSERT ON program_disk_quarter
                     BEGIN SELECT RAISE(ABORT, 'full'); END",
                );
            }
            if second == 150 {
                deny(&recorder, "DROP TRIGGER full");
            }
            read += 7;
            let running = [(1, 10, "editor", Some((read, 0)))];
            let _ = recorder.observe(&processes(10_000 + second, &running));
        }
        recorder.flush().expect("writes");
        assert_eq!(all(&recorder), [entry("editor", 199 * 7, 0)]);
    }

    #[test]
    fn old_totals_are_kept_by_the_day_and_then_expire() {
        let mut recorder = recorder(History::in_memory().expect("opens"));
        let day = 20_000;
        // One byte more in every hour of two days.
        for hour in 0..48 {
            let second = day * 86_400 + hour * 3_600;
            let running = |read: u64| [(1, 10, "editor", Some((read, 0)))];
            let read = u64::try_from(hour).expect("small") * 10;
            for (after, read) in [(0, read), (1, read + 1)] {
                let running = running(read);
                let update = processes(second + after, &running);
                if after == 0 {
                    // Start anew, so that only the last second of each hour counts.
                    recorder.state().programs.pause();
                }
                recorder.observe(&update).expect("records");
            }
        }
        recorder.flush().expect("writes");
        let retention = Retention {
            program_days: 100,
            ..Retention::default()
        };
        let maintain = |days: i64| {
            let mut state = recorder.state();
            state
                .history
                .maintain((day + days) * DAY, retention)
                .expect("maintains");
        };
        let start = day * DAY;
        // A day that starts at a quarter past in another time zone.
        let shifted = start + 45 * 60_000;
        assert_eq!(used(&recorder, shifted, shifted + DAY)[0].1, 24);
        assert_eq!(used(&recorder, start, start + 5 * HOUR)[0].1, 5);
        for days in [30, 36, 37, 99] {
            maintain(days);
            assert_eq!(used(&recorder, start, start + DAY)[0].1, 24, "{days}");
            assert_eq!(all(&recorder)[0].1, 48, "{days}");
        }
        maintain(101);
        assert_eq!(all(&recorder)[0].1, 24);
        maintain(102);
        assert_eq!(all(&recorder), []);
        recorder.with_history(|history| {
            let names: i64 = history
                .connection
                .query_row("SELECT count(*) FROM program", [], |row| row.get(0))
                .expect("counts");
            assert_eq!(names, 0);
        });
    }

    #[test]
    fn forgetting_applications_removes_their_disk_use_and_its_copies() {
        let folder = tempfile::tempdir().expect("creates a directory");
        let path = folder.path().join("history.db");
        let mut recorder = recorder(History::open(&path).expect("opens"));
        let mut record = |from: i64| {
            for second in from..from + 100 {
                let read = u64::try_from(second).expect("positive");
                let running = [(1, 10, "secret-program", Some((read, 0)))];
                recorder
                    .observe(&processes(second, &running))
                    .expect("records");
            }
        };
        record(900);
        record(1_800);
        recorder.flush().expect("writes");
        recorder.with_history(History::back_up).expect("backs up");

        let preview = |scope| {
            recorder
                .with_history(|history| history.preview_deletion(scope))
                .expect("counts")
                .application_rows
        };
        assert_eq!(preview(DeleteScope::Applications), 2);
        assert_eq!(preview(DeleteScope::Before(1_800_000)), 1);
        recorder
            .delete(&DeleteScope::Before(1_800_000))
            .expect("deletes");
        assert_eq!(all(&recorder), [entry("secret-program", 99, 0)]);
        recorder
            .delete(&DeleteScope::Applications)
            .expect("deletes");
        recorder.clone().flush().expect("writes");
        assert_eq!(all(&recorder), []);
        for file in fs::read_dir(folder.path()).expect("lists") {
            let bytes = fs::read(file.expect("lists").path()).expect("reads");
            let found = bytes.windows(14).any(|part| part == b"secret-program");
            assert!(!found, "deleted content is still on disk");
        }
    }
}
