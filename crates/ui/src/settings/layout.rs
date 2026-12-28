//! The editor for the taskbar strip and the floating widget.
//!
//! Every change goes to a draft and shows in the preview. The real strip changes only when the
//! user applies the draft.

use egui::{
    Align2, CursorIcon, DragAndDrop, EventFilter, Frame, Key, Margin, Panel, Rect, RichText, Role,
    ScrollArea, Sense, Stroke, Ui, pos2, vec2,
};
use slothbar_core::Topic;
use slothbar_core::layout::{
    Arrangement, Floating, FontFace, FontWeight, GraphStyle, Layout, Metric, MetricItem, Placement,
    Rgb,
};
use slothbar_core::sampling::SamplingMode;
use slothbar_core::settings::Settings;
use slothbar_theme::tokens::{space, stroke, text};
use slothbar_theme::{Icon, Palette, data_font, focus_ring, icon, ui_font, ui_medium};
use slothbar_widgets::compact::{BarSide, Detail, StripStyle, StripView};
use slothbar_widgets::presets::Preset;

use crate::cells;
use crate::controls::{
    button, caption, choice, color, describe_choice, describe_choices, field, heading, label_at,
    link, list_entry, metric_color, metric_icon, option_row, primary_button, rule, segmented,
    show_focus, slider, toggle,
};
use crate::table::row_height;
use crate::{Action, View, value};

/// Below this width the editor is one scrolling column.
const WIDE: f32 = 640.0;
/// Height of the taskbar in the preview.
const BAR: f32 = 48.0;

const ARRANGEMENTS: [(Arrangement, &str); 3] = [
    (Arrangement::Horizontal, "Two lines"),
    (Arrangement::Compact, "One line"),
    (Arrangement::Vertical, "Stacked"),
];

/// What the form on the right is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Subject {
    Strip,
    Floating,
    Metric(Metric),
}

/// The draft and what is selected in it.
#[derive(Debug)]
pub struct Editor {
    draft: Option<Layout>,
    /// The preset that was chosen last, which "Reset" goes back to.
    preset: Preset,
    subject: Subject,
    /// Text of the color field while it is being typed.
    typed: Option<(Metric, String)>,
    /// The drawings in the preview, one for each place in use.
    views: Vec<(Placement, StripView)>,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            draft: None,
            preset: Preset::Balanced,
            subject: Subject::Metric(Metric::Cpu),
            typed: None,
            views: Vec::new(),
        }
    }
}

impl Editor {
    /// Whether there are changes that were not applied.
    #[must_use]
    pub fn is_changed(&self, settings: &Settings) -> bool {
        self.draft
            .as_ref()
            .is_some_and(|draft| *draft != saved(settings))
    }

    /// Topics that the preview shows.
    #[must_use]
    pub fn topics(&self, settings: &Settings) -> Vec<Topic> {
        self.draft
            .as_ref()
            .unwrap_or(&settings.layout)
            .items
            .iter()
            .filter(|item| item.placement != Placement::Hidden)
            .filter_map(|item| value::topic(item.metric))
            .collect()
    }

    /// The settings with `draft` applied.
    ///
    /// A preset that needs a sampling mode sets it. Leaving such a preset goes back to the
    /// default mode, but only if the mode is still the one that the preset had set.
    fn applied(settings: &Settings, draft: Layout) -> Settings {
        let before = Preset::of(&settings.layout).and_then(Preset::sampling);
        let after = Preset::of(&draft).and_then(Preset::sampling);
        let mut changed = settings.clone();
        changed.layout = draft;
        if let Some(mode) = after {
            changed.sampling.mode = mode;
        } else if before == Some(settings.sampling.mode) {
            changed.sampling.mode = SamplingMode::default();
        }
        changed
    }
}

fn saved(settings: &Settings) -> Layout {
    let mut layout = settings.layout.clone();
    layout.normalize();
    layout
}

/// Moves `metric` to `index` in the list as it was before the move.
fn reorder(layout: &mut Layout, metric: Metric, index: usize) {
    let Some(from) = layout.items.iter().position(|item| item.metric == metric) else {
        return;
    };
    let item = layout.items.remove(from);
    let to = if index > from { index - 1 } else { index };
    layout.items.insert(to.min(layout.items.len()), item);
}

