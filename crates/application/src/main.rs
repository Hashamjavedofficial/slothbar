//! The SlothBar desktop application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use std::process::ExitCode;

use tracing_subscriber::EnvFilter;

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_env("SLOTHBAR_LOG").unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id("slothbar")
            .with_inner_size([560.0, 520.0])
            .with_min_inner_size([360.0, 240.0]),
        ..Default::default()
    };
    match eframe::run_native(
        "SlothBar",
        options,
        Box::new(|context| Ok(app::App::new(context)?)),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "SlothBar could not start");
            ExitCode::FAILURE
        }
    }
}
