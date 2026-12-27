//! Answers from saved history. Views say what they want to know, and the application asks in the
//! background and hands them the answers.

/// Something a page wants to know from saved history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// How much would be deleted.
    Deletion(Forget),
}

/// What an answer holds.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// To [`Question::Deletion`].
    Deletion(Deletion),
}

/// A part of the saved history that the user can delete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Forget {
    /// Which applications were running, and nothing else.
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
    pub fn get(&self, question: &Question) -> Option<&Result<Reply, String>> {
        self.0
            .iter()
            .find(|(asked, _)| asked == question)
            .map(|(_, answer)| answer)
    }

    /// How much `what` would delete, once that is known.
    #[must_use]
    pub fn deletion(&self, what: Forget) -> Option<Result<Deletion, &str>> {
        match self.get(&Question::Deletion(what))? {
            Ok(Reply::Deletion(deletion)) => Some(Ok(*deletion)),
            Err(error) => Some(Err(error)),
        }
    }
}
