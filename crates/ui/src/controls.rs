//! Controls that follow the design system, each with a name for assistive technology and a visible
//! keyboard focus.

use egui::{
    Align2, Color32, CornerRadius, FontId, Painter, Rect, Response, RichText, Role, Sense, Stroke,
    StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};
use slothbar_core::layout::{Metric, Rgb};
use slothbar_core::{Unavailable, UnavailableKind};
use slothbar_theme::tokens::{HIT_TARGET_MIN, icon as icon_size, radius, space, stroke, text};
use slothbar_theme::{
    Icon, Palette, data_font, data_strong, focus_ring, hang_line, icon, ui_font, ui_medium,
};

/// The color of `metric`.
#[must_use]
pub const fn metric_color(metric: Metric, palette: &Palette) -> Color32 {
    match metric {
        Metric::Cpu | Metric::Temperature => palette.cpu,
        Metric::Gpu => palette.gpu,
        Metric::Memory => palette.ram,
        Metric::Download => palette.down,
        Metric::Upload => palette.up,
        Metric::Disk => palette.disk,
        Metric::Battery | Metric::Latency | Metric::Quota | Metric::Clock => palette.accent,
    }
}

/// The icon of `metric`.
#[must_use]
pub const fn metric_icon(metric: Metric) -> Icon {
    match metric {
        Metric::Cpu => Icon::Cpu,
        Metric::Gpu => Icon::Gpu,
        Metric::Memory => Icon::Ram,
        Metric::Download => Icon::Down,
        Metric::Upload => Icon::Up,
        Metric::Disk => Icon::Disk,
        Metric::Temperature => Icon::Temperature,
        Metric::Battery => Icon::Battery,
        Metric::Latency => Icon::SpeedTest,
        Metric::Quota => Icon::Export,
        Metric::Clock => Icon::History,
    }
}

/// Converts a color from the settings.
#[must_use]
pub const fn color(rgb: Rgb) -> Color32 {
    let [red, green, blue] = rgb.0;
    Color32::from_rgb(red, green, blue)
}

/// Draws the focus ring if `response` has keyboard focus.
pub fn show_focus(ui: &Ui, response: &Response, palette: &Palette) {
    if response.has_focus() {
        focus_ring(ui.painter(), response.rect, palette);
    }
}

/// The one main action of a view.
pub fn primary_button(ui: &mut Ui, palette: &Palette, label: &str) -> Response {
    let label = RichText::new(label)
        .font(ui_medium(text::BODY))
        .color(palette.on_accent);
    let response = ui.add(
        egui::Button::new(label)
            .fill(palette.accent)
            .stroke(Stroke::new(stroke::HAIRLINE, palette.accent)),
    );
    show_focus(ui, &response, palette);
    response
}

/// Any other action.
pub fn button(ui: &mut Ui, palette: &Palette, label: &str) -> Response {
    let response = ui.button(label);
    show_focus(ui, &response, palette);
    response
}

/// An action that removes something.
pub fn danger_button(ui: &mut Ui, palette: &Palette, label: &str) -> Response {
    let label = RichText::new(label)
        .font(ui_medium(text::BODY))
        .color(palette.critical);
    let response =
        ui.add(egui::Button::new(label).stroke(Stroke::new(stroke::HAIRLINE, palette.critical)));
    show_focus(ui, &response, palette);
    response
}

/// An action written as a link.
pub fn link(ui: &mut Ui, palette: &Palette, label: &str) -> Response {
    let label = RichText::new(label)
        .font(ui_medium(text::BODY))
        .color(palette.accent);
    let response = ui.add(egui::Button::new(label).frame(false));
    show_focus(ui, &response, palette);
    response
}

