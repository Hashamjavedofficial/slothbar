//! Where each part of the strip goes on a taskbar.
//!
//! This is plain geometry with no system calls, so every edge, scale and level of crowding can be
//! tested on any computer. It never places anything over a region the taskbar needs.

use slothbar_core::layout::Placement;

use crate::geometry::{Edge, Rect};
use crate::{PlacementSupport, Taskbar};

/// One group of metrics that wants a place on the taskbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentRequest {
    /// Where the user wants it.
    pub placement: Placement,
    /// Its length along the taskbar in physical pixels, once per level of detail. The first entry
    /// has the most detail and the last has the least.
    pub lengths: Vec<i32>,
}

/// A group that found a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacedSegment {
    /// Index into the requests.
    pub request: usize,
    /// Index into [`SegmentRequest::lengths`].
    pub level: usize,
    /// Its bounds in physical pixels, as thick as the taskbar.
    pub rect: Rect,
    /// Whether it had to move away from the place the user chose.
    pub moved: bool,
}

/// The result of [`plan`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Groups on the taskbar.
    pub placed: Vec<PlacedSegment>,
    /// Requests that do not fit anywhere and belong in the floating widget.
    pub floating: Vec<usize>,
}

/// A range along the taskbar, from its left or top end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    start: i32,
    end: i32,
}

/// Which end of a gap a group sits against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Start,
    End,
}

#[derive(Debug)]
struct Gap {
    span: Span,
    start: Vec<usize>,
    end: Vec<usize>,
}

impl Gap {
    fn members(&self) -> impl Iterator<Item = usize> + '_ {
        self.start.iter().chain(&self.end).copied()
    }

    /// The first level of detail at which every member fits.
    fn level(&self, requests: &[SegmentRequest], margin: i32) -> Option<usize> {
        let levels = self
            .members()
            .map(|index| requests[index].lengths.len())
            .max()?;
        (0..levels).find(|level| {
            let used: i32 = self
                .members()
                .map(|index| length(&requests[index], *level) + margin)
                .sum();
            used + margin <= self.span.end - self.span.start
        })
    }

    fn list(&mut self, align: Align) -> &mut Vec<usize> {
        match align {
            Align::Start => &mut self.start,
            Align::End => &mut self.end,
        }
    }

    /// Adds `request` if everything still fits at some level of detail.
    fn try_add(
        &mut self,
        request: usize,
        align: Align,
        requests: &[SegmentRequest],
        margin: i32,
    ) -> bool {
        self.list(align).push(request);
        let fits = self.level(requests, margin).is_some();
        if !fits {
            self.list(align).pop();
        }
        fits
    }
}

fn length(request: &SegmentRequest, level: usize) -> i32 {
    let last = request.lengths.len().saturating_sub(1);
    request
        .lengths
        .get(level.min(last))
        .copied()
        .unwrap_or(0)
        .max(0)
}

/// Finds a place for every request without covering anything in [`Taskbar::occupied`].
///
/// A group keeps its chosen place and gives up detail first. If it cannot fit there even with the
/// least detail, or the taskbar has no such place, it moves to another free part. Whatever is left
/// goes to the floating widget. Earlier requests win over later ones.
#[must_use]
pub fn plan(taskbar: &Taskbar, requests: &[SegmentRequest], margin: i32) -> Plan {
    let mut plan = Plan::default();
    let mut gaps = gaps(taskbar);
    let mut homeless = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        match request.placement {
            Placement::Hidden => continue,
            Placement::Floating => {
                plan.floating.push(index);
                continue;
            }
            _ if request.lengths.is_empty() => continue,
            _ => {}
        }
        let settled = home(taskbar, &gaps, request.placement)
            .is_some_and(|(gap, align)| gaps[gap].try_add(index, align, requests, margin));
        if !settled {
            homeless.push(index);
        }
    }
    for &index in &homeless {
        let settled = refuges(taskbar, &gaps)
            .into_iter()
            .any(|(gap, align)| gaps[gap].try_add(index, align, requests, margin));
        if !settled {
            plan.floating.push(index);
        }
    }

    for gap in &gaps {
        let Some(level) = gap.level(requests, margin) else {
            continue;
        };
        let mut place = |index: usize, start: i32, length: i32| {
            plan.placed.push(PlacedSegment {
                request: index,
                level: level.min(requests[index].lengths.len() - 1),
                rect: across(taskbar, start, length),
                moved: homeless.contains(&index),
            });
        };
        let mut cursor = gap.span.start + margin;
        for &index in &gap.start {
            let length = length(&requests[index], level);
            place(index, cursor, length);
            cursor += length + margin;
        }
        let mut cursor = gap.span.end - margin;
        for &index in gap.end.iter().rev() {
            let length = length(&requests[index], level);
            cursor -= length;
            place(index, cursor, length);
            cursor -= margin;
        }
    }
    plan.placed.sort_by_key(|placed| placed.request);
    plan.floating.sort_unstable();
    plan
}

