//! Closing other programs at the user's request.
//!
//! Nothing here acts on its own. A program is ended only after the user has confirmed it, and
//! programs that the desktop needs are refused.

use crate::sample::ProcessKey;

/// How a program is ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// It is asked to close, as its own close button does. It can save first, ask the user or
    /// refuse.
    Ask,
    /// The system ends it at once, and what was not saved is lost.
    Force,
}

/// A confirmed request to end the processes of one program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndRequest {
    /// What to end. The topmost process comes first. Each start stamp is checked again, so that a
    /// reused process id never ends another program.
    pub processes: Vec<ProcessKey>,
    /// How.
    pub how: Ending,
}

/// Why a program was not ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndRefusal {
    /// The system or the desktop needs it, or it is SlothBar.
    Protected,
    /// The system does not allow this user to end it.
    Denied,
    /// It has no window to close, so it can only be ended at once.
    NoWindow,
    /// This system offers no way.
    Unsupported,
    /// The system reported an error.
    Failed(String),
}

/// Answers whether a process may be offered for ending, from its id and its executable's name.
pub type MayEnd<'a> = &'a dyn Fn(ProcessKey, &str) -> bool;