/// A square button with an icon. `name` is the accessible name and the tooltip.
pub fn icon_button(
    ui: &mut Ui,
    palette: &Palette,
    symbol: Icon,
    name: &str,
    selected: bool,
) -> Response {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::splat(HIT_TARGET_MIN + 2.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, name));
    if ui.is_rect_visible(rect) {
        fill_state(ui.painter(), rect, &response, selected, palette);
        let ink = if ui.is_enabled() {
            palette.text_secondary
        } else {
            palette.border_strong
        };
        let origin = rect.center() - Vec2::splat(icon_size::REGULAR / 2.0);
        icon(ui.painter(), symbol, origin, icon_size::REGULAR, ink);
        show_focus(ui, &response, palette);
    }
    response.on_hover_text(name)
}

fn fill_state(painter: &Painter, rect: Rect, response: &Response, selected: bool, p: &Palette) {
    let fill = if selected {
        p.selected
    } else if response.hovered() {
        p.hover
    } else {
        return;
    };
    painter.rect_filled(rect, radius::CONTROL, fill);
}

/// A row of choices of which one is active. Returns whether the user chose another one.
pub fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    palette: &Palette,
    group: &str,
    options: &[(T, &str)],
    chosen: &mut T,
) -> bool {
    let mut changed = false;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = space::HAIR;
        ui.horizontal_wrapped(|ui| {
            for (option, label) in options {
                let selected = option == chosen;
                let response = cell(ui, palette, label, selected);
                response.widget_info(|| {
                    WidgetInfo::selected(
                        Role::RadioButton,
                        ui.is_enabled(),
                        selected,
                        format!("{group}: {label}"),
                    )
                });
                if response.clicked() && !selected {
                    *chosen = *option;
                    changed = true;
                }
            }
        });
    });
    changed
}

/// A choice that is on or off, drawn like a cell of [`segmented`].
pub fn toggle(ui: &mut Ui, palette: &Palette, name: &str, label: &str, on: &mut bool) -> bool {
    let response = cell(ui, palette, label, *on);
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, name));
    if response.clicked() {
        *on = !*on;
    }
    response.clicked()
}

fn cell(ui: &mut Ui, palette: &Palette, label: &str, selected: bool) -> Response {
    let font = if selected {
        data_strong(text::TABLE)
    } else {
        data_font(text::TABLE)
    };
    let ink = if selected {
        palette.text
    } else {
        palette.text_secondary
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, ink);
    let size = vec2(
        (galley.size().x + space::XL).max(HIT_TARGET_MIN),
        HIT_TARGET_MIN,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        fill_state(ui.painter(), rect, &response, selected, palette);
        let origin = rect.center() - galley.size() / 2.0;
        ui.painter().galley(origin, galley, ink);
        show_focus(ui, &response, palette);
    }
    response
}

/// Names a tab or list entry of which one is active. `WidgetInfo::selected` would describe a switch
/// that can be turned off, and a screen reader would announce it as one.
pub fn describe_choice(response: &Response, role: Role, selected: bool, name: &str) {
    response.widget_info(|| WidgetInfo::labeled(role, response.enabled(), name));
    let context = &response.ctx;
    context.accesskit_node_builder(response.id, |node| node.set_selected(selected));
}

/// Makes `ui` the list or row of tabs that its choices belong to.
pub fn describe_choices(ui: &Ui, role: Role, name: &str) {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(role);
        node.set_label(name);
    });
}

/// A full-width entry of a list on the left. The active one has a bar at its left edge. `role` is
/// a tab if the entry opens a page, and an option otherwise.
pub fn list_entry(
    ui: &mut Ui,
    palette: &Palette,
    role: Role,
    label: &str,
    selected: bool,
) -> Response {
    let height = ui.spacing().interact_size.y.max(HIT_TARGET_MIN) + space::XS;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    describe_choice(&response, role, selected, label);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected || response.hovered() {
            let fill = if selected {
                palette.selected
            } else {
                palette.hover
            };
            painter.rect_filled(rect, 0.0, fill);
        }
        if selected {
            let bar = Rect::from_min_size(rect.min, vec2(stroke::BAR, rect.height()));
            painter.rect_filled(bar, 0.0, palette.accent);
        }
        let font = if selected {
            ui_medium(text::BODY)
        } else {
            ui_font(text::BODY)
        };
        let width = rect.width() - space::LG - space::XS;
        let label = shortened(painter, label, font, palette.text, width);
        painter.galley(
            pos2(
                rect.left() + space::LG,
                rect.center().y - label.size().y / 2.0,
            ),
            label,
            palette.text,
        );
        show_focus(ui, &response, palette);
    }
    response
}

