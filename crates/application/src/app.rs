use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use slothbar_core::settings::{Settings, ThemeChoice};
use slothbar_core::{Clock, DemandGuard, Engine, SessionId, SystemClock, Topic};
use slothbar_network::{SharedQuality, SharedSelection};
use slothbar_storage::{History, TrafficRecorder, load_settings};
use slothbar_theme::{Density, Mode};
use slothbar_ui::overview;

/// Connects the engine, storage and views.
pub struct App {
    engine: Engine,
    clock: Arc<dyn Clock>,
    settings: Settings,
    notice: Option<String>,
    applied_theme: Option<Mode>,
    // Held so that these topics stay measured while the window exists.
    _demand: Vec<DemandGuard>,
}

impl App {
    /// Starts monitoring and connects it to the window.
    pub fn new(
        creation: &eframe::CreationContext<'_>,
    ) -> Result<Box<Self>, Box<dyn Error + Send + Sync>> {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
        let mut notices = Vec::new();
        let directory = data_directory().map_err(|error| notices.push(error)).ok();

        let settings = directory
            .as_deref()
            .map_or_else(Settings::default, |directory| {
                load_settings(&directory.join("settings.toml")).unwrap_or_else(|error| {
                    notices.push(format!("Using default settings: {error}"));
                    Settings::default()
                })
            });
        slothbar_theme::install_fonts(&creation.egui_ctx);

        let selection = SharedSelection::default();
        selection.set(settings.network.clone());
        let quality = SharedQuality::default();
        quality.set(settings.quality.clone());
        let context = creation.egui_ctx.clone();
        let mut builder = Engine::builder()
            .clock(Arc::clone(&clock))
            .sampling(settings.sampling.clone())
            .collectors(slothbar_collectors::all())
            .collectors(slothbar_hardware::all())
            .collectors(slothbar_network::all(selection, quality))
            // Several topics finish together, so let one repaint cover them.
            .on_change(move || context.request_repaint_after(Duration::from_millis(50)));
        if let Some(directory) = &directory {
            match open_history(directory) {
                Ok(history) => {
                    let session = SessionId(clock.now().unix_millis);
                    builder = builder.sink(TrafficRecorder::new(history, session));
                }
                Err(error) => notices.push(format!("History is not being saved: {error}")),
            }
        }
        let engine = builder.start()?;
        let demand = [
            Topic::Cpu,
            Topic::Memory,
            Topic::Gpu,
            Topic::Network,
            Topic::Processes,
        ]
        .into_iter()
        // Outages are found only while the checks run, so they do not depend on a view.
        .chain(settings.quality.enabled.then_some(Topic::Quality))
        .map(|topic| engine.request(topic))
        .collect();
        Ok(Box::new(Self {
            engine,
            clock,
            settings,
            notice: (!notices.is_empty()).then(|| notices.join(" ")),
            applied_theme: None,
            _demand: demand,
        }))
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let mode = mode(self.settings.theme, ui.ctx());
        if self.applied_theme != Some(mode) {
            slothbar_theme::apply(ui.ctx(), mode, Density::default(), false);
            self.applied_theme = Some(mode);
        }
        let snapshot = self.engine.snapshot();
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(notice) = &self.notice {
                ui.colored_label(ui.visuals().warn_fg_color, notice);
            }
            overview(ui, &snapshot, self.clock.now(), &self.settings);
        });
    }
}

/// The palette for the user's choice, following the system where asked to.
fn mode(choice: ThemeChoice, context: &egui::Context) -> Mode {
    match choice {
        ThemeChoice::Light => Mode::Light,
        ThemeChoice::Dark => Mode::Dark,
        ThemeChoice::HighContrast => Mode::HighContrast,
        ThemeChoice::System => match context.system_theme() {
            Some(egui::Theme::Dark) => Mode::Dark,
            _ => Mode::Light,
        },
    }
}

/// The folder for settings and history, created if needed. `SLOTHBAR_DATA_DIR` overrides it.
fn data_directory() -> Result<PathBuf, String> {
    let directory = match std::env::var_os("SLOTHBAR_DATA_DIR") {
        Some(directory) => PathBuf::from(directory),
        None => {
            default_data_directory().ok_or("No home folder was found, so nothing will be saved.")?
        }
    };
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("The data folder could not be created: {error}."))?;
    Ok(directory)
}

fn default_data_directory() -> Option<PathBuf> {
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    if cfg!(windows) {
        absolute("LOCALAPPDATA").map(|path| path.join("SlothBar"))
    } else if cfg!(target_os = "macos") {
        std::env::home_dir().map(|home| home.join("Library/Application Support/SlothBar"))
    } else {
        absolute("XDG_DATA_HOME")
            .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))
            .map(|path| path.join("slothbar"))
    }
}

fn open_history(directory: &Path) -> Result<History, slothbar_storage::StorageError> {
    History::open(&directory.join("history.db"))
}
