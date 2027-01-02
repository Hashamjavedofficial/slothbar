//! Asks saved history what the window wants to know, without holding it up.

use std::path::PathBuf;

use jiff::civil::Date;
use slothbar_analytics::calendar::Period;
use slothbar_core::usage::{Cycle, PlanScope, ReportFormat, Retention};
use slothbar_storage::{DeleteScope, DeletionPreview, StorageError};
use slothbar_ui::Notice;
use slothbar_ui::records::{Answers, Deletion, Forget, Periods, Question, Reply, SPEED_TEST_DAYS};
use slothbar_usage::{Answer, UsageQueries, UsageService};

/// Why there are no answers without a database.
pub const NOTHING_SAVED: &str = "Nothing is being saved, so there is no history";

const DAY: i64 = 24 * 60 * 60_000;

type Known = (Reply, Option<DeletionPreview>);

struct Asked {
    question: Question,
    /// The age of the history that the question was last asked about.
    as_of: i64,
    loading: Option<Answer<Known>>,
    /// What the user saw before confirming a deletion.
    preview: Option<DeletionPreview>,
}

/// A report that the user asked for.
pub struct Report {
    pub title: String,
    pub scope: PlanScope,
    pub period: Period,
    pub format: ReportFormat,
}

/// Something that changes or copies the history, and what to say when it ends.
struct Job {
    answer: JobAnswer,
    done: Option<&'static str>,
    failed: &'static str,
}

enum JobAnswer {
    Plain(Answer<()>),
    Report(Answer<PathBuf>),
}

/// Open questions, and running exports, copies and deletions.
#[derive(Default)]
pub struct Records {
    asked: Vec<Asked>,
    answers: Answers,
    jobs: Vec<Job>,
}

impl Records {
    /// What is known so far.
    pub const fn answers(&self) -> &Answers {
        &self.answers
    }

    /// Asks `questions`, asks again when history was renewed, and forgets all others. An earlier
    /// answer stays until the new one arrives.
    pub fn ask(
        &mut self,
        questions: Vec<Question>,
        usage: Option<&UsageService>,
        retention: Retention,
    ) {
        self.asked
            .retain(|asked| questions.contains(&asked.question));
        self.answers
            .0
            .retain(|(question, _)| questions.contains(question));
        let Some(usage) = usage else {
            let missing = |question| (question, Err(NOTHING_SAVED.to_owned()));
            self.answers.0 = questions.into_iter().map(missing).collect();
            return;
        };
        let renewed = usage.view().updated_at;
        for question in questions {
            let known = self
                .asked
                .iter()
                .position(|asked| asked.question == question);
            let index = known.unwrap_or_else(|| {
                self.asked.push(Asked {
                    question: question.clone(),
                    as_of: i64::MIN,
                    loading: None,
                    preview: None,
                });
                self.asked.len() - 1
            });
            let asked = &mut self.asked[index];
            if let Some(answer) = asked.loading.as_mut().and_then(Answer::get) {
                let answer = answer.clone().map(|(reply, preview)| {
                    asked.preview = preview;
                    reply
                });
                asked.loading = None;
                self.answers.0.retain(|(known, _)| *known != question);
                self.answers.0.push((question.clone(), answer));
            }
            if asked.loading.is_none() && asked.as_of < renewed {
                asked.as_of = renewed;
                asked.loading = Some(
                    usage.query(move |queries, now| answer(queries, now, &question, retention)),
                );
            }
        }
    }

    /// Deletes what the user confirmed. Returns whether the deletion began, which needs the
    /// preview that the user saw.
    pub fn delete(&mut self, what: Forget, usage: &UsageService) -> bool {
        let question = Question::Deletion(what);
        let asked = self
            .asked
            .iter()
            .position(|asked| asked.question == question);
        // What was known no longer holds, so it is asked again after the deletion.
        let Some(preview) = asked.and_then(|index| self.asked.remove(index).preview) else {
            return false;
        };
        self.answers.0.retain(|(known, _)| *known != question);
        self.jobs.push(Job {
            answer: JobAnswer::Plain(usage.delete(preview)),
            done: None,
            failed: "History could not be deleted",
        });
        true
    }

    /// Writes a report into `folder`.
    pub fn export(&mut self, report: Report, folder: PathBuf, usage: &UsageService) {
        let answer = usage.export(
            report.title,
            report.scope,
            report.period,
            report.format,
            folder,
        );
        self.jobs.push(Job {
            answer: JobAnswer::Report(answer),
            done: Some("Report saved as"),
            failed: "The report could not be saved",
        });
    }