/// Lays out `label` on one line, ending with an ellipsis if it is wider than `width`.
#[must_use]
pub fn shortened(
    painter: &Painter,
    label: &str,
    font: FontId,
    ink: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    painter.layout_job(job)
}

/// Text at a fixed place, shortened to `width`. Returns the space it takes.
pub fn label_at(
    painter: &Painter,
    at: egui::Pos2,
    align: Align2,
    label: &str,
    font: FontId,
    ink: Color32,
    width: f32,
) -> Rect {
    let galley = shortened(painter, label, font, ink, width);
    let rect = align.anchor_size(at, galley.size());
    painter.galley(rect.min, galley, ink);
    rect
}

/// An explanation below a checkbox or radio button, in line with its label.
pub fn note_below(ui: &mut Ui, palette: &Palette, note: &str) {
    let indent = ui.spacing().icon_width + ui.spacing().icon_spacing;
    let margin = egui::Margin {
        left: indent as i8,
        ..egui::Margin::ZERO
    };
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.add(egui::Label::new(caption(note, palette)).wrap());
    });
}

/// A checkbox with an explanation below its label.
pub fn option_row(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    note: &str,
    on: &mut bool,
) -> Response {
    let response = ui
        .vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let response = ui.checkbox(on, label);
            show_focus(ui, &response, palette);
            if !note.is_empty() {
                note_below(ui, palette, note);
            }
            response
        })
        .inner;
    ui.add_space(space::MD);
    response
}

/// A label on the left with a control on the right, at the same place in every row.
pub fn field<R>(
    ui: &mut Ui,
    palette: &Palette,
    label: &str,
    content: impl FnOnce(&mut Ui) -> R,
) -> R {
    const LABEL_WIDTH: f32 = 128.0;
    let row = ui.horizontal(|ui| {
        let height = ui.spacing().interact_size.y;
        let (rect, _) = ui.allocate_exact_size(vec2(LABEL_WIDTH, height), Sense::hover());
        label_at(
            ui.painter(),
            rect.left_center(),
            Align2::LEFT_CENTER,
            label,
            ui_font(text::BODY),
            palette.text_secondary,
            LABEL_WIDTH,
        );
        ui.vertical(content).inner
    });
    ui.add_space(space::XS);
    row.inner
}

/// A drop-down list. Returns whether the user chose another entry.
pub fn choice<T: Clone + PartialEq>(
    ui: &mut Ui,
    palette: &Palette,
    name: &str,
    options: &[(T, String)],
    chosen: &mut T,
) -> bool {
    let current = options
        .iter()
        .find(|(option, _)| option == chosen)
        .map_or("", |(_, label)| label.as_str())
        .to_owned();
    let mut changed = false;
    let response = egui::ComboBox::from_id_salt(("choice", name))
        .selected_text(current.clone())
        .width(200.0_f32.min(ui.available_width()))
        .show_ui(ui, |ui| {
            for (option, label) in options {
                if ui.selectable_label(option == chosen, label).clicked() && option != chosen {
                    *chosen = option.clone();
                    changed = true;
                }
            }
        })
        .response;
    response.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, ui.is_enabled(), name);
        info.current_text_value = Some(current.clone());
        info
    });
    show_focus(ui, &response, palette);
    changed
}

/// A slider for a small number, with its value beside it as an editable field.
pub fn slider<N: egui::emath::Numeric>(
    ui: &mut Ui,
    palette: &Palette,
    name: &str,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    unit: &str,
) {
    ui.horizontal(|ui| {
        // The rail would hardly stand out from the background otherwise.
        ui.visuals_mut().widgets.inactive.bg_fill = palette.border;
        let slider = egui::Slider::new(value, range.clone()).show_value(false);
        let slider = ui.add(slider);
        show_focus(ui, &slider, palette);
        let _ = slider.accessible_name(name);
        let number = ui.add(egui::DragValue::new(value).range(range).suffix(unit));
        show_focus(ui, &number, palette);
        let _ = number.accessible_name(format!("{name}, exact"));
    });
}