/// Which placements work on this taskbar right now, and why the others do not.
#[must_use]
pub fn support(taskbar: Option<&Taskbar>, has_secondary: bool) -> Vec<PlacementSupport> {
    let gaps = taskbar.map(gaps).unwrap_or_default();
    let reason = |placement| match placement {
        Placement::Floating | Placement::Hidden => None,
        Placement::SecondaryMonitor => {
            (!has_secondary).then_some("No second display with a taskbar is connected.")
        }
        _ => match taskbar {
            None => Some("The taskbar could not be found."),
            Some(taskbar) if home(taskbar, &gaps, placement).is_none() => Some(match placement {
                Placement::FarLeft => "Start is already at that end of the taskbar.",
                Placement::LeftOfApps => "There is no free space before the application icons.",
                Placement::RightOfApps => "There is no free space after the application icons.",
                _ => "There is no free space beside the notification area.",
            }),
            Some(_) => None,
        },
    };
    every_placement(reason)
}

/// Every placement, with what `reason` says against it.
pub(crate) fn every_placement(
    reason: impl Fn(Placement) -> Option<&'static str>,
) -> Vec<PlacementSupport> {
    [
        Placement::FarLeft,
        Placement::LeftOfApps,
        Placement::RightOfApps,
        Placement::NearNotifications,
        Placement::Floating,
        Placement::SecondaryMonitor,
        Placement::Hidden,
    ]
    .map(|placement| PlacementSupport {
        placement,
        unavailable: reason(placement).map(str::to_owned),
    })
    .into()
}

/// Whether `window` hides the whole display, as full-screen games and videos do.
#[must_use]
pub const fn covers(window: Rect, monitor: Rect) -> bool {
    window.x <= monitor.x
        && window.y <= monitor.y
        && window.right() >= monitor.right()
        && window.bottom() >= monitor.bottom()
}

const fn is_horizontal(edge: Edge) -> bool {
    matches!(edge, Edge::Top | Edge::Bottom)
}

fn along(edge: Edge, rect: Rect) -> Span {
    if is_horizontal(edge) {
        Span {
            start: rect.x,
            end: rect.right(),
        }
    } else {
        Span {
            start: rect.y,
            end: rect.bottom(),
        }
    }
}

fn across(taskbar: &Taskbar, start: i32, length: i32) -> Rect {
    let bounds = taskbar.bounds;
    if is_horizontal(taskbar.edge) {
        Rect::new(start, bounds.y, length, bounds.height)
    } else {
        Rect::new(bounds.x, start, bounds.width, length)
    }
}

/// The free parts of the taskbar, in order.
fn gaps(taskbar: &Taskbar) -> Vec<Gap> {
    let whole = along(taskbar.edge, taskbar.bounds);
    let mut taken: Vec<Span> = taskbar
        .occupied
        .iter()
        .chain(&taskbar.apps)
        .chain(&taskbar.notifications)
        .filter(|rect| rect.overlaps(taskbar.bounds))
        .map(|rect| along(taskbar.edge, *rect))
        .collect();
    taken.sort_by_key(|span| span.start);

    let mut gaps = Vec::new();
    let mut free = whole.start;
    let mut push = |start: i32, end: i32| {
        if end > start {
            gaps.push(Gap {
                span: Span { start, end },
                start: Vec::new(),
                end: Vec::new(),
            });
        }
    };
    for span in taken {
        push(free, span.start.min(whole.end));
        free = free.max(span.end);
    }
    push(free, whole.end);
    gaps
}