/// The name of a position.
#[must_use]
pub const fn placement_name(placement: Placement) -> &'static str {
    match placement {
        Placement::FarLeft => "Far left",
        Placement::LeftOfApps => "Left of application icons",
        Placement::RightOfApps => "Right of application icons",
        Placement::NearNotifications => "Near notification area",
        Placement::Floating => "Floating on the desktop",
        Placement::SecondaryMonitor => "On a second monitor",
        Placement::Hidden => "Hidden",
    }
}

/// Draws the editor.
pub fn show(ui: &mut Ui, view: &View<'_>, editor: &mut Editor) -> Vec<Action> {
    let mut actions = Vec::new();
    let palette = view.palette;
    let original = saved(view.settings);
    let mut draft = editor.draft.clone().unwrap_or_else(|| original.clone());

    if draft.floating.position.is_some() {
        // The widget may have been moved while the draft was open.
        draft.floating.position = original.floating.position;
    }

    let band = |fill, vertical| {
        Frame::new()
            .fill(fill)
            .inner_margin(Margin::symmetric(space::LG as i8, vertical))
    };
    Panel::top("layout preview")
        .resizable(false)
        .frame(band(palette.sunken, space::MD as i8))
        .show(ui, |ui| preview(ui, view, editor, &draft));
    Panel::bottom("layout actions")
        .resizable(false)
        .frame(band(palette.window, space::MD as i8))
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let (apply, cancel) = ui
                    .add_enabled_ui(draft != original, |ui| {
                        let apply = primary_button(ui, palette, "Apply layout").clicked();
                        (apply, button(ui, palette, "Cancel").clicked())
                    })
                    .inner;
                if apply {
                    let settings = Editor::applied(view.settings, draft.clone());
                    actions.push(Action::Change(Box::new(settings)));
                }
                if cancel {
                    draft = original.clone();
                    editor.typed = None;
                }
                let reset = format!("Reset to {}", editor.preset.name());
                if link(ui, palette, &reset).clicked() {
                    draft = editor.preset.layout_on(&draft);
                    editor.typed = None;
                }
            });
        });

    if ui.available_width() < WIDE {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            presets(ui, view, editor, &mut draft);
            items(ui, view, editor, &mut draft);
            form(ui, view, editor, &mut draft);
        });
    } else {
        Panel::left("layout presets")
            .exact_size(150.0)
            .resizable(false)
            .frame(Frame::new().fill(palette.window))
            .show(ui, |ui| presets(ui, view, editor, &mut draft));
        Panel::right("layout form")
            .default_size((ui.available_width() * 0.54).clamp(300.0, 420.0))
            .size_range(280.0..=460.0)
            .frame(Frame::new().fill(palette.window))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| form(ui, view, editor, &mut draft));
            });
        egui::CentralPanel::no_frame()
            .frame(Frame::new().fill(palette.panel))
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| items(ui, view, editor, &mut draft));
            });
    }

    draft.normalize();
    // Without a draft the editor follows the settings, for example when a profile is applied.
    editor.draft = (draft != original).then_some(draft);
    actions
}

