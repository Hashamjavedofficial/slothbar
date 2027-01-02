//! One open surface: its window, focus, pinning, size and keyboard shortcuts.

use std::time::Duration;

use egui::{
    CursorIcon, Key, Modifiers, Pos2, Rangef, Rect, ResizeDirection, Sense, Ui, Vec2,
    ViewportClass, ViewportCommand, ViewportId, pos2, vec2,
};
use slothbar_core::overlay::{HistoryRange, OverlayKind, OverlayPreferences, OverlaySettings};
use slothbar_core::sample::ProcessKey;
use slothbar_core::{DemandGuard, SourceId, Timestamp};
use slothbar_theme::Icon;
use slothbar_theme::tokens::{motion_ms, stroke};

use super::ending::{self, EndQuestion};
use super::graph::Series;
use super::inspector::Inspector;
use super::paint::{Canvas, background, sides};
use super::table::TableState;
use super::{Action, Inputs, SETTLING, Shared, content, inspector, view};

/// Width of the invisible border that resizes the window.
const EDGE: f32 = 5.0;
pub(crate) const TITLE_HEIGHT: f32 = 36.0;

pub(crate) struct Window {
    pub id: ViewportId,
    pub kind: OverlayKind,
    pub pinned: bool,
    pub table: TableState,
    pub range: HistoryRange,
    /// The selected moment, as a monotonic time.
    pub cursor: Option<Duration>,
    /// The GPU that automatic selection settled on.
    pub gpu: Option<SourceId>,
    pub inspector: Inspector,
    /// The program that the user is about to end.
    pub question: Option<EndQuestion>,
    /// Graph data of the last drawn sample.
    pub graphs: GraphCache,
    pub opening_size: Vec2,
    pub position: Option<Pos2>,
    /// The current inner size, once the window exists.
    size: Option<Vec2>,
    /// The size to continue with after [`Self::reopen`].
    pub reopened_size: Option<Vec2>,
    /// Where the window is, if the desktop tells.
    pub outer_rect: Option<Rect>,
    /// The left and right edge of the window's display.
    pub monitor: Option<Rangef>,
    /// Physical pixels per point on the window's display.
    pub scale: Option<f32>,
    pub focused: bool,
    pub was_focused: bool,
    pub focus_requested: bool,
    pub closing: bool,
    /// Whether the user closed it here, and not by turning to something else.
    pub dismissed: bool,
    /// The open surface that this one was opened from.
    pub opener: Option<ViewportId>,
    /// Physical pixels per point where it should open, until it is known to be in the right place.
    place_scale: Option<f32>,
    grab: Grab,
    /// The button that had the keyboard focus when it opened a menu.
    menu_button: Option<egui::Id>,
    /// Whether the system has created the window. The first layout can come before that.
    pub exists: bool,
    /// When it was first drawn, in the engine's time.
    pub shown_since: Option<Timestamp>,
    opened_at: Option<f64>,
    _demand: Vec<DemandGuard>,
}

/// Moving or resizing by the window manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    None,
    /// Asked for at this time.
    Started(Timestamp),
    /// It took the focus and has not returned it.
    Held,
}

/// Resampling thousands of points on every pointer movement would be wasteful.
#[derive(Default)]
pub(crate) struct GraphCache {
    pub key: Option<(u64, u64, HistoryRange, Option<SourceId>)>,
    pub series: Vec<Series>,
}

impl Window {
    pub fn new(
        kind: OverlayKind,
        preferences: OverlayPreferences,
        opening_size: Vec2,
        (position, place_scale): (Option<Pos2>, Option<f32>),
        demand: Vec<DemandGuard>,
        id: ViewportId,
    ) -> Self {
        Self {
            id,
            kind,
            pinned: false,
            table: TableState::new(preferences.sort, preferences.descending),
            range: preferences.range,
            cursor: None,
            gpu: None,
            inspector: Inspector::default(),
            question: None,
            graphs: GraphCache::default(),
            opening_size,
            position,
            size: None,
            reopened_size: None,
            outer_rect: None,
            monitor: None,
            scale: None,
            focused: false,
            was_focused: false,
            focus_requested: true,
            closing: false,
            dismissed: false,
            opener: None,
            place_scale,
            grab: Grab::None,
            menu_button: None,
            exists: false,
            shown_since: None,
            opened_at: None,
            _demand: demand,
        }
    }

