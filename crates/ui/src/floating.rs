//! The floating widget on the desktop.

use egui::{Popup, Pos2, Rect, Sense, SetOpenCommand, Ui, Vec2, pos2, vec2};
use slothbar_core::layout::{Layout, MetricItem, Placement};
use slothbar_theme::tokens::space;
use slothbar_widgets::compact::{Detail, StripStyle, StripView, Throttle};

use crate::{Action, Host, View, cells, controls};

/// Room for the menu.
const MENU: Vec2 = vec2(240.0, 176.0);

/// What happened in the widget.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Actions for the application.
    pub actions: Vec<Action>,
    /// Whether the user asked for the main window.
    pub open: bool,
    /// Whether the user asked for the layout editor.
    pub edit: bool,
    /// Whether the user started to drag the widget. The window then follows the pointer.
    pub drag: bool,
    /// The size that the content needs, with the menu while that is open.
    pub size: Vec2,
    /// Whether the menu is open.
    pub menu: bool,
}

/// The metrics that the widget shows: those placed on the desktop, and those whose position does
/// not exist on this system.
#[must_use]
pub fn items<'a>(layout: &'a Layout, host: &Host) -> Vec<&'a MetricItem> {
    if !layout.floating.visible {
        return Vec::new();
    }
    layout
        .items
        .iter()
        .filter(|item| host.effective(item.placement) == Placement::Floating)
        .collect()
}

/// The drawing of the widget, kept between frames.
#[derive(Debug, Default)]
pub struct State {
    strip: StripView,
    throttle: Throttle,
}

/// Draws the widget into its own window.
pub fn show(ui: &mut Ui, view: &View<'_>, state: &mut State) -> Outcome {
    let mut outcome = Outcome::default();
    let layout = &view.settings.layout;
    // Behind the cells, so that a drag that starts on one still clicks it when it does not move.
    let background = ui.interact(
        ui.max_rect(),
        ui.scope_id().with("move"),
        Sense::click_and_drag(),
    );
    let (mut cells, groups) = cells::content(view, layout);
    state.throttle.apply(&mut cells, view.now);
    let style = StripStyle::floating(layout, *view.palette, ui.pixels_per_point());
    let group = groups
        .into_iter()
        .find(|group| group.placement == Placement::Floating);
    if let Some(group) = group {
        let cells = &cells[group.cells];
        let shown = ui.scope(|ui| state.strip.show(ui, cells, Detail::Graphs, &style, None));
        outcome.actions.extend(shown.inner.map(Action::OpenOverlay));
        outcome.size = shown.response.rect.size();
    }
    outcome.drag = background.drag_started();
    // Anywhere on the widget, also on a metric.
    let asked = ui.input(|input| input.pointer.secondary_clicked());
    let menu = Popup::context_menu(&background)
        .open_memory(asked.then_some(SetOpenCommand::Bool(true)))
        .show(|ui| menu(ui, view, &mut outcome));
    if menu.is_some() {
        // A menu cannot leave its window, so the window grows for it.
        outcome.menu = true;
        outcome.size = outcome.size.max(MENU);
    }
    if background.double_clicked() {
        outcome.open = true;
    }
    outcome
}

fn menu(ui: &mut Ui, view: &View<'_>, outcome: &mut Outcome) {
    let palette = view.palette;
    ui.set_min_width(MENU.x - 2.0 * space::LG);
    let mut change = |edit: &dyn Fn(&mut Layout)| {
        let mut settings = view.settings.clone();
        edit(&mut settings.layout);
        outcome.actions.push(Action::Change(Box::new(settings)));
    };
    let on_top = view.settings.layout.floating.always_on_top;
    let label = if on_top {
        "Allow other windows in front"
    } else {
        "Keep above other windows"
    };
    if controls::button(ui, palette, label).clicked() {
        change(&|layout| layout.floating.always_on_top = !on_top);
        ui.close();
    }
    if controls::button(ui, palette, "Hide this widget").clicked() {
        change(&|layout| layout.floating.visible = false);
        ui.close();
    }
    if controls::button(ui, palette, "Change what it shows").clicked() {
        outcome.edit = true;
        ui.close();
    }
    if controls::button(ui, palette, "Open SlothBar").clicked() {
        outcome.open = true;
        ui.close();
    }
    if controls::button(ui, palette, "Quit SlothBar").clicked() {
        outcome.actions.push(Action::Quit);
        ui.close();
    }
}

/// Where the widget goes: the saved place if enough of it is on a display, and otherwise the lower
/// right corner of the first display. `displays` are usable areas in logical pixels.
#[must_use]
pub fn position(saved: Option<[i32; 2]>, size: Vec2, displays: &[Rect]) -> Option<Pos2> {
    /// Enough to see and grab.
    const REACHABLE: f32 = 24.0;
    const MARGIN: f32 = 16.0;
    let saved = saved.map(|[x, y]| pos2(x as f32, y as f32));
    if let Some(saved) = saved {
        let widget = Rect::from_min_size(saved, size);
        let reachable = |display: &Rect| {
            let common = display.intersect(widget);
            common.width() >= REACHABLE.min(size.x) && common.height() >= REACHABLE.min(size.y)
        };
        if displays.is_empty() || displays.iter().any(reachable) {
            return Some(saved);
        }
    }
    displays
        .first()
        .map(|display| display.right_bottom() - size - vec2(MARGIN, MARGIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_widget_on_a_removed_display_comes_back() {
        let size = vec2(120.0, 80.0);
        let first = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1040.0));
        let second = Rect::from_min_size(pos2(1920.0, 0.0), vec2(1280.0, 1024.0));
        let saved = Some([2500, 300]);
        let both = position(saved, size, &[first, second]);
        assert_eq!(both, Some(pos2(2500.0, 300.0)));
        let one = position(saved, size, &[first]).expect("has a place");
        assert!(first.contains_rect(Rect::from_min_size(one, size)));
        // A sliver at the edge cannot be grabbed.
        let hidden = position(Some([1915, 300]), size, &[first]).expect("has a place");
        assert!(first.contains_rect(Rect::from_min_size(hidden, size)));
        // Nothing is known about displays, so the saved place is trusted.
        assert_eq!(position(saved, size, &[]), Some(pos2(2500.0, 300.0)));
        assert_eq!(position(None, size, &[]), None);
    }
}