/// The gap that is `placement` on this taskbar, and the end of it to sit against.
fn home(taskbar: &Taskbar, gaps: &[Gap], placement: Placement) -> Option<(usize, Align)> {
    let apps = taskbar.apps.map(|rect| along(taskbar.edge, rect));
    let tray = taskbar.notifications.map(|rect| along(taskbar.edge, rect));
    let last_before = |limit: Option<Span>| {
        gaps.iter()
            .rposition(|gap| limit.is_none_or(|limit| gap.span.end <= limit.start))
    };
    match placement {
        Placement::FarLeft => gaps
            .iter()
            .position(|gap| apps.is_none_or(|apps| gap.span.end <= apps.start))
            .map(|gap| (gap, Align::Start)),
        Placement::LeftOfApps => {
            apps.and_then(|apps| last_before(Some(apps)).map(|gap| (gap, Align::End)))
        }
        Placement::RightOfApps => {
            let apps = apps?;
            gaps.iter()
                .position(|gap| {
                    gap.span.start >= apps.end && tray.is_none_or(|tray| gap.span.end <= tray.start)
                })
                .map(|gap| (gap, Align::Start))
        }
        // The caller passes the taskbar of the second display for `SecondaryMonitor`.
        Placement::NearNotifications | Placement::SecondaryMonitor => last_before(tray)
            .filter(|gap| apps.is_none_or(|apps| gaps[*gap].span.start >= apps.end))
            .map(|gap| (gap, Align::End)),
        Placement::Floating | Placement::Hidden => None,
    }
}

