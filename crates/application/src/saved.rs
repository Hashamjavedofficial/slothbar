//! Opens saved history, also when that works only some time after the start.
//!
//! A full disk is the usual reason why it fails. Without another attempt, nothing would be saved
//! until the next start, even when there is space again.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use slothbar_core::{ObservationSink, SinkError, Update};
use slothbar_storage::{History, Recorder, Recovery, StorageError};

const RETRY_INTERVAL: Duration = Duration::from_secs(60);

/// Records from the moment there is a [`Recorder`].
#[derive(Clone, Default)]
pub struct Recording(Arc<OnceLock<Recorder>>);

impl Recording {
    /// The recorder, once history is open.
    pub fn recorder(&self) -> Option<&Recorder> {
        self.0.get()
    }

    /// Starts to record. Only the first call has an effect.
    pub fn begin(&self, recorder: Recorder) {
        let _ = self.0.set(recorder);
    }
}

impl ObservationSink for Recording {
    fn observe(&mut self, update: &Update) -> Result<(), SinkError> {
        self.recorder()
            .cloned()
            .map_or(Ok(()), |mut recorder| recorder.observe(update))
    }

    fn flush(&mut self) -> Result<(), SinkError> {
        self.recorder()
            .cloned()
            .map_or(Ok(()), |mut recorder| recorder.flush())
    }
}

/// An opened history, and what had to be done for it.
pub type Opened = (History, Option<Recovery>);

/// Tries again to open history that could not be opened.
pub struct Reopening {
    path: PathBuf,
    next: Instant,
    /// The attempt that is running.
    attempt: Option<Receiver<Result<Opened, StorageError>>>,
}

impl Reopening {
    /// Tries again in a minute.
    pub fn new(path: &Path) -> Self {
        Self {
            path: path.to_owned(),
            next: Instant::now() + RETRY_INTERVAL,
            attempt: None,
        }
    }

    /// The database.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The history, if an attempt succeeded. Starts the next attempt when it is time. `wake` is
    /// called when an attempt has ended. This never waits for the disk.
    pub fn poll(&mut self, now: Instant, wake: impl FnOnce() + Send + 'static) -> Option<Opened> {
        match self.attempt.as_ref().map(Receiver::try_recv) {
            Some(Err(TryRecvError::Empty)) => return None,
            Some(Ok(Ok(opened))) => {
                self.attempt = None;
                return Some(opened);
            }
            Some(Ok(Err(error))) => {
                tracing::info!(%error, "history still cannot be opened");
                self.attempt = None;
            }
            Some(Err(TryRecvError::Disconnected)) => self.attempt = None,
            None => {}
        }
        if now < self.next {
            return None;
        }
        self.next = now + RETRY_INTERVAL;
        let (sender, attempt) = mpsc::channel();
        let path = self.path.clone();
        let started = std::thread::Builder::new()
            .name("history".to_owned())
            .spawn(move || {
                // The receiver is gone when SlothBar has quit meanwhile.
                let _ = sender.send(History::open_or_recover(&path));
                wake();
            });
        match started {
            Ok(_) => self.attempt = Some(attempt),
            Err(error) => tracing::warn!(%error, "history was not opened"),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn history_opens_once_the_problem_is_gone() {
        let folder = tempfile::tempdir().expect("creates a directory");
        // The folder of the database is a file, so opening fails.
        let blocked = folder.path().join("data");
        fs::write(&blocked, "").expect("writes");
        let path = blocked.join("history.db");
        assert!(History::open_or_recover(&path).is_err());

        let mut reopening = Reopening::new(&path);
        let start = Instant::now();
        assert!(reopening.poll(start, || {}).is_none());
        assert!(reopening.attempt.is_none(), "too early");

        let mut attempt = |minutes: u32| {
            let now = start + RETRY_INTERVAL * minutes + Duration::from_secs(1);
            let (sender, done) = mpsc::channel();
            let wake = move || {
                let _ = sender.send(());
            };
            assert!(reopening.poll(now, wake).is_none());
            done.recv_timeout(Duration::from_secs(20)).expect("ends");
            reopening.poll(now, || {}).is_some()
        };
        assert!(!attempt(1));
        fs::remove_file(&blocked).expect("removes");
        fs::create_dir(&blocked).expect("creates");
        assert!(attempt(2));
    }
}
