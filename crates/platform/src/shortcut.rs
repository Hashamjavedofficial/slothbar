//! Keyboard shortcuts that work while another program is in front.

use slothbar_core::shortcut::{ShortcutAction, Shortcuts};

use crate::tray::Wake;
use crate::{ShellError, os};

/// Listens for shortcuts. Dropping it gives them back to other programs.
pub trait ShortcutListener: Send {
    /// Replaces all shortcuts. This never waits. Afterwards [`ShortcutListener::problems`] can
    /// change, and `wake` is called if it does.
    fn set(&mut self, shortcuts: &Shortcuts);

    /// What was asked for since the last call, oldest first.
    ///
    /// The strip carries out [`ShortcutAction::FocusStrip`] itself, and it reports a metric that it
    /// shows as [`StripEvent::Activated`](crate::surface::StripEvent::Activated), like a click.
    /// They appear here only if the metric, or any metric, is not on the desktop now. The
    /// application can then open its window or an overlay without a place to start from.
    fn poll(&mut self) -> Vec<ShortcutAction>;

    /// The shortcuts that do not work now, with the reason in words for the user.
    fn problems(&self) -> Vec<(ShortcutAction, String)>;
}

/// Starts to listen, without any shortcut. `wake` is called when [`ShortcutListener::poll`] or
/// [`ShortcutListener::problems`] has something new.
///
/// # Errors
///
/// Returns [`ShellError::Unsupported`] on a system without an implementation, and
/// [`ShellError::System`] when the system does not allow it.
pub fn listen(wake: Wake) -> Result<Box<dyn ShortcutListener>, ShellError> {
    os::listen_for_shortcuts(wake)
}
