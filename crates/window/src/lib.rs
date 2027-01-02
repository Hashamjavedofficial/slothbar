//! Egui windows drawn by the processor.
//!
//! A graphics driver takes tens of megabytes and a noticeable time to start, and SlothBar's windows
//! are mostly still. This crate shows egui viewports without loading one.

mod host;
mod raster;

pub use eframe::UserEvent;
pub use host::{Program, RunError, Spare, prepare, run};
