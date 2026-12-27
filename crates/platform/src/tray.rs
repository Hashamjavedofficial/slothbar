//! The tray or menu bar icon.
//!
//! The application describes the icon with a [`TrayState`] and reads [`TrayEvent`]s. It never
//! waits for the desktop: implementations queue events and call the [`Wake`] function they were
//! created with.

use std::sync::Arc;

use slothbar_core::layout::Metric;

use crate::geometry::Rect;
use crate::{ShellError, os};

/// Called from any thread when [`Tray::poll`] has something new. It must return quickly.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// An image with straight (not premultiplied) alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl TrayImage {
    /// Creates an image from rows of RGBA bytes, top row first. Returns `None` if the number of
    /// bytes does not match the size, or the image is empty.
    #[must_use]
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        (expected > 0 && rgba.len() == expected).then_some(Self {
            width,
            height,
            rgba,
        })
    }

    /// Width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// RGBA bytes, top row first.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }
}

/// Something the user can ask for from the tray menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrayCommand {
    /// Show the main window.
    Open,
    /// Show the settings.
    Settings,
    /// Show the overlay of one metric.
    Overlay(Metric),
    /// Pause or resume measuring.
    TogglePause,
    /// Stop measuring and exit.
    Quit,
}

/// One line of the tray menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayMenuItem {
    /// A line that can be chosen.
    Command {
        /// What it does.
        command: TrayCommand,
        /// Its visible text.
        label: String,
    },
    /// Text that cannot be chosen, such as a current reading.
    Text(String),
    /// A dividing line.
    Separator,
}

/// Everything the tray shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayState {
    /// The icon in one or more sizes. The desktop picks the closest.
    pub icons: Vec<TrayImage>,
    /// Whether the icon is one color whose alpha is its shape, so macOS can recolor it to suit the
    /// menu bar.
    pub template: bool,
    /// Text that stays visible beside the icon. Only some desktops can show it. See
    /// [`Tray::shows_text`].
    pub text: Option<String>,
    /// Text shown while the pointer is over the icon.
    pub tooltip: String,
    /// The menu, top line first.
    pub menu: Vec<TrayMenuItem>,
}

/// Something that happened at the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// The icon itself was activated by pointer or keyboard.
    Activated {
        /// Where the icon is, in physical pixels, if the desktop says. It can be a single point.
        anchor: Option<Rect>,
    },
    /// A menu line was chosen.
    Command(TrayCommand),
    /// The desktop started or stopped showing the icon. When it is gone, the application must
    /// show its window so that it stays reachable.
    AvailabilityChanged {
        /// Whether the icon can be seen now.
        available: bool,
    },
}

/// A tray or menu bar icon. Dropping it removes the icon.
///
/// It may be tied to the thread that created it, which must be the main thread on macOS.
pub trait Tray {
    /// Shows `state`. Setting an equal state again costs nothing.
    ///
    /// # Errors
    ///
    /// Returns an error when the desktop refuses the change. The previous state stays visible.
    fn set(&mut self, state: &TrayState) -> Result<(), ShellError>;

    /// Events since the last call, oldest first.
    fn poll(&mut self) -> Vec<TrayEvent>;

    /// Whether the desktop shows the icon now.
    fn available(&self) -> bool;

    /// Whether the desktop shows [`TrayState::text`] beside the icon.
    fn shows_text(&self) -> bool;
}

/// Creates the icon.
///
/// Success does not mean that the icon can be seen, because the desktop's tray may start later.
/// Check [`Tray::available`] and [`TrayEvent::AvailabilityChanged`].
///
/// # Errors
///
/// Returns [`ShellError::Unsupported`] on a system without an implementation, and
/// [`ShellError::System`] when the desktop cannot be reached.
pub fn create(state: &TrayState, wake: Wake) -> Result<Box<dyn Tray>, ShellError> {
    os::create_tray(state, wake)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_must_match_its_size() {
        assert!(TrayImage::new(2, 1, vec![0; 8]).is_some());
        assert!(TrayImage::new(2, 1, vec![0; 7]).is_none());
        assert!(TrayImage::new(0, 1, Vec::new()).is_none());
        assert!(TrayImage::new(u32::MAX, u32::MAX, vec![0; 4]).is_none());
    }
}
