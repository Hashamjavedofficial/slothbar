//! Waiting on the thread of the user interface while no window is open.

use std::time::Duration;

use crate::ShellError;

/// Wakes a waiting thread. A ring before the wait is not lost, and several count as one.
///
/// On Windows the waiting thread keeps answering messages. That matters on the thread of the user
/// interface: its closed windows go away only then, and a program that sends a message to every
/// window, or Windows itself at sign-out, would otherwise wait for this thread.
pub struct Bell(os_bell::Bell);

impl Bell {
    /// Creates a bell that has not rung.
    pub fn new() -> Result<Self, ShellError> {
        os_bell::Bell::new().map(Self)
    }

    /// Wakes the thread that waits, or the next one that does.
    pub fn ring(&self) {
        self.0.ring();
    }

    /// Waits for a ring, or until `limit` has passed. It can also return early.
    pub fn wait(&self, limit: Option<Duration>) {
        self.0.wait(limit);
    }
}

#[cfg(windows)]
use crate::os::bell as os_bell;

#[cfg(not(windows))]
mod os_bell {
    use std::sync::{Condvar, Mutex, PoisonError};
    use std::time::Duration;

    use crate::ShellError;

    #[derive(Default)]
    pub(super) struct Bell {
        rung: Mutex<bool>,
        changed: Condvar,
    }

    impl Bell {
        #[expect(clippy::unnecessary_wraps, reason = "it can fail on Windows")]
        pub(super) fn new() -> Result<Self, ShellError> {
            Ok(Self::default())
        }

        pub(super) fn ring(&self) {
            *self.rung.lock().unwrap_or_else(PoisonError::into_inner) = true;
            self.changed.notify_one();
        }

        pub(super) fn wait(&self, limit: Option<Duration>) {
            let rung = self.rung.lock().unwrap_or_else(PoisonError::into_inner);
            let mut rung = match limit {
                None => self
                    .changed
                    .wait_while(rung, |rung| !*rung)
                    .unwrap_or_else(PoisonError::into_inner),
                Some(limit) => {
                    self.changed
                        .wait_timeout_while(rung, limit, |rung| !*rung)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
            };
            *rung = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_ring_ends_one_wait_even_if_it_came_first() {
        let bell = Arc::new(Bell::new().expect("a bell"));
        bell.ring();
        bell.ring();
        bell.wait(None);

        let started = Instant::now();
        let limit = Duration::from_millis(50);
        bell.wait(Some(limit));
        // Windows counts in steps of about 16 ms.
        assert!(started.elapsed() >= limit / 2);

        let other = Arc::clone(&bell);
        let ringer = std::thread::spawn(move || other.ring());
        bell.wait(None);
        ringer.join().expect("the bell has rung");
    }
}
