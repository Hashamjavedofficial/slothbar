use std::cell::RefCell;
use std::rc::Rc;

use slothbar_core::settings::ThemeChoice;
use slothbar_core::{DemandGuard, Topic};
use slothbar_theme::{Density, Mode};
use slothbar_ui::overview;

use crate::background::Background;
use crate::tray::Request;

/// macOS runs its menu bar on the main event loop, so the window is hidden there and not closed.
const HIDES_WINDOW: bool = cfg!(target_os = "macos");

/// How a window ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ending {
    /// The user closed the window.
    #[default]
    Closed,
    /// The user quit SlothBar.
    Quit,
}

/// The main window. It exists only while it is open.
pub struct App {
    background: Rc<RefCell<Background>>,
    ending: Rc<RefCell<Ending>>,
    hidden: bool,
    applied_theme: Option<Mode>,
    // Held so that these topics stay measured while the window is visible.
    demand: Vec<DemandGuard>,
}

impl App {
    /// Connects the window to what is already running. The window tells `ending` why it closed.
    pub fn new(
        creation: &eframe::CreationContext<'_>,
        background: Rc<RefCell<Background>>,
        ending: Rc<RefCell<Ending>>,
        hidden: bool,
    ) -> Self {
        slothbar_theme::install_fonts(&creation.egui_ctx);
        {
            let mut background = background.borrow_mut();
            background.waker.set_window(Some(creation.egui_ctx.clone()));
            background.show_tray();
        }
        let mut app = Self {
            background,
            ending,
            hidden: false,
            applied_theme: None,
            demand: Vec::new(),
        };
        app.set_hidden(&creation.egui_ctx, hidden);
        app
    }

    /// Shows the window in front, or hides it and stops what only it needs.
    fn set_hidden(&mut self, context: &egui::Context, hidden: bool) {
        self.hidden = hidden;
        context.send_viewport_cmd(egui::ViewportCommand::Visible(!hidden));
        if hidden {
            self.demand.clear();
        } else {
            context.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            context.send_viewport_cmd(egui::ViewportCommand::Focus);
            let background = self.background.borrow();
            self.demand = [
                Topic::Cpu,
                Topic::Memory,
                Topic::Gpu,
                Topic::Network,
                Topic::Processes,
            ]
            .map(|topic| background.engine.request(topic))
            .into();
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, context: &egui::Context, _: &mut eframe::Frame) {
        let requests = self.background.borrow_mut().poll();
        for request in requests {
            match request {
                Request::Quit => {
                    *self.ending.borrow_mut() = Ending::Quit;
                    context.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                // The settings screen and the overlays will open here. The window is the closest
                // view until they exist.
                Request::Open | Request::Settings | Request::Overlay(_) => {
                    self.set_hidden(context, false);
                }
                Request::TogglePause => {}
            }
        }
        let quitting = *self.ending.borrow() == Ending::Quit;
        if HIDES_WINDOW
            && !quitting
            && context.input(|input| input.viewport().close_requested())
            && self.background.borrow().tray_available()
        {
            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.set_hidden(context, true);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let background = self.background.borrow();
        let mode = mode(background.settings.theme, ui.ctx());
        if self.applied_theme != Some(mode) {
            slothbar_theme::apply(ui.ctx(), mode, Density::default(), false);
            self.applied_theme = Some(mode);
        }
        let snapshot = background.engine.snapshot();
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(notice) = &background.notice {
                ui.colored_label(ui.visuals().warn_fg_color, notice);
            }
            overview(ui, &snapshot, background.clock.now(), &background.settings);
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
