//! The SlothBar desktop application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod background;
mod tray;
mod tray_image;

use std::cell::RefCell;
use std::error::Error;
use std::process::ExitCode;
use std::rc::Rc;

use slothbar_platform::autostart::BACKGROUND_ARGUMENT;
use tracing_subscriber::EnvFilter;

use crate::app::{App, Ending};
use crate::background::Background;
use crate::tray::Request;

fn main() -> ExitCode {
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
    let background = Rc::new(RefCell::new(background));
    let result = if cfg!(target_os = "macos") {
        // The menu bar needs the event loop, so there is one window, which can start hidden.
        run_window(&background, in_background).map(|_| ())
    } else {
        background.borrow_mut().show_tray();
        run_windows(&background, in_background)
    };
    if let Ok(background) = Rc::try_unwrap(background) {
        background.into_inner().shutdown();
    }
    result
}

fn run_windows(
    background: &Rc<RefCell<Background>>,
    in_background: bool,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let mut open = !in_background;
    loop {
        if open {
            let ending = run_window(background, false)?;
            if ending == Ending::Quit || !background.borrow().tray_available() {
                return Ok(());
            }
        }
        if background.borrow_mut().wait().contains(&Request::Quit) {
            return Ok(());
        }
        open = true;
    }
}

/// Opens the window and returns once it is gone.
fn run_window(
    background: &Rc<RefCell<Background>>,
    hidden: bool,
) -> Result<Ending, Box<dyn Error + Send + Sync>> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("slothbar")
            .with_inner_size([560.0, 520.0])
            .with_min_inner_size([360.0, 240.0])
            .with_visible(!hidden),
        ..Default::default()
    };
    let ending = Rc::new(RefCell::new(Ending::default()));
    let result = eframe::run_native(
        "SlothBar",
        options,
        Box::new(|context| {
            Ok(Box::new(App::new(
                context,
                Rc::clone(background),
                Rc::clone(&ending),
                hidden,
            )))
        }),
    );
    background.borrow().waker.set_window(None);
    result.map_err(|error| error.to_string())?;
    let ending = *ending.borrow();
    Ok(ending)
}