/// Every gap, in the order a group without a home should try them: beside the application icons
/// first, then the largest.
fn refuges(taskbar: &Taskbar, gaps: &[Gap]) -> Vec<(usize, Align)> {
    let first = home(taskbar, gaps, Placement::RightOfApps);
    let mut rest: Vec<usize> = (0..gaps.len()).collect();
    rest.sort_by_key(|index| gaps[*index].span.start - gaps[*index].span.end);
    first
        .into_iter()
        .chain(rest.into_iter().map(|gap| (gap, Align::Start)))
        .collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn taskbar(edge: Edge, bounds: Rect, apps: (i32, i32), tray: i32) -> Taskbar {
        let whole = Taskbar {
            monitor: "1".to_owned(),
            edge,
            bounds,
            occupied: Vec::new(),
            apps: None,
            notifications: None,
            auto_hide: false,
        };
        let end = along(edge, bounds).end;
        Taskbar {
            apps: Some(across(&whole, apps.0, apps.1)),
            notifications: Some(across(&whole, end - tray, tray)),
            ..whole
        }
    }

    fn centered() -> Taskbar {
        taskbar(Edge::Bottom, Rect::new(0, 1032, 1920, 48), (700, 520), 260)
    }

    fn left_aligned() -> Taskbar {
        taskbar(Edge::Bottom, Rect::new(0, 1032, 1920, 48), (0, 520), 260)
    }

    fn request(placement: Placement, lengths: &[i32]) -> SegmentRequest {
        SegmentRequest {
            placement,
            lengths: lengths.to_vec(),
        }
    }

    fn default_requests() -> Vec<SegmentRequest> {
        vec![
            request(Placement::FarLeft, &[300, 180, 120]),
            request(Placement::NearNotifications, &[110, 110, 90]),
        ]
    }

    #[test]
    fn centered_icons_leave_room_on_both_sides() {
        let plan = plan(&centered(), &default_requests(), 8);
        assert!(plan.floating.is_empty());
        assert_eq!(plan.placed[0].rect, Rect::new(8, 1032, 300, 48));
        assert_eq!(plan.placed[1].rect, Rect::new(1542, 1032, 110, 48));
        assert!(
            plan.placed
                .iter()
                .all(|placed| placed.level == 0 && !placed.moved)
        );
    }

    #[test]
    fn left_aligned_icons_move_the_left_group_after_them() {
        let plan = plan(&left_aligned(), &default_requests(), 8);
        assert_eq!(plan.placed[0].rect.x, 528);
        assert!(plan.placed[0].moved);
        assert_eq!(plan.placed[1].rect.right(), 1652);
    }

    #[test]
    fn a_widgets_button_at_the_left_end_is_respected() {
        let mut taskbar = centered();
        taskbar.occupied.push(Rect::new(0, 1032, 160, 48));
        let plan = plan(&taskbar, &default_requests(), 8);
        assert_eq!(plan.placed[0].rect.x, 168);
    }

    #[test]
    fn detail_goes_before_position_and_position_before_the_taskbar() {
        let crowded = |apps| {
            let taskbar = taskbar(Edge::Bottom, Rect::new(0, 720, 1366, 48), apps, 260);
            plan(&taskbar, &default_requests(), 8)
        };
        let graphs_dropped = crowded((200, 600));
        assert_eq!(graphs_dropped.placed[0].level, 1);
        assert!(!graphs_dropped.placed[0].moved);

        let moved = crowded((60, 700));
        assert!(moved.placed[0].moved);
        assert!(moved.floating.is_empty());

        let full = crowded((0, 1100));
        assert!(full.placed.is_empty());
        assert_eq!(full.floating, [0, 1]);
    }

    #[test]
    fn vertical_taskbars_stack_from_the_top() {
        let taskbar = taskbar(Edge::Left, Rect::new(0, 0, 60, 1080), (300, 400), 200);
        let plan = plan(&taskbar, &default_requests(), 8);
        assert_eq!(plan.placed[0].rect, Rect::new(0, 8, 60, 180));
        assert_eq!(plan.placed[1].rect, Rect::new(0, 762, 60, 110));
    }

    #[test]
    fn a_second_display_without_a_clock_uses_the_far_end() {
        let mut taskbar = centered();
        taskbar.bounds.x = -1920;
        taskbar.apps = Some(Rect::new(-1220, 1032, 520, 48));
        taskbar.notifications = None;
        let plan = plan(&taskbar, &[request(Placement::SecondaryMonitor, &[110])], 8);
        assert_eq!(plan.placed[0].rect.right(), -8);
    }

    #[test]
    fn unavailable_places_have_a_reason() {
        let reason = |taskbar: Option<&Taskbar>, placement| {
            support(taskbar, false)
                .into_iter()
                .find(|support| support.placement == placement)
                .and_then(|support| support.unavailable)
        };
        assert_eq!(reason(Some(&centered()), Placement::FarLeft), None);
        assert!(reason(Some(&left_aligned()), Placement::FarLeft).is_some());
        assert!(reason(Some(&centered()), Placement::SecondaryMonitor).is_some());
        assert!(reason(None, Placement::NearNotifications).is_some());
        assert_eq!(reason(None, Placement::Floating), None);
    }

    #[test]
    fn only_a_window_over_the_whole_display_is_full_screen() {
        let monitor = Rect::new(0, 0, 1920, 1080);
        assert!(covers(monitor, monitor));
        assert!(covers(Rect::new(-8, -8, 1936, 1096), monitor));
        assert!(!covers(Rect::new(-8, -8, 1936, 1048), monitor));
    }

    fn any_edge() -> impl Strategy<Value = Edge> {
        prop_oneof![
            Just(Edge::Top),
            Just(Edge::Bottom),
            Just(Edge::Left),
            Just(Edge::Right)
        ]
    }

    fn any_placement() -> impl Strategy<Value = Placement> {
        prop_oneof![
            Just(Placement::FarLeft),
            Just(Placement::LeftOfApps),
            Just(Placement::RightOfApps),
            Just(Placement::NearNotifications),
            Just(Placement::SecondaryMonitor),
        ]
    }

    proptest! {
        /// Checked for the display sizes and scales in the test plan, and everything between.
        #[test]
        fn nothing_overlaps_and_nothing_is_lost(
            edge in any_edge(),
            origin in -4000..4000,
            length in 640..3840,
            scale in 1.0..2.0_f64,
            apps in (0..3000, 0..2500),
            tray in 0..600,
            extra in proptest::collection::vec((0..3840, 1..300), 0..4),
            wanted in proptest::collection::vec(
                (any_placement(), proptest::collection::vec(1..500, 1..4)), 0..5),
        ) {
            let thickness = (48.0 * scale) as i32;
            let bounds = if is_horizontal(edge) {
                Rect::new(origin, 0, length, thickness)
            } else {
                Rect::new(0, origin, thickness, length)
            };
            let mut taskbar = taskbar(edge, bounds, (origin + apps.0, apps.1), tray);
            for (start, size) in extra {
                taskbar.occupied.push(across(&taskbar, origin + start, size));
            }
            let requests: Vec<_> = wanted
                .into_iter()
                .map(|(placement, mut lengths)| {
                    lengths.sort_unstable_by_key(|length: &i32| -length);
                    SegmentRequest { placement, lengths }
                })
                .collect();
            let plan = plan(&taskbar, &requests, 8);

            let mut seen: Vec<_> = plan.placed.iter().map(|placed| placed.request).collect();
            seen.extend(&plan.floating);
            seen.sort_unstable();
            prop_assert_eq!(seen, (0..requests.len()).collect::<Vec<_>>());

            let taken: Vec<_> = taskbar.occupied.iter().chain(&taskbar.apps)
                .chain(&taskbar.notifications).copied().collect();
            for (index, placed) in plan.placed.iter().enumerate() {
                prop_assert!(covers(taskbar.bounds, placed.rect), "outside the taskbar");
                prop_assert!(taken.iter().all(|rect| !rect.overlaps(placed.rect)), "collision");
                prop_assert!(plan.placed[..index].iter()
                    .all(|other| !other.rect.overlaps(placed.rect)), "groups overlap");
            }
        }
    }
}
