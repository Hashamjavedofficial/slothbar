//! Saves settings without making the window wait for the disk.

use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use slothbar_core::settings::Settings;
use slothbar_storage::save_settings;

/// The settings file. Dropping it waits until the last change is saved.
pub struct SettingsFile {
    path: PathBuf,
    worker: Option<(Sender<Settings>, JoinHandle<()>)>,
}

impl SettingsFile {
    pub const fn new(path: PathBuf) -> Self {
        Self { path, worker: None }
    }

    /// Saves `settings`, unless a newer change arrives before the disk is ready.
    pub fn save(&mut self, settings: Settings) {
        let settings = match &self.worker {
            Some((sender, _)) => match sender.send(settings) {
                Ok(()) => return,
                Err(unsent) => unsent.0,
            },
            None => settings,
        };
        let (sender, changes) = mpsc::channel::<Settings>();
        let path = self.path.clone();
        let started = thread::Builder::new()
            .name("settings".to_owned())
            .spawn(move || {
                while let Ok(mut settings) = changes.recv() {
                    while let Ok(newer) = changes.try_recv() {
                        settings = newer;
                    }
                    if let Err(error) = save_settings(&path, &settings) {
                        tracing::warn!(%error, "settings were not saved");
                    }
                }
            });
        match started {
            Ok(worker) => {
                // The thread was just started, so it is still listening.
                let _ = sender.send(settings);
                self.worker = Some((sender, worker));
            }
            Err(error) => tracing::warn!(%error, "settings were not saved"),
        }
    }
}

impl Drop for SettingsFile {
    fn drop(&mut self) {
        if let Some((sender, worker)) = self.worker.take() {
            drop(sender);
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::settings::ThemeChoice;
    use slothbar_storage::load_settings;

    use super::*;

    #[test]
    fn the_last_change_is_on_disk_after_dropping() {
        let directory = std::env::temp_dir().join(format!("slothbar-test-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("creates a folder");
        let path = directory.join("settings.toml");
        let mut file = SettingsFile::new(path.clone());
        for theme in [ThemeChoice::Dark, ThemeChoice::Light, ThemeChoice::Dark] {
            file.save(Settings {
                theme,
                ..Settings::default()
            });
        }
        drop(file);
        let loaded = load_settings(&path).expect("loads");
        assert_eq!(loaded.theme, ThemeChoice::Dark);
        std::fs::remove_dir_all(&directory).expect("cleans up");
    }
}
