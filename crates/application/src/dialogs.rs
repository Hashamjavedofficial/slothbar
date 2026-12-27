//! The system's dialogs for exporting and importing settings and for saving reports.
//!
//! Dialogs are created on the window's thread, which macOS requires, and awaited on another one, so
//! that measurements stay on screen while a dialog is open.

use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;

use rfd::AsyncFileDialog;
use slothbar_core::settings::Settings;
use slothbar_storage::{load_settings, save_settings};

use crate::records::Report;

/// Far more than any settings file. A larger file was chosen by mistake.
const MAX_SIZE: u64 = 1 << 20;

/// What came out of a dialog.
pub enum Answer {
    /// The user closed the dialog, or the file was saved.
    Nothing,
    /// Settings from a file, to show before they are used.
    Import(Box<Settings>),
    /// Where to save a report.
    ReportInto(Box<Report>, PathBuf),
    /// Where to save the reports on a schedule.
    ReportFolder(PathBuf),
    /// Something went wrong.
    Problem(String),
}

/// At most one dialog.
#[derive(Default)]
pub struct Dialogs {
    open: Option<Receiver<Answer>>,
}

impl Dialogs {
    /// Asks where to save `settings`, without anything that belongs to this computer.
    pub fn export(&mut self, settings: &Settings, repaint: egui::Context) {
        let settings = settings.portable();
        let dialog = dialog().set_file_name("slothbar-settings.toml").save_file();
        self.wait_for(repaint, async move {
            let Some(file) = dialog.await else {
                return Answer::Nothing;
            };
            match save_settings(file.path(), &settings) {
                Ok(()) => Answer::Nothing,
                Err(error) => Answer::Problem(format!("The file could not be saved: {error}")),
            }
        });
    }

    /// Asks for a file and reads it.
    pub fn import(&mut self, repaint: egui::Context) {
        let dialog = dialog().pick_file();
        self.wait_for(repaint, async move {
            match dialog.await {
                Some(file) => read(file.path()),
                None => Answer::Nothing,
            }
        });
    }

    /// Asks for a folder for `report`.
    pub fn export_report(&mut self, report: Report, repaint: egui::Context) {
        let report = Box::new(report);
        self.choose_folder(repaint, |folder| Answer::ReportInto(report, folder));
    }

    /// Asks for the folder of reports on a schedule.
    pub fn report_folder(&mut self, repaint: egui::Context) {
        self.choose_folder(repaint, Answer::ReportFolder);
    }

    fn choose_folder(
        &mut self,
        repaint: egui::Context,
        then: impl FnOnce(PathBuf) -> Answer + Send + 'static,
    ) {
        let dialog = AsyncFileDialog::new().pick_folder();
        self.wait_for(repaint, async move {
            match dialog.await {
                Some(folder) => then(folder.path().to_owned()),
                None => Answer::Nothing,
            }
        });
    }

    /// The answer, once there is one.
    pub fn answer(&mut self) -> Option<Answer> {
        let answer = match self.open.as_ref()?.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Answer::Problem("The file dialog could not be opened.".to_owned())
            }
        };
        self.open = None;
        Some(answer)
    }

    fn wait_for(
        &mut self,
        repaint: egui::Context,
        answer: impl Future<Output = Answer> + Send + 'static,
    ) {
        if self.open.is_some() {
            return;
        }
        let (sender, receiver) = mpsc::channel();
        let waiting = std::thread::Builder::new()
            .name("dialog".to_owned())
            .spawn(move || {
                let _ = sender.send(block_on(answer));
                repaint.request_repaint();
            });
        // Without a thread the sender is gone, which `answer` reports.
        if let Err(error) = waiting {
            tracing::warn!(%error, "no thread for a dialog");
        }
        self.open = Some(receiver);
    }
}

fn dialog() -> AsyncFileDialog {
    AsyncFileDialog::new().add_filter("SlothBar settings", &["toml"])
}

fn read(path: &Path) -> Answer {
    let problem = |detail: &dyn std::fmt::Display| {
        Answer::Problem(format!("The file is not usable as settings: {detail}"))
    };
    match fs::metadata(path) {
        Err(error) => return problem(&error),
        Ok(file) if file.len() > MAX_SIZE => return problem(&"it is too large"),
        Ok(_) => {}
    }
    match load_settings(path) {
        Ok(settings) => Answer::Import(Box::new(settings)),
        Err(error) => problem(&error),
    }
}

/// Runs a future to its end on this thread.
fn block_on<T>(future: impl Future<Output = T>) -> T {
    struct Unpark(Thread);

    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }

    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_settings_file_can_be_imported() {
        let directory = tempfile::tempdir().expect("creates a directory");
        let path = directory.path().join("chosen.toml");
        assert!(matches!(read(&path), Answer::Problem(_)));
        fs::write(&path, "not settings").expect("writes");
        assert!(matches!(read(&path), Answer::Problem(_)));
        save_settings(&path, &Settings::default()).expect("saves");
        assert!(matches!(read(&path), Answer::Import(_)));
        let file = fs::File::create(&path).expect("creates");
        file.set_len(MAX_SIZE + 1).expect("grows");
        assert!(matches!(read(&path), Answer::Problem(_)));
    }

    #[test]
    fn a_future_that_is_woken_from_elsewhere_finishes() {
        let mut started = false;
        let value = block_on(std::future::poll_fn(|context| {
            if started {
                return Poll::Ready(7);
            }
            started = true;
            let waker = context.waker().clone();
            std::thread::spawn(move || waker.wake());
            Poll::Pending
        }));
        assert_eq!(value, 7);
    }
}
