//! Panels, menu bars and docks, found by the space they take.

use crate::geometry::{Edge, Rect};
use crate::{Monitor, Taskbar};

/// The space that panels, menu bars and docks take from a display. Their contents are unknown, so all of it counts as
/// occupied.
pub fn reserved_space(monitor: &Monitor) -> Vec<Taskbar> {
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
        apps: None,
        notifications: None,
        auto_hide: false,
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panels_are_the_space_that_is_not_free() {
        let monitor = Monitor {
            id: "DP-1".to_owned(),
            bounds: Rect::new(0, 0, 1920, 1080),
            work_area: Rect::new(60, 28, 1860, 1012),
            scale: 1.0,
            primary: true,
        };
        let found: Vec<_> = reserved_space(&monitor)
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
