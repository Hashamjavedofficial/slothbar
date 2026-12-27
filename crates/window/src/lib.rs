//! Small egui windows drawn by the processor.
//!
//! A graphics driver takes tens of megabytes and a noticeable time to start, which is out of
//! proportion for one overlay. This crate shows egui viewports without loading one. The main window
//! still uses eframe, and both take turns on the same event loop.

mod host;
mod raster;

pub use eframe::UserEvent;
pub use host::{Program, prepare, run};
