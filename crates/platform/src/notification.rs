//! Desktop notifications.

use crate::{ShellError, os};

/// Shows a notification from SlothBar. The desktop decides whether it appears now, later or, if
/// the user turned it off, not at all.
///
/// # Errors
///
/// Returns an error if the desktop did not accept it. It can be shown again later.
pub fn show(title: &str, body: &str) -> Result<(), ShellError> {
    os::notify(title, body)
}