/// A drawing of the taskbar with the draft on it, using live readings.
fn preview(ui: &mut Ui, view: &View<'_>, editor: &mut Editor, draft: &Layout) {
    let palette = view.palette;
    let note = if editor.is_changed(view.settings) {
        "Preview. Nothing has changed on your desktop yet."
    } else {
        "Preview with live readings. This is the layout in use."
    };
    ui.label(caption(note, palette));
    let mut settings = view.settings.clone();
    settings.layout = draft.clone();
    let view = &View {
        settings: &settings,
        ..*view
    };
    let mut shown = draft.clone();
    // Stacked metrics are drawn side by side, so that the preview stays low.
    if shown.floating.arrangement == Arrangement::Vertical {
        shown.floating.arrangement = Arrangement::Compact;
    }
    let (cells, groups) = cells::content(view, &shown);
    let selected = match editor.subject {
        Subject::Metric(metric) => Some(metric),
        _ => None,
    };
    let scale = ui.pixels_per_point();
    let thickness = (BAR * scale).round() as i32;
    let on_taskbar = StripStyle::new(&shown, *palette, scale, thickness, BarSide::Top);
    let on_desktop = StripStyle::floating(&shown, *palette, scale);
    let mut picked = None;
    let views = &mut editor.views;
    let mut group = |ui: &mut Ui, placement: Placement| {
        let Some(group) = groups.iter().find(|group| group.placement == placement) else {
            return;
        };
        let style = if placement == Placement::Floating {
            &on_desktop
        } else {
            &on_taskbar
        };
        let index = views.iter().position(|(known, _)| *known == placement);
        let index = index.unwrap_or_else(|| {
            views.push((placement, StripView::default()));
            views.len() - 1
        });
        let cells = &cells[group.cells.clone()];
        let clicked = ui.push_id(placement_name(placement), |ui| {
            views[index]
                .1
                .show(ui, cells, Detail::Graphs, style, selected)
        });
        picked = picked.or(clicked.inner);
    };

    let bar = Frame::new()
        .fill(palette.window)
        .stroke(Stroke::new(stroke::HAIRLINE, palette.border));
    if view.host.taskbar_place().is_some() {
        ScrollArea::horizontal().id_salt("taskbar").show(ui, |ui| {
            bar.show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.set_height(BAR);
                    ui.spacing_mut().item_spacing.x = space::MD;
                    ui.add_space(space::SM);
                    group(ui, Placement::FarLeft);
                    group(ui, Placement::LeftOfApps);
                    application_icons(ui, palette);
                    group(ui, Placement::RightOfApps);
                    group(ui, Placement::NearNotifications);
                    let clock =
                        value::time_of_day(view.now.unix_millis, &view.host.time_zone, false);
                    let clock = RichText::new(clock).font(data_font(text::TABLE));
                    ui.add_sized([36.0, BAR], egui::Label::new(clock));
                    ui.add_space(space::SM);
                });
            });
        });
    }
    for (placement, name) in [
        (Placement::Floating, "Floating widget"),
        (Placement::SecondaryMonitor, "Second monitor"),
    ] {
        let floating = placement == Placement::Floating;
        let is_used = groups.iter().any(|group| group.placement == placement);
        if !is_used || (floating && !draft.floating.visible) {
            continue;
        }
        ScrollArea::horizontal().id_salt(name).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(caption(name, palette));
                if floating {
                    group(ui, placement);
                } else {
                    bar.show(ui, |ui| group(ui, placement));
                }
            });
        });
    }
    if let Some(metric) = picked {
        editor.subject = Subject::Metric(metric);
    }
}

/// Stand-ins for the application icons, which the strip never covers.
fn application_icons(ui: &mut Ui, palette: &Palette) {
    const COUNT: u8 = 5;
    let size = vec2(f32::from(COUNT) * 36.0, BAR);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    for index in 0..COUNT {
        let center = pos2(
            rect.left() + 36.0 * f32::from(index) + 18.0,
            rect.center().y,
        );
        let tile = Rect::from_center_size(center, vec2(24.0, 24.0));
        ui.painter().rect_filled(tile, 4.0, palette.border);
    }
}

fn presets(ui: &mut Ui, view: &View<'_>, editor: &mut Editor, draft: &mut Layout) {
    let current = Preset::of(draft);
    editor.preset = current.unwrap_or(editor.preset);
    describe_choices(ui, Role::ListBox, "Presets");
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(space::MD);
    indented(ui, |ui| {
        ui.label(caption("Preset", view.palette));
    });
    for preset in Preset::ALL {
        if list_entry(
            ui,
            view.palette,
            Role::ListBoxOption,
            preset.name(),
            current == Some(preset),
        )
        .clicked()
        {
            *draft = preset.layout_on(draft);
            editor.preset = preset;
            editor.typed = None;
        }
    }
    // Any change makes a layout custom, so choosing the entry itself does nothing.
    let _ = list_entry(
        ui,
        view.palette,
        Role::ListBoxOption,
        "Custom",
        current.is_none(),
    );
    if current.is_some_and(|preset| preset.sampling().is_some()) {
        indented(ui, |ui| {
            let note = "Also measures less often, for a longer battery life.";
            ui.add(egui::Label::new(caption(note, view.palette)).wrap());
        });
    }
}

