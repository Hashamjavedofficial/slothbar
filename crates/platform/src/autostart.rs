//! Starting with the desktop session.
//!
//! The entry belongs to the current user and never needs administrator rights.

use std::path::Path;

use crate::{ShellError, os};

/// Whether SlothBar starts at sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutostartState {
    /// It does not start by itself.
    Disabled,
    /// It starts at sign-in.
    Enabled,
    /// An entry exists but starts a different copy, such as one that was moved or deleted.
    /// Enabling again repairs it.
    EnabledElsewhere,
}

/// The sign-in entry of the current user.
pub trait Autostart {
    /// The entry as the system has it now. The user can change it outside SlothBar, so do not
    /// keep a copy of it in the settings.
    ///
    /// # Errors
    ///
    /// Returns an error when the entry cannot be read.
    fn state(&self) -> Result<AutostartState, ShellError>;

    /// Creates or removes the entry.
    ///
    /// # Errors
    ///
    /// Returns an error when the system refuses. The entry then stays as it was.
    fn set(&self, enabled: bool) -> Result<(), ShellError>;
}

/// The argument that the entry passes, so that SlothBar starts in the tray without its window.
pub const BACKGROUND_ARGUMENT: &str = "--background";

/// The sign-in entry for `executable`, which is normally `std::env::current_exe()`.
///
/// # Errors
///
/// Returns [`ShellError::Unsupported`] on a system without an implementation, and
/// [`ShellError::System`] when the user's folders cannot be found.
pub fn for_executable(executable: &Path) -> Result<Box<dyn Autostart>, ShellError> {
    os::autostart(executable)
}
