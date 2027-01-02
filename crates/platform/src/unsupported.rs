//! Systems without an integration.

use std::path::Path;

use crate::autostart::Autostart;
use crate::instance::Claim;
use crate::shortcut::ShortcutListener;
use crate::surface::{ShellTheme, Strip, StripContent};
use crate::tray::{Tray, TrayState, Wake};
use crate::{Shell, ShellError, WindowOnlyShell};

pub(crate) const fn prepare_process() {}

pub(crate) fn shell() -> Box<dyn Shell> {
    Box::new(WindowOnlyShell)
}

pub(crate) fn create_tray(_: &TrayState, _: Wake) -> Result<Box<dyn Tray>, ShellError> {
    Err(ShellError::Unsupported("a tray icon"))
}

pub(crate) fn create_strip(
    _: Box<dyn StripContent>,
    _: Wake,
) -> Result<Box<dyn Strip>, ShellError> {
    Err(ShellError::Unsupported("a strip on the taskbar"))
}

/// Not built yet.
pub(crate) fn listen_for_shortcuts(_: Wake) -> Result<Box<dyn ShortcutListener>, ShellError> {
    Err(ShellError::Unsupported(
        "SlothBar does not know how on this system",
    ))
}

pub(crate) fn autostart(_: &Path) -> Result<Box<dyn Autostart>, ShellError> {
    Err(ShellError::Unsupported("starting at sign-in"))
}

pub(crate) const fn taskbar_theme() -> Option<ShellTheme> {
    None
}

pub(crate) fn notify(_: &str, _: &str) -> Result<(), ShellError> {
    Err(ShellError::Unsupported("notifications"))
}

pub(crate) fn claim_instance(_: &Path, _: Wake) -> Result<Claim, ShellError> {
    Err(ShellError::Unsupported("finding a running copy"))
}

pub(crate) mod programs {
    use slothbar_core::ending::EndRefusal;
    use slothbar_core::sample::ProcessKey;

    pub(crate) const NEEDED: &[&str] = &["*"];

    pub(crate) fn ask(_: &[ProcessKey]) -> Result<(), EndRefusal> {
        Err(EndRefusal::Unsupported)
    }

    pub(crate) fn force(_: &[ProcessKey]) -> Result<(), EndRefusal> {
        Err(EndRefusal::Unsupported)
    }
}