fn indented(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin::symmetric(space::LG as i8, space::XS as i8))
        .show(ui, content);
}

/// The list of metrics. Rows can be dragged, or moved with Alt and an arrow key.
fn items(ui: &mut Ui, view: &View<'_>, editor: &mut Editor, draft: &mut Layout) {
    let palette = view.palette;
    describe_choices(ui, Role::ListBox, "What to change");
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(space::MD);
    for (subject, name) in [
        (Subject::Strip, "Whole strip"),
        (Subject::Floating, "Floating widget"),
    ] {
        if list_entry(
            ui,
            palette,
            Role::ListBoxOption,
            name,
            editor.subject == subject,
        )
        .clicked()
        {
            editor.subject = subject;
        }
    }
    ui.add_space(space::SM);
    indented(ui, |ui| {
        let hint = "Drag to reorder, or press Alt with an arrow key.";
        ui.add(egui::Label::new(caption(hint, palette)).wrap());
    });

    let mut rows = Vec::with_capacity(draft.items.len());
    let mut moved: Option<(Metric, usize)> = None;
    for (index, item) in draft.items.iter().enumerate() {
        let selected = editor.subject == Subject::Metric(item.metric);
        let response = ui
            .push_id(item.metric, |ui| item_row(ui, view, item, selected))
            .inner;
        if response.clicked() || response.drag_started() {
            editor.subject = Subject::Metric(item.metric);
            response.request_focus();
        }
        response.dnd_set_drag_payload(item.metric);
        if response.has_focus() {
            let alt = ui.input(|input| input.modifiers.alt);
            ui.memory_mut(|memory| {
                let filter = EventFilter {
                    vertical_arrows: alt,
                    ..EventFilter::default()
                };
                memory.set_focus_lock_filter(response.id, filter);
            });
            let pressed = |key| ui.input_mut(|input| input.consume_key(egui::Modifiers::ALT, key));
            if pressed(Key::ArrowUp) && index > 0 {
                moved = Some((item.metric, index - 1));
            }
            if pressed(Key::ArrowDown) && index + 1 < draft.items.len() {
                moved = Some((item.metric, index + 2));
            }
        }
        rows.push(response.rect);
    }

    if let Some(metric) = DragAndDrop::payload::<Metric>(ui.ctx()) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let pointer = ui.input(|input| input.pointer.interact_pos());
        if let (Some(pointer), Some(last)) = (pointer, rows.last()) {
            let index = cells::insertion(&rows, pointer);
            let y = rows.get(index).map_or(last.bottom(), Rect::top);
            let line = Stroke::new(stroke::FOCUS, palette.accent);
            ui.painter().hline(last.x_range(), y, line);
            if ui.input(|input| input.pointer.any_released()) {
                moved = Some((*metric, index));
                DragAndDrop::clear_payload(ui.ctx());
            }
        }
    }
    if let Some((metric, index)) = moved {
        reorder(draft, metric, index);
    }
}

fn item_row(ui: &mut Ui, view: &View<'_>, item: &MetricItem, selected: bool) -> egui::Response {
    let palette = view.palette;
    let size = vec2(ui.available_width(), row_height(ui) + space::SM);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let name = value::name(item.metric);
    let place = placement_name(item.placement);
    let label = format!("{name}, {place}. Alt with an arrow key moves it");
    describe_choice(&response, Role::ListBoxOption, selected, &label);
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 0.0, palette.selected);
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, palette.hover);
    }
    let (left, y) = (rect.left() + space::LG, rect.center().y);
    let handle = pos2(left, y - 7.0);
    icon(painter, Icon::Drag, handle, 14.0, palette.text_tertiary);
    let own = item
        .color
        .map_or_else(|| metric_color(item.metric, palette), color);
    let symbol = pos2(left + 22.0, y - 7.0);
    icon(painter, metric_icon(item.metric), symbol, 14.0, own);
    let ink = if item.placement == Placement::Hidden {
        palette.text_secondary
    } else {
        palette.text
    };
    let named = painter.text(
        pos2(left + 44.0, y),
        Align2::LEFT_CENTER,
        name,
        ui_font(text::BODY),
        ink,
    );
    let right = rect.right() - space::LG;
    label_at(
        painter,
        pos2(right, y),
        Align2::RIGHT_CENTER,
        place,
        ui_font(text::CAPTION),
        palette.text_secondary,
        right - named.right() - space::MD,
    );
    let line = Stroke::new(stroke::HAIRLINE, palette.border);
    painter.hline(rect.x_range(), rect.bottom(), line);
    if response.has_focus() {
        focus_ring(painter, rect.shrink(2.0), palette);
    }
    response.on_hover_cursor(CursorIcon::Grab)
}

