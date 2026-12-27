//! The window of the floating widget.

use std::time::Duration;

use egui::{
    PointerState, Pos2, Rect, Vec2, ViewportBuilder, ViewportCommand, ViewportId, WindowLevel,
    pos2, vec2,
};
use slothbar_core::Topic;
use slothbar_platform::Shell;
use slothbar_ui::overlay::Place;
use slothbar_ui::{Action, View, floating, value};

use crate::background::Background;

/// What the user asked for that concerns the main window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wish {
    #[default]
    Nothing,
    /// Show the main window.
    Open,
    /// Show the layout editor.
    Edit,
}

/// The floating widget. It is a child of the main window, which may be hidden meanwhile.
#[derive(Debug)]
pub struct Widget {
    open: bool,
    drawing: floating::State,
    /// The size that the content needed in the last frame.
    size: Vec2,
    /// Whether the window was put in its place, and the saved place that this followed.
    placed: Option<Option<[i32; 2]>>,
    /// Notices when the user moved the window.
    rest: Rest,
    /// Where the window is, and the display it is on.
    surroundings: Option<(Rect, Rect)>,
    /// Where the window was before it moved to make room for its menu.
    before_menu: Option<Pos2>,
}

/// Finds out where the user left the window. The system moves it, and does not say when the user
/// let go, so a place counts once the window has stayed there for a moment.
#[derive(Debug, Default)]
struct Rest {
    home: Option<Pos2>,
    seen: Option<(Pos2, f64)>,
}

impl Rest {
    /// Seconds in one place.
    const STILL: f64 = 0.5;

    /// Takes the next place where the window stays as its known one, without reporting it.
    const fn reset(&mut self) {
        self.home = None;
        self.seen = None;
    }

    /// The new place, once, after the window was moved to it and stayed.
    fn moved(&mut self, place: Pos2, time: f64) -> Option<Pos2> {
        match self.seen {
            Some((seen, since)) if seen == place => {
                if time - since < Self::STILL || self.home == Some(place) {
                    return None;
                }
                self.home.replace(place).map(|_| place)
            }
            _ => {
                self.seen = Some((place, time));
                None
            }
        }
    }
}

impl Default for Widget {
    fn default() -> Self {
        Self {
            open: false,
            drawing: floating::State::default(),
            size: vec2(160.0, 48.0),
            placed: None,
            rest: Rest::default(),
            surroundings: None,
            before_menu: None,
        }
    }
}

/// Whether the widget has anything to show here. It waits for the first launch to be completed. A
/// taskbar strip draws the floating widget by itself, without a graphics context.
pub fn is_wanted(background: &Background) -> bool {
    background.strip().is_none()
        && background.settings.onboarded
        && !floating::items(&background.settings.layout, &background.host).is_empty()
}

/// What has to be measured for the widget.
pub fn topics(background: &Background) -> impl Iterator<Item = Topic> {
    floating::items(&background.settings.layout, &background.host)
        .into_iter()
        .filter_map(|item| value::topic(item.metric))
}

impl Widget {
    /// Whether its window exists.
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// Notes that the window is gone, which happens when it is no longer shown.
    pub const fn close(&mut self) {
        self.open = false;
        self.placed = None;
        self.before_menu = None;
        self.rest.reset();
    }

    /// A place for a window of `size` next to the widget.
    pub fn beside(&self, size: Vec2) -> Option<Place> {
        self.surroundings
            .map(|(widget, display)| beside(widget, display, size).into())
    }

    /// Shows the widget for this frame.
    pub fn show(
        &mut self,
        context: &egui::Context,
        view: &View<'_>,
        shell: &dyn Shell,
    ) -> (Vec<Action>, Wish) {
        self.open = true;
        let layout = &view.settings.layout.floating;
        let level = if layout.always_on_top {
            WindowLevel::AlwaysOnTop
        } else {
            WindowLevel::Normal
        };
        let builder = ViewportBuilder::default()
            .with_title("SlothBar widget")
            .with_app_id("slothbar")
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false)
            .with_active(false)
            .with_window_level(level)
            .with_inner_size(self.size);
        let id = ViewportId::from_hash_of("floating widget");
        context.show_viewport_immediate(id, builder, |ui, _| self.content(ui, view, shell))
    }

    fn content(
        &mut self,
        ui: &mut egui::Ui,
        view: &View<'_>,
        shell: &dyn Shell,
    ) -> (Vec<Action>, Wish) {
        let mut outcome = floating::show(ui, view, &mut self.drawing);
        let context = ui.ctx().clone();
        let size = outcome.size.ceil();
        let resized = size != self.size;
        if resized {
            self.size = size;
            context.send_viewport_cmd(ViewportCommand::InnerSize(size));
        }
        if outcome.drag {
            context.send_viewport_cmd(ViewportCommand::StartDrag);
            // The system takes over the pointer and may keep the release to itself. Without this,
            // the next press would count as part of this drag and do nothing.
            context.stop_dragging();
            context.input_mut(|input| input.pointer = PointerState::default());
        }
        let (outer, monitor, focused, time) = context.input(|input| {
            let viewport = input.viewport();
            let place = viewport.outer_rect.map(|outer| outer.min);
            (place, viewport.monitor_size, viewport.focused, input.time)
        });
        if let (Some(place), false) = (outer, outcome.menu) {
            let displays = displays(shell, monitor);
            let here = displays.into_iter().find(|display| display.contains(place));
            self.surroundings = here.map(|display| (Rect::from_min_size(place, size), display));
        }
        let saved = view.settings.layout.floating.position;
        if outcome.menu {
            if focused == Some(false) {
                egui::Popup::close_all(&context);
            }
            self.make_room(&context, outer, &displays(shell, monitor));
        } else if let Some(before) = self.before_menu.take() {
            context.send_viewport_cmd(ViewportCommand::OuterPosition(before));
            self.rest.reset();
        } else if self.placed != Some(saved) && !self.is_home(saved) || (resized && saved.is_none())
        {
            // The size of the display is known only after the window exists.
            let displays = displays(shell, monitor);
            if let Some(place) = floating::position(saved, size, &displays) {
                context.send_viewport_cmd(ViewportCommand::OuterPosition(place));
                self.placed = Some(saved);
                self.rest.reset();
            }
        } else if let Some(place) = outer {
            if let Some(place) = self.rest.moved(place.round(), time) {
                let place = Some([place.x as i32, place.y as i32]);
                self.placed = Some(place);
                let mut settings = view.settings.clone();
                settings.layout.floating.position = place;
                outcome.actions.push(Action::Change(Box::new(settings)));
            } else if self.rest.home != Some(place.round()) {
                context.request_repaint_after(Duration::from_secs_f64(Rest::STILL));
            }
        }
        if context.input(|input| input.viewport().close_requested()) {
            let mut settings = view.settings.clone();
            settings.layout.floating.visible = false;
            outcome.actions.push(Action::Change(Box::new(settings)));
        }
        let wish = match (outcome.edit, outcome.open) {
            (true, _) => Wish::Edit,
            (_, true) => Wish::Open,
            _ => Wish::Nothing,
        };
        (outcome.actions, wish)
    }
}

