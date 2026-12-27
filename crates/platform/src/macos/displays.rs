//! Displays, the menu bar and the Dock.

use objc2::MainThreadMarker;
use objc2_app_kit::NSScreen;
use objc2_foundation::NSRect;
use slothbar_core::layout::Placement;

use super::main_thread;
use crate::geometry::Rect;
use crate::panels::reserved_space;
use crate::strip::every_placement;
use crate::{Monitor, Shell, ShellCapabilities, ShellError, ShellEvent, Taskbar};

/// The macOS desktop.
#[derive(Default)]
pub struct MacShell {
    known: Vec<Monitor>,
}

impl Shell for MacShell {
    fn capabilities(&self) -> ShellCapabilities {
        let second = self.monitors().is_ok_and(|monitors| monitors.len() > 1);
        ShellCapabilities {
            tray: true,
            // The menu bar is the closest place to the notification area.
            placements: every_placement(|placement| match placement {
                Placement::NearNotifications | Placement::Floating | Placement::Hidden => None,
                Placement::SecondaryMonitor => {
                    (!second).then_some("No second display is connected.")
                }
                _ => Some("macOS shows menu bar items at the right and decides their order."),
            }),
        }
    }

    fn monitors(&self) -> Result<Vec<Monitor>, ShellError> {
        Ok(monitors(main_thread()?))
    }

    fn taskbars(&self) -> Result<Vec<Taskbar>, ShellError> {
        Ok(self.monitors()?.iter().flat_map(reserved_space).collect())
    }

    fn poll_events(&mut self) -> Vec<ShellEvent> {
        let Ok(monitors) = self.monitors() else {
            return Vec::new();
        };
        if monitors == self.known {
            return Vec::new();
        }
        let first = self.known.is_empty();
        self.known = monitors;
        if first {
            Vec::new()
        } else {
            vec![ShellEvent::LayoutChanged]
        }
    }
}

/// The height of the display that holds the origin. AppKit counts upwards from its bottom edge.
pub fn primary_height(main_thread: MainThreadMarker) -> f64 {
    NSScreen::screens(main_thread)
        .firstObject()
        .map_or(0.0, |screen| screen.frame().size.height)
}

/// Converts to physical pixels counted downwards, as the window library does.
pub fn to_pixels(rect: NSRect, primary_height: f64, scale: f64) -> Rect {
    let pixels = |points: f64| (points * scale).round() as i32;
    Rect::new(
        pixels(rect.origin.x),
        pixels(primary_height - rect.origin.y - rect.size.height),
        pixels(rect.size.width),
        pixels(rect.size.height),
    )
}

fn monitors(main_thread: MainThreadMarker) -> Vec<Monitor> {
    let height = primary_height(main_thread);
    let mut monitors: Vec<Monitor> = Vec::new();
    for screen in NSScreen::screens(main_thread) {
        let scale = screen.backingScaleFactor();
        let name = screen.localizedName().to_string();
        // Two displays of the same model have the same name.
        let twins = monitors
            .iter()
            .filter(|monitor| monitor.id.split('#').next() == Some(&name))
            .count();
        monitors.push(Monitor {
            id: if twins == 0 {
                name
            } else {
                format!("{name}#{}", twins + 1)
            },
            bounds: to_pixels(screen.frame(), height, scale),
            work_area: to_pixels(screen.visibleFrame(), height, scale),
            scale: scale as f32,
            primary: monitors.is_empty(),
        });
    }
    monitors
}