fn form(ui: &mut Ui, view: &View<'_>, editor: &mut Editor, draft: &mut Layout) {
    Frame::new()
        .inner_margin(Margin::same(space::LG as i8))
        .show(ui, |ui| match editor.subject {
            Subject::Strip => strip_form(ui, view, draft),
            Subject::Floating => floating_form(ui, view, &mut draft.floating),
            Subject::Metric(metric) => {
                if let Some(item) = draft.items.iter_mut().find(|item| item.metric == metric) {
                    metric_form(ui, view, &mut editor.typed, item);
                }
            }
        });
}

fn strip_form(ui: &mut Ui, view: &View<'_>, draft: &mut Layout) {
    let palette = view.palette;
    heading(ui, palette, "Whole strip");
    ui.add_space(space::SM);
    field(ui, palette, "Arrangement", |ui| {
        let chosen = &mut draft.arrangement;
        segmented(ui, palette, "Arrangement", &ARRANGEMENTS, chosen);
    });
    field(ui, palette, "Spacing", |ui| {
        slider(
            ui,
            palette,
            "Spacing",
            &mut draft.spacing,
            0..=Layout::MAX_SPACING,
            " px",
        );
    });
    field(ui, palette, "Background", |ui| {
        slider(
            ui,
            palette,
            "Background",
            &mut draft.background_opacity,
            0..=100,
            "%",
        );
    });
    let monitors = &view.host.secondary_monitors;
    if !monitors.is_empty() {
        field(ui, palette, "Second monitor", |ui| {
            let mut options = vec![(None, "First one available".to_owned())];
            options.extend(
                monitors
                    .iter()
                    .map(|(id, name)| (Some(id.clone()), name.clone())),
            );
            let chosen = &mut draft.secondary_monitor;
            choice(ui, palette, "Second monitor", &options, chosen);
        });
    }
}

fn floating_form(ui: &mut Ui, view: &View<'_>, floating: &mut Floating) {
    let palette = view.palette;
    heading(ui, palette, "Floating widget");
    ui.add_space(space::SM);
    if let Some(problem) = view.host.placement_problem(Placement::Floating) {
        ui.add(egui::Label::new(caption(problem, palette)).wrap());
        return;
    }
    option_row(
        ui,
        palette,
        "Show the widget",
        "Holds the metrics that you place on the desktop, and those that the taskbar has no place for on this system.",
        &mut floating.visible,
    );
    option_row(
        ui,
        palette,
        "Keep it above other windows",
        "",
        &mut floating.always_on_top,
    );
    field(ui, palette, "Arrangement", |ui| {
        let chosen = &mut floating.arrangement;
        segmented(ui, palette, "Widget arrangement", &ARRANGEMENTS, chosen);
    });
    field(ui, palette, "Opacity", |ui| {
        slider(
            ui,
            palette,
            "Opacity",
            &mut floating.opacity,
            Floating::OPACITY,
            "%",
        );
    });
    if floating.position.is_some() {
        field(ui, palette, "Place", |ui| {
            if button(ui, palette, "Move back to the corner").clicked() {
                floating.position = None;
            }
        });
    }
}

