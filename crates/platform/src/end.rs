//! Requests to end the program that come from outside, such as signing out.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::ShellError;
use crate::tray::Wake;

/// Notices when the system asks the program to end, so that it can save first.
pub struct EndRequest(Arc<AtomicBool>);

impl EndRequest {
    /// Starts to listen for `SIGTERM` and `SIGINT` on Linux and macOS. Windows sends its request
    /// through the tray icon instead. `wake` is called when [`Self::received`] becomes true. A
    /// second signal ends the program at once.
    ///
    /// # Errors
    ///
    /// Returns [`ShellError::System`] when the system does not allow it. The program then ends
    /// without saving first.
    pub fn listen(wake: Wake) -> Result<Self, ShellError> {
        let requested = Arc::new(AtomicBool::new(false));
        #[cfg(unix)]
        crate::unix::watch_end(Arc::clone(&requested), wake)?;
        #[cfg(not(unix))]
        drop(wake);
        Ok(Self(requested))
    }

    /// Whether the program was asked to end.
    #[must_use]
    pub fn received(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
