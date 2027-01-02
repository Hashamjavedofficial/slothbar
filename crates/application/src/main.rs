//! The SlothBar desktop application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod background;
mod dialogs;
mod recorded;
mod records;
mod saved;
mod settings_file;
mod strip;
mod surfaces;
mod tray;
mod tray_image;
mod tray_sloth;
mod widget;

use std::cell::{Cell, RefCell};
use std::error::Error;
use std::process::ExitCode;
use std::rc::Rc;

use slothbar_platform::autostart::BACKGROUND_ARGUMENT;
use slothbar_ui::overlay::window_builder;
use slothbar_window::{Spare, UserEvent};
use tracing_subscriber::EnvFilter;
use winit::error::EventLoopError;
use winit::event_loop::EventLoop;
use winit::platform::run_on_demand::EventLoopExtRunOnDemand;

use crate::app::{App, Destination, Ending, MIN_SIZE, NAME, SIZE, STAYS_HIDDEN, TIMING};
use crate::background::Background;
use crate::surfaces::Surfaces;
use crate::tray::Request;

fn main() -> ExitCode {
    slothbar_platform::prepare_process();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_env("SLOTHBAR_LOG").unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let in_background = std::env::args_os()
        .skip(1)
        .any(|argument| argument == BACKGROUND_ARGUMENT);
    match run(in_background) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "SlothBar could not start");
            ExitCode::FAILURE
        }
    }
}

/// Runs until the user quits. Windows come and go while the background part stays.
fn run(in_background: bool) -> Result<(), Box<dyn Error + Send + Sync>> {
    let Some(background) = Background::start()? else {
        return Ok(());
    };
    let surfaces = Rc::new(RefCell::new(Surfaces::new(&background)));
    let background = Rc::new(RefCell::new(background));
    let main_window = (!in_background).then(Destination::default);
    let result = if STAYS_HIDDEN {
        // The menu bar needs the event loop, so there is one window, which can start hidden.
        run_window(
            &mut Windowing::default(),
            &background,
            &surfaces,
            main_window,
        )
        .map(|_| ())
    } else {
        background.borrow_mut().show_tray();
        background.borrow_mut().show_strip();
        run_windows(&background, &surfaces, main_window)
    };
    surfaces
        .borrow_mut()
        .close_all(&mut background.borrow_mut());
    background.borrow_mut().shutdown();
    result
}

fn run_windows(
    background: &Rc<RefCell<Background>>,
    surfaces: &Rc<RefCell<Surfaces>>,
    mut main_window: Option<Destination>,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let mut windowing = Windowing::default();
    loop {
        let mut closed_a_window = false;
        // Pinned overlays and the floating widget stay when the main window closes, and move to
        // an event loop of their own.
        while main_window.is_some()
            || surfaces.borrow().is_open()
            || widget::is_wanted(&background.borrow())
        {
            let ending = run_window(&mut windowing, background, surfaces, main_window)?;
            surfaces
                .borrow_mut()
                .window_closed(&mut background.borrow_mut());
            closed_a_window = true;
            main_window = match ending {
                Ending::Quit => return Ok(()),
                Ending::Closed => None,
                Ending::OpenMain(destination) => Some(destination),
            }
        }
        // At sign-in the tray can take a while to appear, and `wait` allows for that.
        if closed_a_window && !background.borrow().tray_available() {
            return Ok(());
        }
        let requests = background.borrow_mut().wait();
        for request in requests {
            match request {
                Request::Quit => return Ok(()),
                Request::Overlay(metric, anchor) => {
                    let place = |size| anchor.map(|anchor| surfaces::beside(&anchor, size));
                    if !surfaces
                        .borrow_mut()
                        .activate(metric, &background.borrow(), place)
                    {
                        main_window = Some(Destination::metric(metric));
                    }
                }
                Request::Open => main_window = Some(Destination::default()),
                Request::Settings => main_window = Some(Destination::settings()),
                Request::Prepare => {
                    if let Err(error) = windowing.prepare() {
                        // The overlay will report it if it cannot be shown either.
                        tracing::warn!(%error, "no preparation for overlays");
                    }
                }
                Request::TogglePause => {}
            }
        }
    }
}

/// What stays between windows. The fields are dropped in this order.
#[derive(Default)]
struct Windowing {
    /// A hidden window that the next overlay takes.
    spare: Option<Spare>,
    /// A process can have only one.
    event_loop: Option<EventLoop<UserEvent>>,
}

impl Windowing {
    fn ready(&mut self) -> Result<(&mut EventLoop<UserEvent>, &mut Option<Spare>), EventLoopError> {
        let event_loop = match &mut self.event_loop {
            Some(event_loop) => event_loop,
            none => none.insert(EventLoop::with_user_event().build()?),
        };
        Ok((event_loop, &mut self.spare))
    }

    /// Creates a window for the next overlay. That takes longer than everything else about it, and
    /// most users only click after the pointer has arrived.
    fn prepare(&mut self) -> Result<(), EventLoopError> {
        let (event_loop, spare) = self.ready()?;
        if spare.is_none() {
            *spare = slothbar_window::prepare(event_loop, window_builder())?;
            tracing::trace!(target: TIMING, "the next overlay is prepared");
        }
        Ok(())
    }
}

/// Starts the user interface and returns once it is gone. Without `main_window` it only shows
/// overlays and the floating widget.
fn run_window(
    windowing: &mut Windowing,
    background: &Rc<RefCell<Background>>,
    surfaces: &Rc<RefCell<Surfaces>>,
    main_window: Option<Destination>,
) -> Result<Ending, Box<dyn Error + Send + Sync>> {
    let (event_loop, spare) = windowing.ready()?;
    tracing::trace!(target: TIMING, "the event loop is ready");
    let ending = Rc::new(RefCell::new(Ending::default()));
    let started = Cell::new(false);
    let shows_main = main_window.is_some();
    let start = |context: &egui::Context| {
        started.set(true);
        App::new(
            context,
            Rc::clone(background),
            Rc::clone(surfaces),
            Rc::clone(&ending),
            main_window,
        )
    };
    let builder = egui::ViewportBuilder::default()
        .with_title(NAME)
        .with_app_id("slothbar")
        .with_inner_size(SIZE)
        .with_min_inner_size(MIN_SIZE)
        .with_visible(shows_main);
    let result: Result<(), Box<dyn Error + Send + Sync>> = if STAYS_HIDDEN {
        let options = eframe::NativeOptions {
            viewport: builder,
            ..Default::default()
        };
        let creator = Box::new(|creation: &eframe::CreationContext<'_>| {
            Ok(Box::new(start(&creation.egui_ctx)) as Box<dyn eframe::App>)
        });
        let mut window = eframe::create_native(NAME, options, creator, event_loop);
        match event_loop.run_app_on_demand(&mut window) {
            // eframe only logs the reason.
            Ok(()) if !started.get() => {
                Err("the window could not be opened. OpenGL 2.1 or later is needed".into())
            }
            result => result.map_err(Into::into),
        }
    } else {
        // A graphics driver would take more memory than everything else together.
        let main_window = shows_main.then_some(builder);
        slothbar_window::run(event_loop, main_window, spare, start).map_err(Into::into)
    };
    background.borrow().waker.set_window(None);
    result?;
    let ending = ending.borrow().clone();
    Ok(ending)
}