impl Widget {
    /// Whether the window already is at the saved place, because the user moved it there.
    fn is_home(&self, saved: Option<[i32; 2]>) -> bool {
        let saved = saved.map(|[x, y]| pos2(x as f32, y as f32));
        saved.is_some() && self.rest.home == saved
    }

    /// Moves the window while its menu is open, if the menu would leave the display.
    fn make_room(&mut self, context: &egui::Context, outer: Option<Pos2>, displays: &[Rect]) {
        let Some(place) = outer.filter(|_| self.before_menu.is_none()) else {
            return;
        };
        self.before_menu = Some(place);
        if let Some(display) = displays.iter().find(|display| display.contains(place)) {
            let there = place.min(display.max - self.size).max(display.min);
            if there != place {
                context.send_viewport_cmd(ViewportCommand::OuterPosition(there));
            }
        }
    }
}

/// A place on `display` beside `widget`, on the left if there is room and level with its lower edge.
fn beside(widget: Rect, display: Rect, size: Vec2) -> Rect {
    const GAP: f32 = 8.0;
    let left = widget.left() - GAP - size.x;
    let x = if left >= display.left() {
        left
    } else {
        widget.right() + GAP
    };
    let place = pos2(x, widget.bottom() - size.y);
    Rect::from_min_size(place.min(display.max - size).max(display.min), size)
}

/// Usable areas in logical pixels. Without a list from the system, the display that the window is
/// on stands in for all of them.
fn displays(shell: &dyn Shell, current: Option<Vec2>) -> Vec<Rect> {
    let mut monitors = shell.monitors().unwrap_or_default();
    monitors.sort_by_key(|monitor| !monitor.primary);
    let known: Vec<Rect> = monitors
        .iter()
        .map(|monitor| {
            let area = monitor.work_area;
            let (scale, corner) = (monitor.scale, pos2(area.x as f32, area.y as f32));
            let size = vec2(area.width as f32, area.height as f32) / scale;
            Rect::from_min_size((corner.to_vec2() / scale).to_pos2(), size)
        })
        .collect();
    if known.is_empty() {
        let whole = current.map(|size| Rect::from_min_size(pos2(0.0, 0.0), size));
        return whole.into_iter().collect();
    }
    known
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overlay_opens_next_to_the_widget_and_on_the_display() {
        let display = Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0));
        let size = vec2(420.0, 560.0);
        for corner in [
            pos2(1278.0, 746.0),
            pos2(4.0, 4.0),
            pos2(4.0, 746.0),
            pos2(700.0, 300.0),
        ] {
            let widget = Rect::from_min_size(corner, vec2(106.0, 138.0));
            let place = beside(widget, display, size);
            assert!(display.contains_rect(place), "{corner:?} {place:?}");
            assert!(!place.intersects(widget), "{corner:?} {place:?}");
        }
    }

    #[test]
    fn only_a_place_that_the_user_chose_is_saved() {
        let (corner, elsewhere) = (pos2(900.0, 700.0), pos2(200.0, 100.0));
        let mut rest = Rest::default();
        // Where the application put it.
        assert_eq!(rest.moved(corner, 0.0), None);
        assert_eq!(rest.moved(corner, 1.0), None);
        // On the way.
        assert_eq!(rest.moved(pos2(500.0, 400.0), 1.1), None);
        assert_eq!(rest.moved(elsewhere, 1.3), None);
        assert_eq!(rest.moved(elsewhere, 1.5), None);
        // Left there, and reported once.
        assert_eq!(rest.moved(elsewhere, 1.9), Some(elsewhere));
        assert_eq!(rest.moved(elsewhere, 3.0), None);
    }
}