    /// Opens the window again where it is, in a new context.
    pub fn reopen(&mut self) {
        self.position = self.outer_rect.map(|rect| rect.min).or(self.position);
        self.reopened_size = self.size.or(self.reopened_size);
        self.focused = false;
        self.was_focused = false;
        self.place_scale = self.scale;
        self.grab = Grab::None;
        self.opened_at = None;
        self.shown_since = None;
    }

    /// What to remember. `usual` is the size it would open with anyway.
    pub fn preferences(&self, usual: Vec2) -> OverlayPreferences {
        let size = self.size.unwrap_or(usual);
        // A placement can shrink the window to fit a small screen. That is not a choice.
        let resized = self.size.is_some() && (size - self.opening_size).length() > 1.0;
        let points = |size: Vec2| [size.x.round() as u32, size.y.round() as u32];
        OverlayPreferences {
            sort: self.table.sort,
            descending: self.table.descending,
            range: self.range,
            size: if resized || usual != default_size(self.kind) {
                Some(points(if resized { size } else { usual }))
            } else {
                None
            },
        }
    }

    pub fn inspect(&mut self, process: ProcessKey, cursor: Option<Duration>) {
        self.inspector = Inspector::new(process);
        self.question = None;
        self.cursor = cursor;
    }

    pub fn hold_gpu(&mut self, inputs: &Inputs<'_>, preferences: &OverlaySettings) {
        if self.kind != OverlayKind::Gpu {
            return;
        }
        if let Some((_, sample)) = &inputs.snapshot.gpu.last_good
            && let Some(device) =
                content::choose_gpu(sample, preferences.gpu.as_ref(), self.gpu.as_ref())
            && self.gpu.as_ref() != Some(&device.id)
        {
            self.gpu = Some(device.id.clone());
        }
    }

    pub fn show(&mut self, ui: &mut Ui, class: ViewportClass, shared: &mut Shared<'_>) {
        self.shown_since.get_or_insert(shared.inputs.now);
        // Asked before drawing, because a menu that Escape closes is gone afterwards.
        let menu_open = egui::Popup::is_any_open(ui.ctx());
        let separate = class != ViewportClass::EmbeddedWindow;
        self.exists = !separate || ui.input(|input| input.viewport().title.is_some());
        if separate {
            self.track_window(ui, shared.inputs.now);
            self.correct_position(ui, shared.inputs.now);
        }
        if std::mem::take(&mut self.focus_requested) && separate {
            ui.ctx().send_viewport_cmd(ViewportCommand::Focus);
        }
        self.fade_in(ui, shared.inputs.settings.reduced_motion);

        let rect = if separate {
            ui.max_rect()
        } else {
            // Without windows of its own, egui draws the surface inside the main window.
            let (rect, _) = ui.allocate_exact_size(self.opening_size, Sense::hover());
            rect
        };
        let p = shared.inputs.mode.palette();
        background(ui, rect, p);
        let mut canvas = Canvas {
            ui,
            p,
            rect: rect.shrink(stroke::HAIRLINE),
            y: rect.top() + stroke::HAIRLINE,
        };
        if self.kind == OverlayKind::Inspector {
            inspector::show(self, &mut canvas, shared);
        } else {
            view::show(self, &mut canvas, shared);
        }
        sides(ui, rect, p);
        self.shortcuts(ui, menu_open, shared.actions);
        self.return_from_menu(ui, menu_open);
        if separate && resize_edges(ui, rect) {
            self.grab = Grab::Started(shared.inputs.now);
        }
    }

