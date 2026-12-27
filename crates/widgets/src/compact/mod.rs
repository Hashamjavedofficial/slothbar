//! The taskbar strip, drawn in software.
//!
//! [`cells`] turns a layout and a snapshot into content. [`StripRenderer`] measures that content
//! and draws it into a pixel buffer. Neither needs a window, a GPU or egui, so the strip stays
//! within the background memory budget, and the settings preview shows exactly what the taskbar
//! will.

mod canvas;
mod model;
mod render;
#[cfg(test)]
mod tests;
mod view;

pub use model::{Cell, GraphPoint, Group, HistorySource, Throttle, cells, groups};
pub use render::{BarSide, Detail, Drawing, Interaction, StripRenderer, StripStyle};
pub use view::StripView;
