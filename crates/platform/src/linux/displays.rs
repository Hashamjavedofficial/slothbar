//! Displays and panels over X11.

use std::cell::Cell;

use x11rb::connection::Connection;
use x11rb::protocol::randr::{ConnectionExt as _, NotifyMask};
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Window,
};
use x11rb::protocol::{Event, xproto};
use x11rb::rust_connection::RustConnection;

use crate::geometry::{Edge, Rect};
use crate::{Monitor, Shell, ShellCapabilities, ShellError, ShellEvent, Taskbar};
use slothbar_core::layout::Placement;

const POINTS_PER_INCH: f32 = 96.0;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_CLIENT_LIST,
        _NET_WM_STRUT,
        _NET_WM_STRUT_PARTIAL,
        _NET_WORKAREA,
    }
}

/// A Linux desktop, on X11 or Wayland.
pub struct LinuxShell {
    // A Wayland desktop does not let a window choose its position, so positions are of no use.
    x11: Option<X11>,
}

impl LinuxShell {
    pub fn new() -> Self {
        let x11 = if on_wayland() {
            None
        } else {
            X11::connect()
                .map_err(|error| tracing::info!(%error, "no X11 display"))
                .ok()
        };
        Self { x11 }
    }

    fn x11(&self) -> Result<&X11, ShellError> {
        self.x11.as_ref().ok_or(ShellError::Unsupported(
            "window positions are chosen by the desktop",
        ))
    }
}

