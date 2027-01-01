//! Linux desktops.
//!
//! The tray uses the StatusNotifierItem protocol over D-Bus, which KDE Plasma, Xfce, LXQt, Waybar
//! and GNOME with the AppIndicator extension understand. Displays and panels are read over X11,
//! which Wayland desktops also offer through Xwayland.

mod autostart;
mod displays;
mod menu;
mod notification;
pub(crate) mod programs;
mod shortcut;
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

pub(crate) fn listen_for_shortcuts(wake: Wake) -> Result<Box<dyn ShortcutListener>, ShellError> {
    if displays::on_wayland() {
        return Err(ShellError::Unsupported(
            "Wayland does not let programs choose them. The keyboard settings of your desktop can start SlothBar with a shortcut, which opens this window",
        ));
    }
    Ok(Box::new(shortcut::X11Shortcuts::connect(wake)?))
}

/// Panels do not say which colors they use.
pub(crate) const fn taskbar_theme() -> Option<ShellTheme> {
    None
}
