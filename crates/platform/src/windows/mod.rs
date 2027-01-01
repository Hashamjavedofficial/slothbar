//! Windows 10 and 11.
//!
//! One thread owns every shell window: a hidden controller that receives broadcasts, the tray icon
//! and the strip. It sleeps in its message loop. A second thread asks Explorer what is on the
//! taskbar, because that call can wait for Explorer.
//!
//! The strip consists of ordinary top-level windows above free parts of the taskbar. Nothing is
//! placed inside Explorer's windows, hooked into its process or changed there, so a failure here
//! cannot reach it.
//!
//! Windows can call back into a window procedure while one of our own calls is still running. Two
//! rules keep that safe. A message that another program can *send* is only posted onwards, and
//! menus run while no state is borrowed.
#![allow(unsafe_code)]

mod autostart;
pub(crate) mod bell;
mod desktop;
mod instance;
pub(crate) mod programs;
mod recovery;
mod shortcut;
mod startup_task;
mod strip;
mod switcher;
mod thread;
mod tray;
mod util;

use std::path::Path;

use crate::autostart::Autostart;
use crate::instance::Claim;
use crate::shortcut::ShortcutListener;
use crate::surface::{ShellTheme, Strip, StripContent};
use crate::tray::{Tray, TrayState, Wake};
use crate::{Monitor, Shell, ShellCapabilities, ShellError, ShellEvent, Taskbar};

struct WindowsShell;

pub(crate) fn prepare_process() {
    util::use_physical_pixels_everywhere();
}

pub(crate) fn show_only_in_switcher(main_window: Option<&str>) {
    switcher::show_only(main_window);
}

pub(crate) fn shell() -> Box<dyn Shell> {
    Box::new(WindowsShell)
}

impl Shell for WindowsShell {
    fn capabilities(&self) -> ShellCapabilities {
        let desktop = desktop::current().ok();
        let on_primary = |monitor: &str| {
            desktop.as_ref().is_some_and(|desktop| {
                desktop
                    .monitors
                    .iter()
                    .any(|known| known.primary && known.id == monitor)
            })
        };
        let taskbars = desktop
            .as_ref()
            .map_or(&[][..], |desktop| &desktop.taskbars);
        let (primary, others): (Vec<_>, Vec<_>) = taskbars
            .iter()
            .partition(|found| on_primary(&found.taskbar.monitor));
        let usable = primary.iter().find(|found| found.mapped);
        ShellCapabilities {
            tray: !taskbars.is_empty(),
            placements: crate::strip::support(
                usable.map(|found| &found.taskbar),
                others.iter().any(|found| found.mapped),
            ),
        }
    }

    fn monitors(&self) -> Result<Vec<Monitor>, ShellError> {
        Ok(desktop::monitors())
    }

    fn taskbars(&self) -> Result<Vec<Taskbar>, ShellError> {
        let desktop = desktop::current()?;
        Ok(desktop
            .taskbars
            .into_iter()
            .map(|found| found.taskbar)
            .collect())
    }

    fn poll_events(&mut self) -> Vec<ShellEvent> {
        thread::take_events()
    }
}

pub(crate) fn create_tray(state: &TrayState, wake: Wake) -> Result<Box<dyn Tray>, ShellError> {
    tray::create(state, wake)
}

pub(crate) fn create_strip(
    content: Box<dyn StripContent>,
    wake: Wake,
) -> Result<Box<dyn Strip>, ShellError> {
    strip::create(content, wake)
}

pub(crate) fn listen_for_shortcuts(wake: Wake) -> Result<Box<dyn ShortcutListener>, ShellError> {
    shortcut::listen(wake)
}

pub(crate) fn autostart(executable: &Path) -> Result<Box<dyn Autostart>, ShellError> {
    if slothbar_native::package::family_name().is_some() {
        return Ok(Box::new(startup_task::StartupTask));
    }
    Ok(Box::new(autostart::RunKey::new(executable)))
}

pub(crate) fn taskbar_theme() -> Option<ShellTheme> {
    Some(desktop::theme())
}

pub(crate) fn notify(title: &str, body: &str) -> Result<(), ShellError> {
    tray::notify(title, body)
}

pub(crate) fn claim_instance(directory: &Path, wake: Wake) -> Result<Claim, ShellError> {
    instance::claim(directory, wake)
}