    /// Copies the history.
    pub fn back_up(&mut self, usage: &UsageService) {
        self.jobs.push(Job {
            answer: JobAnswer::Plain(usage.back_up()),
            done: Some("The history is backed up."),
            failed: "The backup could not be made",
        });
    }

    /// Replaces the history with its last backup.
    pub fn restore_backup(&mut self, usage: &UsageService) {
        self.jobs.push(Job {
            answer: JobAnswer::Plain(usage.restore_backup()),
            done: Some("The history is back to the last backup."),
            failed: "The backup could not be restored",
        });
    }

    /// What to say about jobs that have ended.
    pub fn finished(&mut self) -> Vec<Notice> {
        let mut notices = Vec::new();
        self.jobs.retain_mut(|job| {
            let done = job.done;
            let result = match &mut job.answer {
                JobAnswer::Plain(answer) => answer
                    .get()
                    .map(|result| result.as_ref().map(|()| done.map(str::to_owned))),
                JobAnswer::Report(answer) => answer.get().map(|result| {
                    result.as_ref().map(|path| {
                        let name = path.file_name().unwrap_or_default().to_string_lossy();
                        done.map(|done| format!("{done} {name}"))
                    })
                }),
            };
            let (text, done) = match result {
                None => return true,
                Some(Ok(None)) => return false,
                Some(Ok(Some(text))) => (text, true),
                Some(Err(error)) => (format!("{}: {error}", job.failed), false),
            };
            notices.push(Notice {
                text,
                done,
                remedy: None,
            });
            false
        });
        notices
    }
}

fn answer(
    queries: &UsageQueries,
    now: i64,
    question: &Question,
    retention: Retention,
) -> Result<Known, StorageError> {
    let reply = match question {
        Question::Deletion(what) => {
            let scope = match what {
                Forget::Applications => DeleteScope::Applications,
                Forget::Everything => DeleteScope::Everything,
            };
            let preview = queries.history().preview_deletion(scope)?;
            let deletion = Deletion {
                traffic_bytes: preview.traffic_bytes,
                entries: preview.traffic_rows + preview.metric_rows + preview.connection_rows,
                applications: preview.application_rows,
            };
            return Ok((Reply::Deletion(deletion), Some(preview)));
        }
        Question::Periods {
            scope,
            cycle,
            count,
        } => {
            let mut parts = queries.past_periods(scope, cycle, *count, now)?;
            parts.reverse();
            Reply::Usage(Periods { whole: None, parts })
        }
        Question::Dates {
            scope,
            first_day,
            last_day,
        } => Reply::Usage(dates(queries, scope, *first_day, *last_day, now)?),
        Question::SpeedTests => {
            let since = now - SPEED_TEST_DAYS * DAY;
            Reply::SpeedTests(queries.history().speed_tests(since, i64::MAX)?)
        }
        Question::DiskHistory => {
            let start = (now.div_euclid(DAY) - 89) * DAY;
            Reply::DiskHistory(
                queries
                    .history()
                    .disk_history(start, now.saturating_add(1))?,
            )
        }
        Question::DiskUse(cycle) => {
            let period = queries.calendar().period(cycle, now);
            Reply::DiskUse(queries.disk_use(period.range)?)
        }
        Question::Connection(range) => Reply::Connection(queries.connection(*range)?),
        Question::Activity(at) => Reply::Activity(queries.past_activity(*at, now, retention)?),
    };
    Ok((reply, None))
}