/// Small explanatory text.
#[must_use]
pub fn caption(label: impl Into<String>, palette: &Palette) -> RichText {
    RichText::new(label)
        .font(ui_font(text::CAPTION))
        .color(palette.text_secondary)
}

/// A section heading.
pub fn heading(ui: &mut Ui, palette: &Palette, label: &str) {
    ui.label(
        RichText::new(label)
            .font(ui_medium(text::TITLE))
            .color(palette.text),
    );
}

/// The 3 px bar that a surface hangs from, over the full width.
pub fn bar(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), stroke::BAR), Sense::hover());
    hang_line(ui.painter(), rect.min, rect.width(), color);
}

/// A thin rule over the full width.
pub fn rule(ui: &mut Ui, palette: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(stroke::HAIRLINE, palette.border),
    );
}

/// An outlined rectangle, for areas such as the taskbar preview.
pub fn outline(painter: &Painter, rect: Rect, palette: &Palette) {
    painter.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(stroke::HAIRLINE, palette.border),
        StrokeKind::Inside,
    );
}

/// How a missing reading is presented.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Explanation {
    /// Which icon goes with it.
    pub icon: Icon,
    /// What is the case.
    pub title: String,
    /// More detail, if any.
    pub detail: Option<String>,
    /// What the user can do, if anything.
    pub recovery: Option<String>,
}

/// Explains why `subject`, such as "GPU use", has no reading.
#[must_use]
pub fn explanation(subject: &str, reason: &Unavailable) -> Explanation {
    let (icon, title) = match reason.kind {
        UnavailableKind::Pending => (Icon::Info, "Measuring".to_owned()),
        UnavailableKind::Disabled => (Icon::Pause, format!("{subject} is turned off")),
        UnavailableKind::Unsupported => (Icon::Unsupported, format!("{subject} is not available")),
        UnavailableKind::PermissionDenied => {
            (Icon::Locked, format!("No permission to read {subject}"))
        }
        UnavailableKind::Disconnected => (Icon::Unsupported, "Not connected".to_owned()),
        UnavailableKind::Stale => (Icon::Warning, "No recent measurement".to_owned()),
        UnavailableKind::Error => (Icon::Warning, format!("Could not read {subject}")),
    };
    let own = |text: &std::borrow::Cow<'static, str>| {
        (!text.eq_ignore_ascii_case(&title)).then(|| text.to_string())
    };
    Explanation {
        icon,
        detail: reason.detail.as_ref().and_then(own),
        recovery: reason.recovery.as_ref().and_then(own),
        title,
    }
}

/// Shows an [`Explanation`].
pub fn explain(ui: &mut Ui, palette: &Palette, explanation: &Explanation) {
    let ink = match explanation.icon {
        Icon::Warning => palette.warning,
        Icon::Info | Icon::History => palette.info,
        _ => palette.text_secondary,
    };
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(
            Vec2::splat(icon_size::REGULAR + space::HAIR),
            Sense::hover(),
        );
        icon(
            ui.painter(),
            explanation.icon,
            rect.min + vec2(0.0, space::HAIR),
            icon_size::REGULAR,
            ink,
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = space::HAIR;
            ui.label(RichText::new(&explanation.title).font(ui_medium(text::BODY)));
            for line in [&explanation.detail, &explanation.recovery]
                .into_iter()
                .flatten()
            {
                ui.add(egui::Label::new(RichText::new(line).color(palette.text_secondary)).wrap());
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explanation_does_not_say_the_same_thing_twice() {
        let stale = Unavailable::new(UnavailableKind::Stale).with_detail("No recent measurement");
        let explanation = explanation("Disk activity", &stale);
        assert_eq!(explanation.title, "No recent measurement");
        assert_eq!(explanation.detail, None);
    }
}
