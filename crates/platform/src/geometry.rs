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

    /// The smallest rectangle around both.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Self::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }

    /// The same rectangle, smaller by `amount` on every side and never less than empty.
    #[must_use]
    pub fn inset(self, amount: i32) -> Self {
        let shrink = |length: i32| {
            if length > 2 * amount {
                length - 2 * amount
            } else {
                0
            }
        };
        Self::new(
            self.x + amount,
            self.y + amount,
            shrink(self.width),
            shrink(self.height),
        )
    }

    /// The same size, moved as little as possible to lie inside `area`. If it is larger than
    /// `area`, the left and top edges line up.
    #[must_use]
    pub fn moved_into(self, area: Self) -> Self {
        let into = |start: i32, low: i32, high: i32| start.min(high).max(low);
        Self {
            x: into(self.x, area.x, area.right() - self.width),
            y: into(self.y, area.y, area.bottom() - self.height),
            ..self
        }
    }

    /// What is left of this area beside a bar at `edge` of it.
    #[must_use]
    pub fn beside(self, bar: Self, edge: Edge) -> Self {
        if !self.overlaps(bar) {
            return self;
        }
        let (mut left, mut top) = (self.x, self.y);
        let (mut right, mut bottom) = (self.right(), self.bottom());
        match edge {
            Edge::Left => left = left.max(bar.right()),
            Edge::Top => top = top.max(bar.bottom()),
            Edge::Right => right = right.min(bar.x),
            Edge::Bottom => bottom = bottom.min(bar.y),
        }
        Self::new(left, top, (right - left).max(0), (bottom - top).max(0))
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
/// The overlay's left edge lines up with the anchor, or its top edge on a taskbar at the side. It
/// stays `gap` pixels inside `work_area` and shrinks if that leaves less than the requested size.
/// A floating anchor can leave no room on that side. The overlay then opens on another side of it,
/// and covers it only if no side has room.
#[must_use]
pub fn place_overlay(
    anchor: Rect,
    size: (i32, i32),
    edge: Edge,
    work_area: Rect,
    gap: i32,
) -> Rect {
    let usable = work_area.inset(gap);
    let width = size.0.clamp(0, usable.width);
    let height = size.1.clamp(0, usable.height);
    let away_from = |edge: Edge| {
        let (x, y) = match edge {
            Edge::Bottom => (anchor.x, anchor.y - gap - height),
            Edge::Top => (anchor.x, anchor.bottom() + gap),
            Edge::Left => (anchor.right() + gap, anchor.y),
            Edge::Right => (anchor.x - gap - width, anchor.y),
        };
        Rect::new(x, y, width, height).moved_into(usable)
    };
    [edge, Edge::Left, Edge::Right, Edge::Bottom, Edge::Top]
        .into_iter()
        .map(away_from)
        .find(|place| !place.overlaps(anchor))
        .unwrap_or_else(|| away_from(edge))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK_AREA: Rect = Rect::new(0, 0, 1920, 1032);

    #[test]
    fn a_taskbar_that_hides_itself_is_not_part_of_the_work_area() {
        let display = Rect::new(0, 0, 1920, 1080);
        let shown = Rect::new(0, 1032, 1920, 48);
        assert_eq!(display.beside(shown, Edge::Bottom), WORK_AREA);
        assert_eq!(WORK_AREA.beside(shown, Edge::Bottom), WORK_AREA);
        let side = Rect::new(1856, 0, 64, 1080);
        assert_eq!(
            display.beside(side, Edge::Right),
            Rect::new(0, 0, 1856, 1080)
        );
    }

    #[test]
    fn opens_above_a_bottom_taskbar_and_lines_up_with_the_metric() {
        let placed = place_overlay(
            Rect::new(900, 1032, 80, 48),
            (400, 500),
            Edge::Bottom,
            WORK_AREA,
            8,
        );
        assert_eq!(placed, Rect::new(900, 524, 400, 500));
    }

    #[test]
    fn stays_on_screen_near_a_corner() {
        let placed = place_overlay(
            Rect::new(1880, 1032, 40, 48),
            (400, 500),
            Edge::Bottom,
            WORK_AREA,
            8,
        );
        assert_eq!(placed.right(), WORK_AREA.right() - 8);
    }

    #[test]
    fn works_on_a_monitor_left_of_the_primary() {
        let work_area = Rect::new(-2560, -200, 2560, 1392);
        let placed = place_overlay(
            Rect::new(-2560, 1192, 60, 48),
            (400, 500),
            Edge::Bottom,
            work_area,
            8,
        );
        assert_eq!((placed.x, placed.bottom()), (-2552, 1184));
    }

    #[test]
    fn opens_inward_from_side_taskbars() {
        let left = Rect::new(60, 0, 1860, 1080);
        let anchor = Rect::new(0, 300, 60, 50);
        let placed = place_overlay(anchor, (400, 500), Edge::Left, left, 8);
        assert_eq!((placed.x, placed.y), (68, 300));

        let right = Rect::new(0, 0, 1860, 1080);
        let anchor = Rect::new(1860, 900, 60, 50);
        let placed = place_overlay(anchor, (400, 500), Edge::Right, right, 8);
        assert_eq!((placed.right(), placed.bottom()), (1852, 1072));
    }

    #[test]
    fn never_covers_the_floating_widget_it_belongs_to() {
        // The user can drag the widget anywhere, also where an overlay fits neither above nor
        // below it.
        for y in (0..WORK_AREA.height - 59).step_by(20) {
            for x in [0, 880, 1759] {
                let widget = Rect::new(x, y, 161, 59);
                let edge = if y > WORK_AREA.height / 2 {
                    Edge::Bottom
                } else {
                    Edge::Top
                };
                let placed = place_overlay(widget, (420, 560), edge, WORK_AREA, 8);
                assert!(!placed.overlaps(widget), "{placed:?} covers {widget:?}");
            }
        }
    }

    #[test]
    fn shrinks_to_a_small_work_area() {
        let work_area = Rect::new(0, 0, 300, 200);
        for edge in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right] {
            assert_eq!(
                place_overlay(Rect::new(10, 10, 5, 5), (400, 500), edge, work_area, 0),
                work_area
            );
        }
    }
}