    /// A window is created with the scale of the display where the system would have put it. On a
    /// display with another scale, its position in points then means other pixels, so it is moved
    /// once its real scale is known.
    fn correct_position(&mut self, ui: &Ui, now: Timestamp) {
        let (Some(scale), Some(wanted)) = (self.place_scale, self.position) else {
            return;
        };
        let Some(actual) = self.outer_rect else {
            return;
        };
        let current = ui.pixels_per_point();
        let wanted = wanted.to_vec2() * scale / current;
        if (actual.min.to_vec2() - wanted).length() <= 1.5 {
            self.place_scale = None;
        } else if self
            .shown_since
            .is_some_and(|since| now.elapsed_since(since) < SETTLING)
        {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::OuterPosition(wanted.to_pos2()));
        } else {
            // The desktop wants it elsewhere.
            self.place_scale = None;
        }
    }

    /// Whether it lacks the focus only because the user is moving or resizing it. Some window
    /// managers take the focus for as long as that lasts.
    pub fn is_grabbed(&self) -> bool {
        matches!(self.grab, Grab::Held)
    }

    fn track_grab(&mut self, now: Timestamp) {
        self.grab = match self.grab {
            Grab::Started(at) if !self.focused => {
                if now.elapsed_since(at) < SETTLING {
                    Grab::Held
                } else {
                    Grab::None
                }
            }
            Grab::Held if self.focused => Grab::None,
            grab => grab,
        };
    }

    fn track_window(&mut self, ui: &Ui, now: Timestamp) {
        self.scale = Some(ui.pixels_per_point());
        ui.input(|input| {
            let viewport = input.viewport();
            self.focused = viewport.focused.unwrap_or(false);
            self.was_focused |= self.focused;
            self.outer_rect = viewport.outer_rect;
            self.size = viewport.inner_rect.map(|rect| rect.size()).or(self.size);
            if let (Some(outer), Some(monitor)) = (viewport.outer_rect, viewport.monitor_size)
                && monitor.x > 0.0
            {
                // Displays of one width side by side. Only used to choose a side for the inspector.
                let left = (outer.center().x / monitor.x).floor() * monitor.x;
                self.monitor = Some(Rangef::new(left, left + monitor.x));
            }
            if viewport.close_requested() {
                self.closing = true;
            }
        });
        self.track_grab(now);
    }

    /// Starts partly visible, so that the first frame already shows the readings.
    fn fade_in(&mut self, ui: &mut Ui, reduced_motion: bool) {
        let now = ui.input(|input| input.time);
        if !self.exists {
            return;
        }
        let opened_at = *self.opened_at.get_or_insert(now);
        let passed = (now - opened_at) as f32 * 1000.0 / motion_ms::OVERLAY_IN as f32;
        if !reduced_motion && passed < 1.0 {
            ui.set_opacity(0.5 + 0.5 * passed.max(0.0));
            ui.ctx().request_repaint();
        }
    }

    fn shortcuts(&mut self, ui: &Ui, menu_open: bool, actions: &mut Vec<Action>) {
        if ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::P)) {
            self.pinned = !self.pinned;
        }
        // An open menu closes first, by itself.
        if menu_open || !ui.input(|input| input.key_pressed(Key::Escape)) {
            return;
        }
        if self.question.is_some() {
            ending::dismiss(self, ui);
        } else if !self.table.search.is_empty() {
            self.table.search.clear();
        } else if self.cursor.is_some() {
            self.cursor = None;
        } else {
            self.dismiss(actions);
        }
    }

    /// Gives the keyboard focus back to the button whose menu has closed. Otherwise the next Tab
    /// would start again at the first button.
    fn return_from_menu(&mut self, ui: &Ui, was_open: bool) {
        let is_open = egui::Popup::is_any_open(ui.ctx());
        if is_open && !was_open {
            self.menu_button = ui.memory(egui::Memory::focused);
        } else if was_open && !is_open {
            let button = self.menu_button.take();
            // After a click somewhere, the keyboard is not what the user is using.
            if let Some(button) = button.filter(|_| !ui.input(|input| input.pointer.any_click())) {
                ui.memory_mut(|memory| memory.request_focus(button));
            }
        }
    }

    /// Closes the surface because the user asked for it here. The focus goes back to where the
    /// surface was opened from.
    pub fn dismiss(&mut self, actions: &mut Vec<Action>) {
        self.closing = true;
        self.dismissed = true;
        if self.opener.is_none() {
            actions.push(Action::ReturnFocus);
        }
    }

    /// Draws the pin and close buttons at the right end of the title row, and `extra` buttons
    /// left of them. Returns where the buttons start and which extra button was clicked.
    pub fn title_buttons(
        &mut self,
        canvas: &Canvas<'_>,
        actions: &mut Vec<Action>,
        extra: &[(Icon, &str)],
    ) -> (f32, Option<usize>, Vec<egui::Response>) {
        let center = canvas.rect.top() + TITLE_HEIGHT / 2.0;
        let place = |index: usize| {
            Rect::from_center_size(
                pos2(canvas.rect.right() - 19.0 - 32.0 * index as f32, center),
                vec2(26.0, 26.0),
            )
        };
        let mut clicked = None;
        let mut responses = Vec::new();
        for (index, (icon, name)) in extra.iter().enumerate().rev() {
            let response = canvas.icon_button(place(index + 2), *icon, name, None);
            if response.clicked() {
                clicked = Some(index);
            }
            responses.push(response);
        }
        responses.reverse();
        let pin = if self.pinned { "Unpin" } else { "Pin" };
        if canvas
            .icon_button(place(1), Icon::Pin, pin, Some(self.pinned))
            .clicked()
        {
            self.pinned = !self.pinned;
        }
        if canvas
            .icon_button(place(0), Icon::Close, "Close", None)
            .clicked()
        {
            self.dismiss(actions);
        }
        (place(extra.len() + 1).left(), clicked, responses)
    }

    /// Lets the user move the window by its title row. Draw the buttons after this.
    pub fn drag_area(&mut self, canvas: &Canvas<'_>, height: f32, now: Timestamp) {
        let area = Rect::from_min_size(canvas.rect.min, vec2(canvas.rect.width(), height));
        let id = canvas.ui.scope_id().with("move");
        // Sensing clicks too makes this wait for movement, so a press alone never moves the window.
        let sense = Sense::CLICK | Sense::DRAG;
        if canvas.ui.interact(area, id, sense).drag_started() {
            canvas
                .ui
                .ctx()
                .send_viewport_cmd(ViewportCommand::StartDrag);
            self.grab = Grab::Started(now);
            forget_press(canvas.ui.ctx());
        }
    }
}

