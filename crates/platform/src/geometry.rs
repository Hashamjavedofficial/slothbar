//! Screen geometry in physical pixels, and overlay placement.

use serde::{Deserialize, Serialize};

/// A rectangle in physical pixels. Coordinates can be negative on secondary displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: i32,
    /// Height.
    pub height: i32,
}

impl Rect {
    /// Creates a rectangle.
    #[must_use]
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    /// The x coordinate just past the right edge.
    #[must_use]
    pub const fn right(self) -> i32 {
        self.x + self.width
    }

    /// The y coordinate just past the bottom edge.
    #[must_use]
    pub const fn bottom(self) -> i32 {
        self.y + self.height
    }

    /// Whether the two rectangles share any pixel.
    #[must_use]
    pub const fn overlaps(self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

/// A screen edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    /// Top.
    Top,
    /// Bottom.
    Bottom,
    /// Left.
    Left,
    /// Right.
    Right,
}

/// Places an overlay of `size` next to `anchor`, opening away from the taskbar's `edge`.
///
/// The overlay is centered on the anchor and kept inside `work_area`. It shrinks if the work
/// area is smaller than the requested size.
#[must_use]
pub fn place_overlay(anchor: Rect, size: (i32, i32), edge: Edge, work_area: Rect) -> Rect {
    let width = size.0.clamp(0, work_area.width.max(0));
    let height = size.1.clamp(0, work_area.height.max(0));
    let centered_x = anchor.x + (anchor.width - width) / 2;
    let centered_y = anchor.y + (anchor.height - height) / 2;
    let (x, y) = match edge {
        Edge::Bottom => (centered_x, anchor.y - height),
        Edge::Top => (centered_x, anchor.bottom()),
        Edge::Left => (anchor.right(), centered_y),
        Edge::Right => (anchor.x - width, centered_y),
    };
    Rect {
        x: x.clamp(work_area.x, work_area.right() - width),
        y: y.clamp(work_area.y, work_area.bottom() - height),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK_AREA: Rect = Rect::new(0, 0, 1920, 1032);

    #[test]
    fn opens_above_a_bottom_taskbar() {
        let placed = place_overlay(
            Rect::new(900, 1036, 80, 40),
            (400, 500),
            Edge::Bottom,
            WORK_AREA,
        );
        assert_eq!(placed, Rect::new(740, 532, 400, 500));
    }

    #[test]
    fn stays_on_screen_near_a_corner() {
        let placed = place_overlay(
            Rect::new(1880, 1036, 40, 40),
            (400, 500),
            Edge::Bottom,
            WORK_AREA,
        );
        assert_eq!(placed.right(), WORK_AREA.right());
    }

    #[test]
    fn works_on_a_monitor_left_of_the_primary() {
        let work_area = Rect::new(-2560, -200, 2560, 1392);
        let placed = place_overlay(
            Rect::new(-2560, 1196, 60, 40),
            (400, 500),
            Edge::Bottom,
            work_area,
        );
        assert_eq!((placed.x, placed.bottom()), (-2560, 1192));
    }

    #[test]
    fn shrinks_to_a_small_work_area() {
        let work_area = Rect::new(0, 0, 300, 200);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            assert_eq!(
                place_overlay(Rect::new(10, 10, 5, 5), (400, 500), edge, work_area),
                work_area
            );
        }
    }
}
