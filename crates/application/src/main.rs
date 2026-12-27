//! The SlothBar desktop application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod background;
mod dialogs;
mod recorded;
mod records;
mod settings_file;
mod strip;
mod surfaces;
mod tray;
mod tray_image;
mod tray_sloth;
mod widget;

use std::cell::RefCell;
use std::error::Error;
use std::process::ExitCode;
use std::rc::Rc;

use slothbar_platform::autostart::BACKGROUND_ARGUMENT;
use tracing_subscriber::EnvFilter;

use crate::app::{App, Destination, Ending, MIN_SIZE, NAME, SIZE, STAYS_HIDDEN};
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
        run_window(&background, &surfaces, main_window).map(|_| ())
    } else {
        background.borrow_mut().show_tray();
        background.borrow_mut().show_strip();
        run_windows(&background, &surfaces, main_window)
    };
    surfaces
        .borrow_mut()
        .close_all(&mut background.borrow_mut());
    if let Ok(background) = Rc::try_unwrap(background) {
        background.into_inner().shutdown();
    }
    result
}

fn run_windows(
    background: &Rc<RefCell<Background>>,
    surfaces: &Rc<RefCell<Surfaces>>,
    mut main_window: Option<Destination>,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    loop {
        let mut closed_a_window = false;
        // Pinned overlays and the floating widget stay when the main window closes, and move to
        // an event loop of their own.
        while main_window.is_some()
            || surfaces.borrow().is_open()
            || widget::is_wanted(&background.borrow())
        {
            let ending = run_window(background, surfaces, main_window)?;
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
                Request::TogglePause => {}
            }
        }
    }
}

/// Starts the user interface and returns once it is gone. Without `main_window` it only shows
/// overlays and the floating widget.
fn run_window(
    background: &Rc<RefCell<Background>>,
    surfaces: &Rc<RefCell<Surfaces>>,
    main_window: Option<Destination>,
) -> Result<Ending, Box<dyn Error + Send + Sync>> {
    let window = egui::ViewportBuilder::default().with_app_id("slothbar");
    let window = if main_window.is_some() || STAYS_HIDDEN {
        window
            .with_inner_size(SIZE)
            .with_min_inner_size(MIN_SIZE)
            .with_visible(main_window.is_some())
    } else {
        // Every overlay needs a parent. A hidden one would repaint only ten times a second, so
        // this one is visible, clear and outside the screen.
        window
            .with_inner_size([1.0, 1.0])
            .with_position([-10_000.0, -10_000.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_mouse_passthrough(true)
            .with_taskbar(false)
            .with_active(false)
    };
    let options = eframe::NativeOptions {
        viewport: window,
        ..Default::default()
    };
    let ending = Rc::new(RefCell::new(Ending::default()));
    let result = eframe::run_native(
        NAME,
        options,
        Box::new(|context| {
            Ok(Box::new(App::new(
                context,
                Rc::clone(background),
                Rc::clone(surfaces),
                Rc::clone(&ending),
                main_window,
            )))
        }),
    );
    background.borrow().waker.set_window(None);
    result.map_err(|error| error.to_string())?;
    let ending = *ending.borrow();
    Ok(ending)
}