fn metric_form(
    ui: &mut Ui,
    view: &View<'_>,
    typed: &mut Option<(Metric, String)>,
    item: &mut MetricItem,
) {
    let palette = view.palette;
    let metric = item.metric;
    heading(ui, palette, value::name(metric));
    if !view.measures(metric) {
        ui.label(caption("Not measured in this version.", palette));
    }
    ui.add_space(space::SM);
    field(ui, palette, "Position", |ui| {
        let options: Vec<(Placement, String)> = Placement::ALL
            .into_iter()
            .filter(|place| {
                *place == item.placement || view.host.placement_problem(*place).is_none()
            })
            .map(|place| (place, placement_name(place).to_owned()))
            .collect();
        choice(ui, palette, "Position", &options, &mut item.placement);
    });
    if view.host.placement_problem(item.placement).is_some() {
        let instead = placement_name(view.host.effective(item.placement));
        let note = format!("Not available here. Used instead: {instead}.");
        ui.add(egui::Label::new(caption(note, palette)).wrap());
        ui.add_space(space::SM);
    }
    if item.placement != Placement::Hidden {
        appearance(ui, view, typed, item);
    }
    unavailable(ui, view);
}

fn appearance(
    ui: &mut Ui,
    view: &View<'_>,
    typed: &mut Option<(Metric, String)>,
    item: &mut MetricItem,
) {
    let palette = view.palette;
    let metric = item.metric;
    field(ui, palette, "Show", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = space::XS;
            toggle(ui, palette, "Show label", "Label", &mut item.label);
            toggle(ui, palette, "Show value", "Value", &mut item.value);
            toggle(ui, palette, "Show icon", "Icon", &mut item.icon);
            if !matches!(metric, Metric::Clock | Metric::Quota) {
                toggle(ui, palette, "Show graph", "Graph", &mut item.graph);
            }
        });
    });
    // A cell with nothing in it could be neither seen nor clicked.
    item.value |= !(item.label || item.icon || item.graph);
    if item.graph {
        field(ui, palette, "Graph style", |ui| {
            let styles = [
                (GraphStyle::Area, "Filled"),
                (GraphStyle::Line, "Line"),
                (GraphStyle::Bars, "Bars"),
            ];
            segmented(ui, palette, "Graph style", &styles, &mut item.graph_style);
        });
        field(ui, palette, "Graph width", |ui| {
            let range = MetricItem::GRAPH_WIDTH;
            slider(
                ui,
                palette,
                "Graph width",
                &mut item.graph_width,
                range,
                " px",
            );
        });
    }
    if item.value && metric != Metric::Clock {
        field(ui, palette, "Decimal places", |ui| {
            let places = [
                (None, "Auto"),
                (Some(0), "0"),
                (Some(1), "1"),
                (Some(2), "2"),
            ];
            segmented(ui, palette, "Decimal places", &places, &mut item.decimals);
        });
    }
    color_field(ui, view, typed, item);
    if item.value {
        field(ui, palette, "Typeface", |ui| {
            let faces = [
                (FontFace::Condensed, "Condensed"),
                (FontFace::Sans, "Regular width"),
            ];
            segmented(ui, palette, "Typeface", &faces, &mut item.font);
        });
        field(ui, palette, "Weight", |ui| {
            let weights = [
                (FontWeight::Regular, "Regular"),
                (FontWeight::Strong, "Strong"),
            ];
            segmented(ui, palette, "Weight", &weights, &mut item.font_weight);
        });
        field(ui, palette, "Text size", |ui| {
            let range = MetricItem::FONT_SIZE;
            slider(ui, palette, "Text size", &mut item.font_size, range, " px");
        });
    }
    field(ui, palette, "Update shown", |ui| {
        let options = [
            (None, "With every measurement".to_owned()),
            (Some(2_000), "At most every 2 s".to_owned()),
            (Some(5_000), "At most every 5 s".to_owned()),
            (Some(10_000), "At most every 10 s".to_owned()),
            (Some(30_000), "At most every 30 s".to_owned()),
        ];
        let chosen = &mut item.refresh_millis;
        choice(ui, palette, "Update shown", &options, chosen);
    });
}

