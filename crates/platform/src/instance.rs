//! One running copy per user.
//!
//! With its window closed, SlothBar keeps running in the tray. Starting it again must bring that
//! copy back, because two copies would show two icons and record traffic twice.

use std::path::Path;

use crate::tray::Wake;
use crate::{ShellError, os};

/// The result of [`claim`].
pub enum Claim {
    /// This is the only copy. Keep the value until the application exits.
    Only(Box<dyn Instance>),
    /// Another copy is running and has been asked to show its window. Exit now.
    AlreadyRunning,
}

/// The claim held by the running copy. Dropping it lets another copy start.
pub trait Instance: Send {
    /// Whether another start asked for the window since the last call.
    fn open_requested(&mut self) -> bool;
}

/// Becomes the only copy that uses `data_directory`, or asks the running copy to open.
///
/// `wake` is called when [`Instance::open_requested`] has something new.
///
/// # Errors
///
/// Returns [`ShellError::Unsupported`] on a system without an implementation, and
/// [`ShellError::System`] when the folder cannot be used. The application can then run without
/// this protection.
pub fn claim(data_directory: &Path, wake: Wake) -> Result<Claim, ShellError> {
    os::claim_instance(data_directory, wake)
}
