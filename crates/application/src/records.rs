//! Asks saved history what the window wants to know, without holding it up.

use slothbar_storage::{DeleteScope, DeletionPreview, StorageError};
use slothbar_ui::records::{Answers, Deletion, Forget, Question, Reply};
use slothbar_usage::{Answer, UsageQueries, UsageService};

type Known = (Reply, Option<DeletionPreview>);

struct Asked {
    question: Question,
    /// The age of the history that the question was last asked about.
    as_of: i64,
    loading: Option<Answer<Known>>,
    /// What the user saw before confirming a deletion.
    preview: Option<DeletionPreview>,
}

/// Open questions and running deletions.
#[derive(Default)]
pub struct Records {
    asked: Vec<Asked>,
    answers: Answers,
    jobs: Vec<(&'static str, Answer<()>)>,
}

impl Records {
    /// What is known so far.
    pub const fn answers(&self) -> &Answers {
        &self.answers
    }

    /// Asks `questions`, asks again when history was renewed, and forgets all others. An earlier
    /// answer stays until the new one arrives.
    pub fn ask(&mut self, questions: Vec<Question>, usage: Option<&UsageService>) {
        self.asked
            .retain(|asked| questions.contains(&asked.question));
        self.answers
            .0
            .retain(|(question, _)| questions.contains(question));
        let Some(usage) = usage else {
            let missing = |question| (question, Err("Nothing is being saved".to_owned()));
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
                asked.loading =
                    Some(usage.query(move |queries, now| answer(queries, now, &question)));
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
        let job = usage.delete(preview);
        self.jobs.push(("History could not be deleted", job));
        true
    }

    /// Failures of finished jobs.
    pub fn failures(&mut self) -> Vec<String> {
        let mut failures = Vec::new();
        self.jobs.retain_mut(|(problem, job)| match job.get() {
            None => true,
            Some(result) => {
                if let Err(error) = result {
                    failures.push(format!("{problem}: {error}"));
                }
                false
            }
        });
        failures
    }
}

fn answer(queries: &UsageQueries, _now: i64, question: &Question) -> Result<Known, StorageError> {
    match question {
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
            Ok((Reply::Deletion(deletion), Some(preview)))
        }
    }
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

    fn wait(records: &mut Records, usage: &UsageService, wanted: u64) {
        let question = Question::Deletion(Forget::Everything);
        let started = Instant::now();
        loop {
            records.ask(vec![question.clone()], Some(usage));
            let known = records.answers().deletion(Forget::Everything);
            if known.is_some_and(|known| known.is_ok_and(|known| known.entries == wanted)) {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "{known:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_deletion_needs_its_preview_and_is_asked_again_afterwards() {
        let folder = tempfile::tempdir().expect("creates a directory");
        let path = folder.path().join("history.db");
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
            system_zone: jiff::tz::TimeZone::UTC,
            demand: Demand::default(),
            notifier: Box::new(Silent),
            on_change: Box::new(|| {}),
        };
        let usage = UsageService::start(config, &Settings::default()).expect("starts");
        let mut records = Records::default();
        assert!(!records.delete(Forget::Everything, &usage));

        wait(&mut records, &usage, 1);
        assert!(records.delete(Forget::Everything, &usage));
        assert!(records.answers().deletion(Forget::Everything).is_none());
        wait(&mut records, &usage, 0);
        assert_eq!(records.failures(), Vec::<String>::new());

        records.ask(Vec::new(), Some(&usage));
        assert!(records.answers().deletion(Forget::Everything).is_none());
    }

    #[test]
    fn without_a_history_every_question_gets_a_reason() {
        let mut records = Records::default();
        records.ask(vec![Question::Deletion(Forget::Everything)], None);
        let known = records.answers().deletion(Forget::Everything);
        assert!(known.is_some_and(|known| known.is_err()));
    }
}
