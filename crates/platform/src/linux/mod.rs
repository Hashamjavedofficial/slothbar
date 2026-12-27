//! Linux desktops.
//!
//! The tray uses the StatusNotifierItem protocol over D-Bus, which KDE Plasma, Xfce, LXQt, Waybar
//! and GNOME with the AppIndicator extension understand. Displays and panels are read over X11,
//! which Wayland desktops also offer through Xwayland.

mod autostart;
mod displays;
mod menu;
mod notification;
mod tray;

use std::path::Path;

use crate::autostart::Autostart;
use crate::shortcut::ShortcutListener;
use crate::surface::{ShellTheme, Strip, StripContent};
use crate::tray::{Tray, TrayState, Wake};
use crate::{Shell, ShellError};

pub(crate) use crate::unix::claim_instance;
pub(crate) use notification::notify;

pub(crate) const fn prepare_process() {}

pub(crate) fn shell() -> Box<dyn Shell> {
    Box::new(displays::LinuxShell::new())
}

pub(crate) fn create_tray(state: &TrayState, wake: Wake) -> Result<Box<dyn Tray>, ShellError> {
    Ok(Box::new(tray::StatusNotifier::new(state, wake)?))
}

pub(crate) fn autostart(executable: &Path) -> Result<Box<dyn Autostart>, ShellError> {
    Ok(Box::new(autostart::DesktopEntry::new(executable)?))
}

pub(crate) fn create_strip(
    _: Box<dyn StripContent>,
    _: Wake,
) -> Result<Box<dyn Strip>, ShellError> {
    Err(ShellError::Unsupported("a strip on the panel"))
}

/// Not built yet.
pub(crate) fn listen_for_shortcuts(_: Wake) -> Result<Box<dyn ShortcutListener>, ShellError> {
    Err(ShellError::Unsupported("shortcuts that work everywhere"))
}

/// Panels do not say which colors they use.
pub(crate) const fn taskbar_theme() -> Option<ShellTheme> {
    None
}
