//! Desktop shell contracts.
//!
//! The rest of the application depends only on [`Shell`] and [`geometry`]. Implementations for
//! each operating system live in their own modules, and are the only places where unsafe code may
//! be allowed. Nothing here may inject code into another process.

pub mod autostart;
pub mod awake;
pub mod bell;
pub mod end;
pub mod geometry;
pub mod instance;
pub mod notification;
pub mod programs;
pub mod shortcut;
pub mod strip;
pub mod surface;
pub mod tray;

#[cfg(any(target_os = "macos", all(test, unix)))]
mod launch_agent;
// Each module provides `shell`, `create_tray`, `create_strip`, `listen_for_shortcuts`,
// `autostart`, `claim_instance`, `notify`, `prepare_process`, `programs` and `taskbar_theme`.
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod os;
#[cfg(target_os = "linux")]
#[path = "linux/mod.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "macos/mod.rs"]
mod os;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
#[path = "unsupported.rs"]
mod os;
#[cfg(unix)]
mod panels;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod signals;
#[cfg(unix)]
mod unix;

use geometry::{Edge, Rect};
use serde::{Deserialize, Serialize};
use slothbar_core::layout::Placement;
use thiserror::Error;

/// Prepares the process for the desktop. Call it first in `main`, before any thread or window.
///
/// Without it, Windows reports positions as if every display had a scale of 100%, and the strip
/// would be in the wrong place on all others.
pub fn prepare_process() {
    os::prepare_process();
}

/// Leaves only the window called `main_window` in Alt+Tab, out of the windows of this thread that
/// would be there.
///
/// Call it on the thread of the user interface after windows have changed. The window library lists
/// every window there, even one that asked to stay off the taskbar. Other systems need no such
/// step, so nothing happens there.
pub fn show_only_in_switcher(main_window: Option<&str>) {
    #[cfg(windows)]
    os::show_only_in_switcher(main_window);
    #[cfg(not(windows))]
    let _ = main_window;
}

/// One display.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Monitor {
    /// Identity that stays the same across reconnects where the system allows it.
    pub id: String,
    /// The whole display, in physical pixels of the virtual desktop.
    pub bounds: Rect,
    /// The part not covered by taskbars and docks.
    pub work_area: Rect,
    /// Physical pixels per logical point, such as 1.5 for 150%.
    pub scale: f32,
    /// Whether this is the primary display.
    pub primary: bool,
}

/// One taskbar, menu bar or panel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Taskbar {
    /// The display it is on.
    pub monitor: String,
    /// The screen edge it is attached to.
    pub edge: Edge,
    /// Its bounds, in physical pixels.
    pub bounds: Rect,
    /// Regions that must stay usable: Start, app buttons, notification icons and the clock.
    pub occupied: Vec<Rect>,
    /// The part from Start to the last application button, where it is known.
    pub apps: Option<Rect>,
    /// The notification icons and the clock, where they are known.
    pub notifications: Option<Rect>,
    /// Whether it hides itself.
    pub auto_hide: bool,
}

/// A change that requires the strip to be laid out again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    /// The shell restarted, so tray icons and strips must be created again.
    ShellRestarted,
    /// Displays, scaling or taskbars changed.
    LayoutChanged,
    /// The system theme changed.
    ThemeChanged,
    /// A full-screen application opened or closed on some display.
    FullScreenChanged,
    /// The computer resumed from sleep.
    Resumed,
}

/// Why a shell operation failed.
#[derive(Debug, Error)]
pub enum ShellError {
    /// This desktop cannot do it. Show a floating widget or a normal window instead.
    #[error("not supported on this desktop: {0}")]
    Unsupported(&'static str),
    /// The operating system reported an error.
    #[error("{0}")]
    System(String),
}

/// What the current desktop offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellCapabilities {
    /// Whether a tray or menu bar icon can be shown.
    pub tray: bool,
    /// Every placement, with the reason for each one that does not work here right now.
    pub placements: Vec<PlacementSupport>,
}

/// Whether one placement can be used at the moment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacementSupport {
    /// The placement.
    pub placement: Placement,
    /// Why it cannot be used, in words a user can read, or `None` if it can.
    pub unavailable: Option<String>,
}

/// The desktop environment.
pub trait Shell: Send {
    /// What this desktop offers.
    fn capabilities(&self) -> ShellCapabilities;

    /// Connected displays.
    ///
    /// # Errors
    ///
    /// Returns an error when displays cannot be listed.
    fn monitors(&self) -> Result<Vec<Monitor>, ShellError>;

    /// Taskbars, menu bars or panels.
    ///
    /// # Errors
    ///
    /// Returns an error when they cannot be located.
    fn taskbars(&self) -> Result<Vec<Taskbar>, ShellError>;

    /// Changes since the last call.
    fn poll_events(&mut self) -> Vec<ShellEvent>;
}

/// Used where no integration exists. The application stays available in a normal window.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowOnlyShell;

impl Shell for WindowOnlyShell {
    fn capabilities(&self) -> ShellCapabilities {
        ShellCapabilities {
            tray: false,
            placements: strip::support(None, false),
        }
    }

    fn monitors(&self) -> Result<Vec<Monitor>, ShellError> {
        Err(ShellError::Unsupported("listing displays"))
    }

    fn taskbars(&self) -> Result<Vec<Taskbar>, ShellError> {
        Err(ShellError::Unsupported("locating the taskbar"))
    }

    fn poll_events(&mut self) -> Vec<ShellEvent> {
        Vec::new()
    }
}

/// Tells the system whether SlothBar has a visible window. macOS then shows it in the Dock and the
/// application switcher, or only in the menu bar.
pub fn window_visible(visible: bool) {
    #[cfg(target_os = "macos")]
    os::window_visible(visible);
    #[cfg(not(target_os = "macos"))]
    let _ = visible;
}

/// The integration for the current desktop.
#[must_use]
pub fn current() -> Box<dyn Shell> {
    os::shell()
}
