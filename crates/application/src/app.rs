use std::cell::RefCell;
use std::rc::Rc;

use slothbar_core::settings::{DensityChoice, ThemeChoice};
use slothbar_core::{DemandGuard, Topic};
use slothbar_theme::{Density, Mode};
use slothbar_ui::overview;

use crate::background::Background;
use crate::surfaces::Surfaces;
use crate::tray::Request;

/// macOS runs its menu bar on the main event loop, so the window is hidden there and not closed.
const STAYS_HIDDEN: bool = cfg!(target_os = "macos");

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
    /// What was asked for before there was a window.
    first: Vec<Request>,
    surfaces: Surfaces,
    hidden: bool,
    closing: bool,
    applied_theme: Option<(Mode, Density, bool)>,
    // Held so that these topics stay measured while the window is visible.
    demand: Vec<DemandGuard>,
}

impl App {
    /// Connects the window to what is already running. The window tells `ending` why it closed.
    pub fn new(
        creation: &eframe::CreationContext<'_>,
        background: Rc<RefCell<Background>>,
        ending: Rc<RefCell<Ending>>,
        first: Vec<Request>,
    ) -> Self {
        slothbar_theme::install_fonts(&creation.egui_ctx);
        let surfaces = {
            let mut background = background.borrow_mut();
            background.waker.set_window(Some(creation.egui_ctx.clone()));
            background.show_tray();
            Surfaces::new(&background)
        };
        Self {
            background,
            ending,
            first,
            surfaces,
            hidden: true,
            closing: false,
            applied_theme: None,
            demand: Vec::new(),
        }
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
        let mut requests = std::mem::take(&mut self.first);
        requests.extend(self.background.borrow_mut().poll());
        for request in requests {
            match request {
                Request::Quit => {
                    *self.ending.borrow_mut() = Ending::Quit;
                    self.closing = true;
                    context.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Request::Overlay(metric) => {
                    let opened = self.surfaces.activate(metric, &self.background.borrow());
                    if !opened {
                        self.set_hidden(context, false);
                    }
                    context.request_repaint();
                }
                // The settings screen will open here. The window is the closest view until it
                // exists.
                Request::Open | Request::Settings => self.set_hidden(context, false),
                Request::TogglePause => {}
            }
        }
        let stays = STAYS_HIDDEN && self.background.borrow().tray_available();
        if !self.closing
            && context.input(|input| input.viewport().close_requested())
            // Overlays are drawn by the same event loop, and pinned ones outlast this window.
            && (stays || self.surfaces.is_open())
        {
            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.set_hidden(context, true);
        }
        if self.hidden && !stays && !self.closing && !self.surfaces.is_open() {
            // The last overlay is gone, so free the graphics memory.
            self.closing = true;
            context.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.hidden {
            self.surfaces.keep_painting(context);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let mut background = self.background.borrow_mut();
        let mode = mode(background.settings.theme, ui.ctx());
        let density = match background.settings.density {
            DensityChoice::Compact => Density::Compact,
            DensityChoice::Comfortable => Density::Comfortable,
        };
        let look = (mode, density, background.settings.reduced_motion);
        if self.applied_theme != Some(look) {
            slothbar_theme::apply(ui.ctx(), look.0, look.1, look.2);
            self.applied_theme = Some(look);
        }
        let show_window = self.surfaces.show(ui.ctx(), &mut background, mode, density);
        if self.hidden {
            drop(background);
            if show_window {
                self.set_hidden(ui.ctx(), false);
            }
            return;
        }
        let snapshot = background.engine.snapshot();
        let mut activated = None;
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(notice) = &background.notice {
                ui.colored_label(ui.visuals().warn_fg_color, notice);
            }
            activated = overview(ui, &snapshot, background.clock.now(), &background.settings);
        });
        if show_window {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if let Some(metric) = activated {
            self.surfaces.activate(metric, &background);
            ui.ctx().request_repaint();
        }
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