/// Usage between two days, divided so finely that about 60 bars show it.
fn dates(
    queries: &UsageQueries,
    scope: &PlanScope,
    first_day: Date,
    last_day: Date,
    now: i64,
) -> Result<Periods, StorageError> {
    let calendar = queries.calendar();
    // Nothing is known about the future.
    let Some(whole) = calendar.days(first_day, last_day.min(calendar.day_of(now))) else {
        return Ok(Periods::default());
    };
    let days = (whole.range.end() - whole.range.start()) / DAY;
    let cycle = match days {
        ..=62 => Cycle::Day,
        63..=1830 => Cycle::Month { day: 1 },
        _ => Cycle::Year,
    };
    let used = |period: &Period| Ok((*period, queries.range_usage(scope, period.range, now)?));
    let parts = calendar.split(&whole, &cycle);
    Ok(Periods {
        whole: Some(used(&whole)?),
        parts: parts
            .iter()
            .map(used)
            .collect::<Result<_, StorageError>>()?,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use slothbar_core::sample::InterfaceKind;
    use slothbar_core::settings::Settings;
    use slothbar_core::{Demand, SessionId, SourceId, SystemClock};
    use slothbar_storage::{History, Recorder, TrafficMinute};
    use slothbar_usage::ServiceConfig;

    use super::*;

    struct Silent;

    impl slothbar_notifications::Notifier for Silent {
        fn show(&mut self, _alert: &slothbar_notifications::Alert) -> Result<(), String> {
            Ok(())
        }
    }

    fn start(folder: &std::path::Path) -> UsageService {
        let path = folder.join("history.db");
        let mut history = History::open(&path).expect("opens");
        let minute = TrafficMinute {
            session: SessionId(1),
            source: SourceId::new("wifi"),
            name: "wifi".to_owned(),
            kind: InterfaceKind::WiFi,
            minute: jiff::Timestamp::now().as_second() / 60 - 5,
            received: 1_000,
            transmitted: 100,
            observed: Duration::from_secs(60),
            peak_received: 1.0,
            peak_transmitted: 1.0,
        };
        history.write_minutes(&[minute]).expect("writes");
        let config = ServiceConfig {
            path,
            recorder: Recorder::new(history, SessionId(2)),
            clock: Arc::new(SystemClock::new()),
            system_zone: Box::new(|| None),
            demand: Demand::default(),
            notifier: Box::new(Silent),
            on_change: Box::new(|| {}),
        };
        UsageService::start(config, &Settings::default()).expect("starts")
    }

    /// Asks until the answer is as wanted.
    fn wait(
        records: &mut Records,
        usage: &UsageService,
        question: &Question,
        wanted: impl Fn(&Reply) -> bool,
    ) {
        let started = Instant::now();
        loop {
            records.ask(vec![question.clone()], Some(usage), Retention::default());
            let known = records.answers().get(question);
            if known.is_some_and(|known| known.is_ok_and(&wanted)) {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "{known:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_for_job(records: &mut Records) -> Vec<Notice> {
        let started = Instant::now();
        loop {
            let notices = records.finished();
            if !notices.is_empty() || started.elapsed() > Duration::from_secs(20) {
                return notices;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_deletion_needs_its_preview_and_is_asked_again_afterwards() {
        let folder = tempfile::tempdir().expect("creates a directory");
        let usage = start(folder.path());
        let mut records = Records::default();
        assert!(!records.delete(Forget::Everything, &usage));

        let question = Question::Deletion(Forget::Everything);
        let entries = |count| move |reply: &Reply| matches!(reply, Reply::Deletion(known) if known.entries == count);
        wait(&mut records, &usage, &question, entries(1));
        assert!(records.delete(Forget::Everything, &usage));
        assert!(records.answers().deletion(Forget::Everything).is_none());
        wait(&mut records, &usage, &question, entries(0));
        assert_eq!(records.finished(), []);

        records.ask(Vec::new(), Some(&usage), Retention::default());
        assert!(records.answers().deletion(Forget::Everything).is_none());
    }

    #[test]
    fn dates_end_today_and_become_a_report() {
        let folder = tempfile::tempdir().expect("creates a directory");
        let usage = start(folder.path());
        let mut records = Records::default();
        let today = jiff::Timestamp::now()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .date();
        let day = |ago: i64| today.saturating_sub(jiff::Span::new().days(ago));
        let question = Question::Dates {
            scope: PlanScope::Automatic,
            first_day: day(9),
            last_day: day(-30),
        };
        wait(&mut records, &usage, &question, |_| true);
        let periods = records.answers().usage(&question).expect("known");
        let periods = periods.expect("no error").clone();
        let (whole, used) = periods.whole.expect("has a total");
        assert!(whole.first_day == day(9) && whole.last_day() >= today);
        assert_eq!(used.usage.total(), 1_100);
        assert!((10..=11).contains(&periods.parts.len()));
        let sum: u64 = periods.parts.iter().map(|(_, day)| day.usage.total()).sum();
        assert_eq!(sum, 1_100);

        let report = Report {
            title: "Data usage".to_owned(),
            scope: PlanScope::Automatic,
            period: whole,
            format: ReportFormat::Csv,
        };
        records.export(report, folder.path().to_owned(), &usage);
        let notices = wait_for_job(&mut records);
        let [notice] = notices.as_slice() else {
            panic!("{notices:?}");
        };
        assert!(notice.done, "{notice:?}");
        let name = notice.text.rsplit(' ').next().expect("a name");
        // The name is enough. The folder is not repeated, because it can hold a user's name.
        assert!(folder.path().join(name).is_file(), "{}", notice.text);
    }

    #[test]
    fn without_a_history_every_question_gets_a_reason() {
        let mut records = Records::default();
        let questions = vec![Question::Deletion(Forget::Everything)];
        records.ask(questions, None, Retention::default());
        let known = records.answers().deletion(Forget::Everything);
        assert!(known.is_some_and(|known| known.is_err()));
    }
}