pub(crate) fn default_size(kind: OverlayKind) -> Vec2 {
    use slothbar_theme::tokens::overlay;
    if kind == OverlayKind::Inspector {
        inspector::SIZE
    } else {
        vec2(overlay::WIDTH, overlay::HEIGHT)
    }
}

/// The system takes over the pointer and may keep the release of the button to itself. Without
/// this, the next press would count as part of this drag and do nothing.
fn forget_press(ctx: &egui::Context) {
    ctx.stop_dragging();
    ctx.input_mut(|input| input.pointer = egui::PointerState::default());
}

/// The window has no frame, so its edges resize it here. Returns whether that just began.
fn resize_edges(ui: &Ui, rect: Rect) -> bool {
    use ResizeDirection as To;
    let (min, max) = (rect.min, rect.max);
    let corner = |at: Pos2| Rect::from_center_size(at, Vec2::splat(EDGE * 4.0)).intersect(rect);
    let edges = [
        (
            To::North,
            Rect::from_min_max(min, pos2(max.x, min.y + EDGE)),
            CursorIcon::ResizeVertical,
        ),
        (
            To::South,
            Rect::from_min_max(pos2(min.x, max.y - EDGE), max),
            CursorIcon::ResizeVertical,
        ),
        (
            To::West,
            Rect::from_min_max(min, pos2(min.x + EDGE, max.y)),
            CursorIcon::ResizeHorizontal,
        ),
        (
            To::East,
            Rect::from_min_max(pos2(max.x - EDGE, min.y), max),
            CursorIcon::ResizeHorizontal,
        ),
        (To::NorthWest, corner(min), CursorIcon::ResizeNwSe),
        (To::SouthEast, corner(max), CursorIcon::ResizeNwSe),
        (
            To::NorthEast,
            corner(pos2(max.x, min.y)),
            CursorIcon::ResizeNeSw,
        ),
        (
            To::SouthWest,
            corner(pos2(min.x, max.y)),
            CursorIcon::ResizeNeSw,
        ),
    ];
    let mut began = false;
    for (direction, area, cursor) in edges {
        let id = ui
            .scope_id()
            .with(("resize", cursor as u8, area.min.x as i32, area.min.y as i32));
        let response = ui.interact(area, id, Sense::DRAG).on_hover_cursor(cursor);
        if response.drag_started() {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(direction));
            began = true;
            forget_press(ui.ctx());
        }
    }
    began
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_focus_lost_right_after_a_grab_belongs_to_it() {
        let at = |millis| Timestamp {
            unix_millis: 0,
            monotonic: Duration::from_millis(millis),
        };
        let mut window = Window::new(
            OverlayKind::Cpu,
            OverlaySettings::default().view(OverlayKind::Cpu),
            Vec2::splat(400.0),
            (None, None),
            Vec::new(),
            ViewportId::ROOT,
        );
        window.grab = Grab::Started(at(1000));
        window.focused = true;
        window.track_grab(at(1010));
        assert!(!window.is_grabbed());
        window.focused = false;
        window.track_grab(at(1020));
        assert!(window.is_grabbed());
        // However long the user holds it.
        window.track_grab(at(60_000));
        assert!(window.is_grabbed());
        window.focused = true;
        window.track_grab(at(60_010));
        window.focused = false;
        window.track_grab(at(60_020));
        assert!(!window.is_grabbed());

        // Windows moves a window without taking its focus.
        window.grab = Grab::Started(at(1000));
        window.track_grab(at(5000));
        assert!(!window.is_grabbed());
    }
}