/// Whether windows open on Wayland. The window library decides in the same way.
fn on_wayland() -> bool {
    ["WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
        .iter()
        .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

impl Shell for LinuxShell {
    fn capabilities(&self) -> ShellCapabilities {
        let mut placements = vec![Placement::Floating, Placement::Hidden];
        if self.x11.is_some() {
            placements.push(Placement::SecondaryMonitor);
        }
        ShellCapabilities {
            tray: super::tray::present(),
            placements,
        }
    }

    fn monitors(&self) -> Result<Vec<Monitor>, ShellError> {
        self.x11()?.monitors()
    }

    fn taskbars(&self) -> Result<Vec<Taskbar>, ShellError> {
        Ok(self.monitors()?.iter().flat_map(panels).collect())
    }

    fn poll_events(&mut self) -> Vec<ShellEvent> {
        self.x11
            .as_ref()
            .filter(|x11| x11.changed())
            .map(|_| ShellEvent::LayoutChanged)
            .into_iter()
            .collect()
    }
}

/// The space that panels take from a display. Their contents are unknown, so all of it counts as
/// occupied.
fn panels(monitor: &Monitor) -> Vec<Taskbar> {
    let (all, free) = (monitor.bounds, monitor.work_area);
    [
        (
            Edge::Top,
            Rect::new(all.x, all.y, all.width, free.y - all.y),
        ),
        (
            Edge::Bottom,
            Rect::new(
                all.x,
                free.bottom(),
                all.width,
                all.bottom() - free.bottom(),
            ),
        ),
        (
            Edge::Left,
            Rect::new(all.x, free.y, free.x - all.x, free.height),
        ),
        (
            Edge::Right,
            Rect::new(
                free.right(),
                free.y,
                all.right() - free.right(),
                free.height,
            ),
        ),
    ]
    .into_iter()
    .filter(|(_, bounds)| bounds.width > 0 && bounds.height > 0)
    .map(|(edge, bounds)| Taskbar {
        monitor: monitor.id.clone(),
        edge,
        bounds,
        occupied: vec![bounds],
        auto_hide: false,
    })
    .collect()
}

/// Space reserved by one panel, measured from the edges of the whole desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Reserved {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

/// Removes what a panel at `panel` reserves from the free area of the display at `monitor`.
fn without_panel(
    monitor: Rect,
    free: Rect,
    panel: Rect,
    reserved: Reserved,
    desktop: (i32, i32),
) -> Rect {
    if !panel.overlaps(monitor) {
        return free;
    }
    let mut left = free.x;
    let mut right = free.right();
    let mut top = free.y;
    let mut bottom = free.bottom();
    if reserved.left > 0 {
        left = left.max(reserved.left);
    }
    if reserved.right > 0 {
        right = right.min(desktop.0 - reserved.right);
    }
    if reserved.top > 0 {
        top = top.max(reserved.top);
    }
    if reserved.bottom > 0 {
        bottom = bottom.min(desktop.1 - reserved.bottom);
    }
    let reduced = Rect::new(left, top, right - left, bottom - top);
    // A panel between two displays reserves space that covers a whole display. Ignore that.
    if reduced.width > 0 && reduced.height > 0 {
        reduced
    } else {
        free
    }
}

fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (right, bottom) = (a.right().min(b.right()), a.bottom().min(b.bottom()));
    (right > x && bottom > y).then(|| Rect::new(x, y, right - x, bottom - y))
}

struct X11 {
    connection: RustConnection,
    root: Window,
    desktop: Cell<(i32, i32)>,
    atoms: Atoms,
}

fn failed(error: impl std::fmt::Display) -> ShellError {
    ShellError::System(error.to_string())
}

impl X11 {
    fn connect() -> Result<Self, ShellError> {
        let (connection, screen) = x11rb::connect(None).map_err(failed)?;
        let screen = connection
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| failed("the display has no screen"))?;
        let (root, desktop) = (
            screen.root,
            (
                i32::from(screen.width_in_pixels),
                i32::from(screen.height_in_pixels),
            ),
        );
        let atoms = Atoms::new(&connection)
            .map_err(failed)?
            .reply()
            .map_err(failed)?;
        connection
            .change_window_attributes(
                root,
                &ChangeWindowAttributesAux::new()
                    .event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY),
            )
            .map_err(failed)?;
        connection
            .randr_select_input(root, NotifyMask::SCREEN_CHANGE)
            .map_err(failed)?;
        connection.flush().map_err(failed)?;
        Ok(Self {
            connection,
            root,
            desktop: Cell::new(desktop),
            atoms,
        })
    }

    /// Whether displays or panels changed since the last call.
    fn changed(&self) -> bool {
        let mut changed = false;
        while let Ok(Some(event)) = self.connection.poll_for_event() {
            match event {
                Event::RandrScreenChangeNotify(_) => changed = true,
                Event::ConfigureNotify(event) if event.window == self.root => {
                    self.desktop
                        .set((i32::from(event.width), i32::from(event.height)));
                    changed = true;
                }
                Event::PropertyNotify(event) => {
                    changed |= event.atom == self.atoms._NET_WORKAREA
                        || event.atom == xproto::Atom::from(AtomEnum::RESOURCE_MANAGER);
                }
                _ => {}
            }
        }
        changed
    }

    fn numbers(&self, window: Window, property: xproto::Atom) -> Vec<u32> {
        self.connection
            .get_property(false, window, property, AtomEnum::ANY, 0, 4096)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .and_then(|reply| reply.value32().map(Iterator::collect))
            .unwrap_or_default()
    }

    fn monitors(&self) -> Result<Vec<Monitor>, ShellError> {
        let reply = self
            .connection
            .randr_get_monitors(self.root, true)
            .map_err(failed)?
            .reply()
            .map_err(failed)?;
        let panels = self.panels();
        let work_area = self.work_area();
        let scale = self.scale();
        let single = reply.monitors.len() == 1;
        reply
            .monitors
            .iter()
            .map(|monitor| {
                let bounds = Rect::new(
                    i32::from(monitor.x),
                    i32::from(monitor.y),
                    i32::from(monitor.width),
                    i32::from(monitor.height),
                );
                let mut free = bounds;
                for (panel, reserved) in &panels {
                    free = without_panel(bounds, free, *panel, *reserved, self.desktop.get());
                }
                // The desktop reports one free area for all displays together, so it only helps
                // with a single one. GNOME's top bar is visible only there.
                if single && let Some(area) = work_area {
                    free = intersection(free, area).unwrap_or(free);
                }
                let name = self
                    .connection
                    .get_atom_name(monitor.name)
                    .map_err(failed)?
                    .reply()
                    .map_err(failed)?;
                Ok(Monitor {
                    id: String::from_utf8_lossy(&name.name).into_owned(),
                    bounds,
                    work_area: free,
                    scale,
                    primary: monitor.primary || single,
                })
            })
            .collect()
    }

    fn work_area(&self) -> Option<Rect> {
        match self.numbers(self.root, self.atoms._NET_WORKAREA).get(..4)? {
            &[x, y, width, height] => Some(Rect::new(
                i32::try_from(x).ok()?,
                i32::try_from(y).ok()?,
                i32::try_from(width).ok()?,
                i32::try_from(height).ok()?,
            )),
            _ => None,
        }
    }

    /// Windows that reserve space, with their bounds.
    fn panels(&self) -> Vec<(Rect, Reserved)> {
        self.numbers(self.root, self.atoms._NET_CLIENT_LIST)
            .into_iter()
            .filter_map(|window| {
                let mut strut = self.numbers(window, self.atoms._NET_WM_STRUT_PARTIAL);
                if strut.is_empty() {
                    strut = self.numbers(window, self.atoms._NET_WM_STRUT);
                }
                let side = |index: usize| {
                    strut
                        .get(index)
                        .and_then(|&value| i32::try_from(value).ok())
                };
                let reserved = Reserved {
                    left: side(0)?,
                    right: side(1)?,
                    top: side(2)?,
                    bottom: side(3)?,
                };
                if reserved == Reserved::default() {
                    return None;
                }
                // The window can close at any moment, which only means that it no longer counts.
                let size = self.connection.get_geometry(window).ok()?.reply().ok()?;
                let origin = self
                    .connection
                    .translate_coordinates(window, self.root, 0, 0)
                    .ok()?
                    .reply()
                    .ok()?;
                Some((
                    Rect::new(
                        i32::from(origin.dst_x),
                        i32::from(origin.dst_y),
                        i32::from(size.width),
                        i32::from(size.height),
                    ),
                    reserved,
                ))
            })
            .collect()
    }

    /// The scale that the desktop publishes. X11 has one for all displays.
    fn scale(&self) -> f32 {
        x11rb::resource_manager::new_from_default(&self.connection)
            .ok()
            .and_then(|resources| resources.get_value::<f32>("Xft.dpi", "").ok().flatten())
            .filter(|dpi| (48.0..=960.0).contains(dpi))
            .map_or(1.0, |dpi| dpi / POINTS_PER_INCH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: Rect = Rect::new(0, 0, 1920, 1080);
    const RIGHT: Rect = Rect::new(1920, 0, 1280, 1024);
    const DESKTOP: (i32, i32) = (3200, 1080);

    #[test]
    fn a_panel_only_affects_its_own_display() {
        // The shorter display ends 56 pixels above the desktop, so its panel reserves 56 + 40.
        let panel = Rect::new(1920, 984, 1280, 40);
        let reserved = Reserved {
            bottom: 96,
            ..Reserved::default()
        };
        let free = |monitor| without_panel(monitor, monitor, panel, reserved, DESKTOP);
        assert_eq!(free(RIGHT), Rect::new(1920, 0, 1280, 984));
        assert_eq!(free(LEFT), LEFT);
    }

    #[test]
    fn a_panel_between_displays_does_not_empty_one() {
        let panel = Rect::new(1920, 0, 40, 1024);
        let reserved = Reserved {
            left: 1960,
            ..Reserved::default()
        };
        assert_eq!(
            without_panel(RIGHT, RIGHT, panel, reserved, DESKTOP),
            Rect::new(1960, 0, 1240, 1024)
        );
        let spanning = Rect::new(1900, 0, 60, 1024);
        assert_eq!(without_panel(LEFT, LEFT, spanning, reserved, DESKTOP), LEFT);
    }

    #[test]
    fn panels_are_the_space_that_is_not_free() {
        let monitor = Monitor {
            id: "DP-1".to_owned(),
            bounds: LEFT,
            work_area: Rect::new(60, 28, 1860, 1012),
            scale: 1.0,
            primary: true,
        };
        let found: Vec<_> = panels(&monitor)
            .into_iter()
            .map(|panel| (panel.edge, panel.bounds))
            .collect();
        assert_eq!(
            found,
            [
                (Edge::Top, Rect::new(0, 0, 1920, 28)),
                (Edge::Bottom, Rect::new(0, 1040, 1920, 40)),
                (Edge::Left, Rect::new(0, 28, 60, 1012)),
            ]
        );
    }
}