fn color_field(
    ui: &mut Ui,
    view: &View<'_>,
    typed: &mut Option<(Metric, String)>,
    item: &mut MetricItem,
) {
    let palette = view.palette;
    if typed
        .as_ref()
        .is_some_and(|(metric, _)| *metric != item.metric)
    {
        *typed = None;
    }
    let shown = item
        .color
        .map_or_else(|| metric_color(item.metric, palette), color);
    field(ui, palette, "Color", |ui| {
        ui.horizontal(|ui| {
            let mut picked = [shown.r(), shown.g(), shown.b()];
            let mut code = typed
                .as_ref()
                .map_or_else(|| Rgb(picked).to_string(), |(_, text)| text.clone());
            let swatch = ui.color_edit_button_srgb(&mut picked);
            show_focus(ui, &swatch, palette);
            let swatch = swatch.accessible_name("Pick a color");
            if swatch.changed() {
                item.color = Some(Rgb(picked));
                *typed = None;
            }
            let edit = ui.add(
                egui::TextEdit::singleline(&mut code)
                    .desired_width(72.0)
                    .font(data_font(text::TABLE)),
            );
            show_focus(ui, &edit, palette);
            let edit = edit.accessible_name("Color code");
            if edit.changed() {
                if let Ok(color) = code.parse() {
                    item.color = Some(color);
                }
                *typed = Some((item.metric, code));
            } else if edit.lost_focus() {
                *typed = None;
            }
            if item.color.is_some() && link(ui, palette, "Default").clicked() {
                item.color = None;
                *typed = None;
            }
        });
    });
    if item.color.is_some() && contrast(shown, palette.panel) < 3.0 {
        let note = "This color is hard to see on the current background.";
        ui.label(caption(note, palette).color(palette.warning));
        ui.add_space(space::SM);
    }
}

/// Contrast ratio of two colors, as WCAG defines it.
fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
    let luminance = |color: egui::Color32| {
        let color = egui::Rgba::from(color);
        0.2126 * color.r() + 0.7152 * color.g() + 0.0722 * color.b()
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Why some positions are missing from the list.
fn unavailable(ui: &mut Ui, view: &View<'_>) {
    if view.host.unavailable_placements.is_empty() {
        return;
    }
    ui.add_space(space::SM);
    rule(ui, view.palette);
    ui.add_space(space::SM);
    ui.label(RichText::new("Positions not available here").font(ui_medium(text::CAPTION)));
    let mut reasons: Vec<(&str, Vec<&str>)> = Vec::new();
    for (placement, reason) in &view.host.unavailable_placements {
        let name = placement_name(*placement);
        match reasons.iter_mut().find(|(known, _)| known == reason) {
            Some((_, names)) => names.push(name),
            None => reasons.push((reason, vec![name])),
        }
    }
    for (reason, names) in reasons {
        let line = format!("{}: {reason}", names.join(", "));
        ui.add(egui::Label::new(caption(line, view.palette)).wrap());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(layout: &Layout) -> Vec<Metric> {
        layout.items.iter().map(|item| item.metric).collect()
    }

    #[test]
    fn an_item_lands_where_it_was_dropped() {
        let mut layout = Preset::Balanced.layout();
        let start = order(&layout);
        reorder(&mut layout, start[0], 3);
        assert_eq!(order(&layout)[..3], [start[1], start[2], start[0]]);
        reorder(&mut layout, start[0], 0);
        assert_eq!(order(&layout), start);
        // Dropping an item next to itself changes nothing.
        reorder(&mut layout, start[2], 2);
        reorder(&mut layout, start[2], 3);
        assert_eq!(order(&layout), start);
        reorder(&mut layout, start[0], usize::MAX);
        assert_eq!(order(&layout).last(), Some(&start[0]));
    }

    #[test]
    fn battery_saver_brings_its_sampling_and_takes_it_away_again() {
        let settings = Settings::default();
        let saver = Editor::applied(&settings, Preset::BatterySaver.layout());
        assert_eq!(saver.sampling.mode, SamplingMode::MaximumEfficiency);
        let mut gaming = Editor::applied(&saver, Preset::Gaming.layout());
        assert_eq!(gaming.sampling.mode, SamplingMode::Balanced);

        // A mode that the user chose stays.
        gaming.sampling.mode = SamplingMode::RealTime;
        let minimal = Editor::applied(&gaming, Preset::Minimal.layout());
        assert_eq!(minimal.sampling.mode, SamplingMode::RealTime);
    }

    #[test]
    fn contrast_follows_the_standard() {
        let ratio = contrast(egui::Color32::BLACK, egui::Color32::WHITE);
        assert!((ratio - 21.0).abs() < 0.01);
    }
}
