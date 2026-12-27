//! Hosting the strip on the desktop.
//!
//! The application supplies a [`StripContent`], which knows what to say and how to draw it. The
//! host knows where the taskbar is, owns the windows, and reports what the user does. The strip
//! keeps working while no other window exists.

use slothbar_core::layout::{Floating, Metric, Placement};

use crate::geometry::{Edge, Rect};
use crate::tray::Wake;
use crate::{Monitor, ShellError, os};

/// The colors of the taskbar, which can differ from those of applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellTheme {
    /// Dark text on a light taskbar.
    Light,
    /// Light text on a dark taskbar.
    Dark,
    /// The user chose every color. Each is red, green and blue.
    HighContrast {
        /// Background.
        background: [u8; 3],
        /// Text.
        text: [u8; 3],
        /// Background of a selected item.
        selection: [u8; 3],
        /// Text of a selected item.
        selection_text: [u8; 3],
    },
}

/// The conditions a picture is drawn for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Physical pixels per point.
    pub scale: f32,
    /// Colors of the taskbar.
    pub theme: ShellTheme,
    /// The edge the taskbar is on, or `None` for the floating widget.
    pub edge: Option<Edge>,
    /// The size across the taskbar in physical pixels. Unused for the floating widget.
    pub thickness: i32,
}

/// What the user is pointing at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointing {
    /// The metric under the pointer.
    pub hovered: Option<Metric>,
    /// The metric with keyboard focus.
    pub focused: Option<Metric>,
}

/// One metric's area within a [`Picture`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// The metric.
    pub metric: Metric,
    /// Its area, relative to the picture.
    pub area: Rect,
    /// Its name and value for assistive technology.
    pub name: String,
}

/// A finished picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    /// Width in physical pixels.
    pub width: i32,
    /// Height in physical pixels.
    pub height: i32,
    /// Premultiplied RGBA bytes, top row first.
    pub pixels: Vec<u8>,
    /// The areas that react to the user, in keyboard order.
    pub targets: Vec<Target>,
}

/// What the strip should show now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arrangement {
    /// Increases whenever a picture would look different, so that unchanged ones are not redrawn.
    pub revision: u64,
    /// The place of each group.
    pub groups: Vec<Placement>,
    /// The display for [`Placement::SecondaryMonitor`], or `None` for the first one that is not
    /// the primary display.
    pub secondary_monitor: Option<String>,
    /// How the floating widget behaves.
    pub floating: Floating,
}

/// Supplies what the strip shows. It is called on the host's own thread and must not block.
pub trait StripContent: Send {
    /// Reads the latest measurements and settings.
    fn update(&mut self) -> Arrangement;

    /// The length of one group along the taskbar, once per level of detail, longest first.
    fn lengths(&mut self, group: usize, look: &Look) -> Vec<i32>;

    /// Draws groups side by side at a level of detail.
    fn draw(&mut self, groups: &[usize], level: usize, look: &Look, pointing: Pointing) -> Picture;
}

/// Something that happened on the strip.
#[derive(Clone, Debug, PartialEq)]
pub enum StripEvent {
    /// A metric was clicked, or activated by keyboard or assistive technology.
    Activated {
        /// The metric.
        metric: Metric,
        /// Its area on the screen in physical pixels, or that of the whole floating widget.
        anchor: Rect,
        /// The edge of its taskbar. Overlays open away from it.
        edge: Edge,
        /// Its display.
        monitor: Monitor,
    },
    /// The pointer reached a metric for the first time, so a click may follow.
    Approached,
    /// The user moved the floating widget to this position, in points.
    Moved([i32; 2]),
    /// These placements have no room now, so their metrics are in the floating widget. An empty
    /// list means that everything is where the user put it, or as close as the taskbar allows.
    Displaced(Vec<Placement>),
}

/// The strip. Dropping it removes it from the desktop.
pub trait Strip: Send {
    /// A function that asks for [`StripContent::update`] soon. It can be called from any thread,
    /// and several calls close together cause one update.
    fn refresher(&self) -> Wake;

    /// Events since the last call, oldest first.
    fn poll(&mut self) -> Vec<StripEvent>;

    /// Gives keyboard focus back to the window that had it when a metric was last activated.
    fn return_focus(&self);
}

/// The colors of the taskbar, if the system tells.
#[must_use]
pub fn taskbar_theme() -> Option<ShellTheme> {
    os::taskbar_theme()
}

/// Creates the strip. `wake` is called when [`Strip::poll`] has something new.
///
/// # Errors
///
/// Returns [`ShellError::Unsupported`] on a system without an implementation, and
/// [`ShellError::System`] when the windows cannot be created.
pub fn create(content: Box<dyn StripContent>, wake: Wake) -> Result<Box<dyn Strip>, ShellError> {
    os::create_strip(content, wake)
}
