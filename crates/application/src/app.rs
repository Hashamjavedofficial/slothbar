use std::cell::RefCell;
use std::rc::Rc;

use slothbar_core::settings::{DensityChoice, ThemeChoice};
use slothbar_core::{DemandGuard, Topic};
use slothbar_theme::{Density, Mode};
use slothbar_ui::overview;

use crate::background::Background;
use crate::strip::TaskbarStrip;
use crate::surfaces::Surfaces;
use crate::tray::Request;

/// macOS runs its menu bar on the main event loop, so the window is hidden there and not closed.
pub const STAYS_HIDDEN: bool = cfg!(target_os = "macos");

/// How a window ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ending {
    /// The user closed the window.
    #[default]
    Closed,
    /// The user asked for the main window while only overlays were open.
    OpenMain,
    /// The user quit SlothBar.
    Quit,
}

/// The main window, or the invisible parent of overlays that are open without it.
pub struct App {
    background: Rc<RefCell<Background>>,
    ending: Rc<RefCell<Ending>>,
    surfaces: Rc<RefCell<Surfaces>>,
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
        surfaces: Rc<RefCell<Surfaces>>,
        ending: Rc<RefCell<Ending>>,
        main_window: bool,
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
            surfaces,
            hidden: true,
            closing: false,
            applied_theme: None,
            demand: Vec::new(),
        };
        if main_window || STAYS_HIDDEN {
            app.set_hidden(&creation.egui_ctx, !main_window);
        }
        app
    }

    /// Shows the main window in front.
    fn open_main(&mut self, context: &egui::Context) {
        if self.hidden && !STAYS_HIDDEN {
            // This window is only the parent of the overlays, so it makes way for the real one.
            self.close(context, Ending::OpenMain);
        } else {
            self.set_hidden(context, false);
        }
    }

    fn close(&mut self, context: &egui::Context, ending: Ending) {
        *self.ending.borrow_mut() = ending;
        self.closing = true;
        context.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Shows the window in front, or hides it and stops what only it needs.
    fn set_hidden(&mut self, context: &egui::Context, hidden: bool) {
        self.hidden = hidden;
        context.send_viewport_cmd(egui::ViewportCommand::Visible(!hidden));
        slothbar_platform::window_visible(!hidden);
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
                Request::Quit => self.close(context, Ending::Quit),
                Request::Overlay(metric, place) => {
                    let opened = self.surfaces.borrow_mut().activate(
                        metric,
                        place,
                        &self.background.borrow(),
                    );
                    if !opened {
                        self.open_main(context);
                    }
                    context.request_repaint();
                }
                // The settings screen will open here. The window is the closest view until it
                // exists.
                Request::Open | Request::Settings => self.open_main(context),
                Request::TogglePause => {}
            }
        }
        if self.closing {
            return;
        }
        let stays = STAYS_HIDDEN && self.background.borrow().tray_available();
        if stays && context.input(|input| input.viewport().close_requested()) {
            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.set_hidden(context, true);
        }
        if self.hidden {
            let surfaces = self.surfaces.borrow();
            surfaces.keep_painting(context);
            let done = !stays && !surfaces.is_open();
            drop(surfaces);
            if done {
                self.close(context, Ending::Closed);
            }
        }
    }

    /// The overlays' parent is clear. The main window covers this color.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let shared = Rc::clone(&self.background);
        let mut background = shared.borrow_mut();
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
        let open_main = self
            .surfaces
            .borrow_mut()
            .show(ui.ctx(), &mut background, mode, density);
        if open_main {
            drop(background);
            self.open_main(ui.ctx());
            background = shared.borrow_mut();
        }
        if self.hidden {
            return;
        }
        let snapshot = background.engine.snapshot();
        let mut activated = None;
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(notice) = &background.notice {
                ui.colored_label(ui.visuals().warn_fg_color, notice);
            }
            if let Some(notice) = background.strip().and_then(TaskbarStrip::notice) {
                ui.label(notice);
            }
            for problem in background.usage_problems() {
                ui.colored_label(ui.visuals().warn_fg_color, problem);
            }
            activated = overview(ui, &snapshot, background.clock.now(), &background.settings);
        });
        if let Some(metric) = activated {
            self.surfaces
                .borrow_mut()
                .activate(metric, None, &background);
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
