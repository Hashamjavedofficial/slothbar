//! Saves the settings on a thread of its own, so that a slow disk never holds up the window.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use slothbar_core::settings::Settings;
use slothbar_storage::{StorageError, save_settings};

/// Changes this close together, as from a slider, are saved once.
const QUIET: Duration = Duration::from_millis(400);

enum Job {
    Save(Box<Settings>),
    /// Move the file on disk out of the way first, because it could not be read.
    Replace(Box<Settings>),
}

/// The settings file and the thread that writes it.
pub struct SettingsFile {
    jobs: Option<Sender<Job>>,
    worker: Option<JoinHandle<()>>,
    problem: Arc<Mutex<Option<String>>>,
    /// Whether the file may be written. An unreadable file is left alone until the user decides.
    writable: bool,
}

impl SettingsFile {
    /// Prepares to write `path`. `report` is called after a failure that [`Self::problem`] returns.
    pub fn new(
        path: PathBuf,
        writable: bool,
        report: impl Fn() + Send + 'static,
    ) -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel();
        let problem = Arc::new(Mutex::new(None));
        let shared = Arc::clone(&problem);
        let worker = std::thread::Builder::new()
            .name("settings".to_owned())
            .spawn(move || {
                run(&path, &queue, |error| {
                    tracing::warn!(%error, "settings were not saved");
                    *shared.lock().unwrap_or_else(PoisonError::into_inner) =
                        Some(format!("Your settings could not be saved: {error}"));
                    report();
                });
            })?;
        Ok(Self {
            jobs: Some(jobs),
            worker: Some(worker),
            problem,
            writable,
        })
    }

    /// Saves `settings` soon, unless the file on disk could not be read.
    pub fn save(&self, settings: &Settings) {
        if self.writable {
            self.send(Job::Save(Box::new(settings.clone())));
        }
    }

    /// Keeps a copy of the unreadable file and starts a new one.
    pub fn replace(&mut self, settings: &Settings) {
        self.writable = true;
        self.send(Job::Replace(Box::new(settings.clone())));
    }

    /// The latest failure, once.
    pub fn problem(&self) -> Option<String> {
        self.problem
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn send(&self, job: Job) {
        // The worker only ends when the sender is dropped.
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

impl Drop for SettingsFile {
    /// Waits until the last change is on disk.
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(path: &Path, queue: &Receiver<Job>, failed: impl Fn(StorageError)) {
    while let Ok(mut job) = queue.recv() {
        let mut open = true;
        while open {
            match queue.recv_timeout(QUIET) {
                Ok(Job::Save(settings)) => {
                    job = match job {
                        Job::Save(_) => Job::Save(settings),
                        Job::Replace(_) => Job::Replace(settings),
                    }
                }
                Ok(replace) => job = replace,
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => open = false,
            }
        }
        let saved = match &job {
            Job::Save(settings) => save_settings(path, settings),
            Job::Replace(settings) => set_aside(path)
                .map_err(StorageError::from)
                .and_then(|()| save_settings(path, settings)),
        };
        if let Err(error) = saved {
            failed(error);
        }
    }
}

/// Renames the file at `path` to a name that is not taken.
fn set_aside(path: &Path) -> std::io::Result<()> {
    let mut number = 1;
    let copy = loop {
        let copy = path.with_extension(format!("unreadable-{number}.toml"));
        if !copy.try_exists()? {
            break copy;
        }
        number += 1;
    };
    match std::fs::rename(path, copy) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::settings::ThemeChoice;
    use slothbar_storage::load_settings;

    use super::*;

    fn dark() -> Settings {
        Settings {
            theme: ThemeChoice::Dark,
            ..Settings::default()
        }
    }

    #[test]
    fn the_last_change_is_on_disk_after_closing() {
        let directory = tempfile::tempdir().expect("creates a directory");
        let path = directory.path().join("settings.toml");
        let file = SettingsFile::new(path.clone(), true, || {}).expect("starts");
        file.save(&Settings::default());
        file.save(&dark());
        drop(file);
        assert_eq!(load_settings(&path).expect("loads"), dark());
    }

    #[test]
    fn an_unreadable_file_is_kept_until_it_is_replaced() {
        let directory = tempfile::tempdir().expect("creates a directory");
        let path = directory.path().join("settings.toml");
        std::fs::write(&path, "theme = 12").expect("writes");
        let mut file = SettingsFile::new(path.clone(), false, || {}).expect("starts");
        file.save(&dark());
        assert_eq!(std::fs::read_to_string(&path).expect("reads"), "theme = 12");
        file.replace(&dark());
        drop(file);
        assert_eq!(load_settings(&path).expect("loads"), dark());
        let copy = directory.path().join("settings.unreadable-1.toml");
        assert_eq!(std::fs::read_to_string(copy).expect("reads"), "theme = 12");
    }

    #[test]
    fn a_failure_is_reported_once() {
        let directory = tempfile::tempdir().expect("creates a directory");
        let path = directory.path().join("missing").join("settings.toml");
        let (told, failures) = mpsc::channel();
        let file = SettingsFile::new(path, true, move || {
            let _ = told.send(());
        })
        .expect("starts");
        file.save(&dark());
        let waited = failures.recv_timeout(Duration::from_secs(10));
        assert_eq!(waited, Ok(()));
        assert!(file.problem().is_some());
        assert_eq!(file.problem(), None);
    }
}
