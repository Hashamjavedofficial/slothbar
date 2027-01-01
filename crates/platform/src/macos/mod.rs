//! macOS.
//!
//! AppKit may be used only on the main thread, so everything here must be called there.

mod displays;
#[expect(
    unsafe_code,
    reason = "AppKit calls back through selectors and takes raw pixels"
)]
mod menu_bar;
#[expect(unsafe_code, reason = "the kernel fills in a structure")]
pub(crate) mod programs;

use std::path::Path;

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};

use crate::autostart::Autostart;
use crate::launch_agent::LaunchAgent;
use crate::shortcut::ShortcutListener;
use crate::surface::{ShellTheme, Strip, StripContent};
use crate::tray::{Tray, TrayState, Wake};
use crate::{Shell, ShellError};

pub(crate) use crate::unix::claim_instance;

pub(crate) const fn prepare_process() {}

fn main_thread() -> Result<MainThreadMarker, ShellError> {
    MainThreadMarker::new()
        .ok_or_else(|| ShellError::System("this must run on the main thread".to_owned()))
}

pub(crate) fn shell() -> Box<dyn Shell> {
    Box::new(displays::MacShell::default())
}

pub(crate) fn create_tray(state: &TrayState, wake: Wake) -> Result<Box<dyn Tray>, ShellError> {
    Ok(Box::new(menu_bar::MenuBar::new(
        state,
        wake,
        main_thread()?,
    )))
}

pub(crate) fn autostart(executable: &Path) -> Result<Box<dyn Autostart>, ShellError> {
    Ok(Box::new(LaunchAgent::new(executable)?))
}

pub(crate) fn window_visible(visible: bool) {
    let Ok(main_thread) = main_thread() else {
        return;
    };
    let application = NSApplication::sharedApplication(main_thread);
    if visible {
        application.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        // Works on every supported version, unlike its replacement.
        #[expect(deprecated)]
        application.activateIgnoringOtherApps(true);
    } else {
        application.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
}

pub(crate) fn create_strip(
    _: Box<dyn StripContent>,
    _: Wake,
) -> Result<Box<dyn Strip>, ShellError> {
    Err(ShellError::Unsupported("a strip outside the menu bar"))
}

/// Not built yet.
pub(crate) fn listen_for_shortcuts(_: Wake) -> Result<Box<dyn ShortcutListener>, ShellError> {
    Err(ShellError::Unsupported(
        "SlothBar cannot register them on macOS yet",
    ))
}

/// Menu bar icons are templates, which the system colors itself.
pub(crate) const fn taskbar_theme() -> Option<ShellTheme> {
    None
}

pub(crate) fn notify(_: &str, _: &str) -> Result<(), ShellError> {
    Err(ShellError::Unsupported("notifications"))
}
