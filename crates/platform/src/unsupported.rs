//! Systems without an integration.

use std::path::Path;

use crate::autostart::Autostart;
use crate::instance::Claim;
use crate::tray::{Tray, TrayState, Wake};
use crate::{Shell, ShellError, WindowOnlyShell};

pub(crate) fn shell() -> Box<dyn Shell> {
    Box::new(WindowOnlyShell)
}

pub(crate) fn create_tray(_: &TrayState, _: Wake) -> Result<Box<dyn Tray>, ShellError> {
    Err(ShellError::Unsupported("a tray icon"))
}

pub(crate) fn autostart(_: &Path) -> Result<Box<dyn Autostart>, ShellError> {
    Err(ShellError::Unsupported("starting at sign-in"))
}

pub(crate) fn claim_instance(_: &Path, _: Wake) -> Result<Claim, ShellError> {
    Err(ShellError::Unsupported("finding a running copy"))
}
