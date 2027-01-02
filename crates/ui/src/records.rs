//! Answers from saved history. Views say what they want to know, and the application asks in the
//! background and hands them the answers.

use jiff::civil::Date;
use slothbar_analytics::TimeRange;
use slothbar_analytics::calendar::Period;
use slothbar_analytics::usage::RangeUsage;
use slothbar_analytics::view::{ConnectionHistory, DiskUse, PastActivity};
use slothbar_core::speed::SpeedTestResult;
use slothbar_core::usage::{Cycle, PlanScope};

/// How far back the results of speed tests are shown.
pub const SPEED_TEST_DAYS: i64 = 90;

/// Something a page wants to know from saved history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// Usage in the latest `count` periods of `cycle`, including the current one.
    Periods {
        /// Which adapters count.
        scope: PlanScope,
        /// The length of a period.
        cycle: Cycle,
        /// How many.
        count: usize,
    },
    /// Usage from one local day to another, and in each day or month between them.
    Dates {
        /// Which adapters count.
        scope: PlanScope,
        /// The first day.
        first_day: Date,
        /// The last day, which counts too.
        last_day: Date,
    },
    /// How reliable the internet connection was.
    Connection(TimeRange),
    /// What ran at a moment, in UTC milliseconds.
    Activity(i64),
    /// The speed tests of the last [`SPEED_TEST_DAYS`] days.
    SpeedTests,
    /// What programs read from and wrote to disks in the current period of this length.
    DiskUse(Cycle),
    /// Daily disk health and counter changes over the last 90 UTC days.
    DiskHistory,
    /// How much would be deleted.
    Deletion(Forget),
}

/// What an answer holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// To [`Question::Periods`] and [`Question::Dates`].
    Usage(Periods),
    /// To [`Question::Connection`].
    Connection(ConnectionHistory),
    /// To [`Question::Activity`].
    Activity(PastActivity),
    /// To [`Question::SpeedTests`], oldest first.
    SpeedTests(Vec<SpeedTestResult>),
    /// To [`Question::DiskUse`].
    DiskUse(DiskUse),
    /// Daily disk health and counter changes.
    DiskHistory(slothbar_core::disk::DiskHistory),
    /// To [`Question::Deletion`].
    Deletion(Deletion),
}

/// Usage in one period.
pub type UsedIn = (Period, RangeUsage);

/// Usage in periods that follow each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Periods {
    /// All of them together. Only for dates that the user chose.
    pub whole: Option<UsedIn>,
    /// Each one, oldest first.
    pub parts: Vec<UsedIn>,
}

/// A part of the saved history that the user can delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Forget {
    /// Which applications were running and what they read and wrote, and nothing else.
    Applications,
    /// All of it.
    Everything,
}

/// What a deletion would remove.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Deletion {
    /// Bytes of traffic whose record would be gone.
    pub traffic_bytes: u64,
    /// Saved entries for traffic, processor use and other readings.
    pub entries: u64,
    /// Saved entries for applications.
    pub applications: u64,
}

/// The answers that have arrived.
#[derive(Clone, Debug, Default)]
pub struct Answers(pub Vec<(Question, Result<Reply, String>)>);

impl Answers {
    /// The answer to `question`, or `None` while it is being worked on.
    #[must_use]
    pub fn get(&self, question: &Question) -> Option<Result<&Reply, &str>> {
        self.0
            .iter()
            .find(|(asked, _)| asked == question)
            .map(|(_, answer)| answer.as_ref().map_err(String::as_str))
    }

    /// Saved results of speed tests, oldest first. Empty until they are known.
    #[must_use]
    pub fn speed_tests(&self) -> &[SpeedTestResult] {
        match self.get(&Question::SpeedTests) {
            Some(Ok(Reply::SpeedTests(results))) => results,
            _ => &[],
        }
    }

    /// How much `what` would delete, once that is known.
    #[must_use]
    pub fn deletion(&self, what: Forget) -> Option<Result<Deletion, &str>> {
        match self.get(&Question::Deletion(what))? {
            Ok(Reply::Deletion(deletion)) => Some(Ok(*deletion)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        }
    }

    /// Usage in the periods that `question` is about.
    #[must_use]
    pub fn usage(&self, question: &Question) -> Option<Result<&Periods, &str>> {
        match self.get(question)? {
            Ok(Reply::Usage(periods)) => Some(Ok(periods)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        }
    }

    /// What programs read and wrote in the period that `question` is about.
    #[must_use]
    pub fn disk_use(&self, question: &Question) -> Option<Result<&DiskUse, &str>> {
        match self.get(question)? {
            Ok(Reply::DiskUse(used)) => Some(Ok(used)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        }
    }

    /// How reliable the connection was during `range`.
    #[must_use]
    pub fn connection(&self, range: TimeRange) -> Option<Result<&ConnectionHistory, &str>> {
        match self.get(&Question::Connection(range))? {
            Ok(Reply::Connection(history)) => Some(Ok(history)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        }
    }

    /// What ran at a moment, or why that is unknown.
    #[must_use]
    pub fn activity(&self, at: i64) -> Option<Result<&PastActivity, &str>> {
        match self.get(&Question::Activity(at))? {
            Ok(Reply::Activity(activity)) => Some(Ok(activity)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        }
    }
}
