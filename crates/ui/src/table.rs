//! Dense tables with fixed columns.

use egui::{Align2, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use slothbar_theme::tokens::{HIT_TARGET_MIN, radius, space, stroke, text};
use slothbar_theme::{Icon, Palette, data_font, data_strong, focus_ring, icon};

use crate::controls::label_at;

/// One column.
#[derive(Clone, Copy, Debug)]
pub struct Column {
    /// The heading.
    pub title: &'static str,
    /// Width in logical pixels. The first column takes the space that is left.
    pub width: f32,
}

/// Creates a column.
#[must_use]
pub const fn column(title: &'static str, width: f32) -> Column {
    Column { title, width }
}

/// The edges of each column. Columns that do not fit are dropped from the right, so that names
/// stay readable in a narrow window.
fn edges(columns: &[Column], rect: Rect) -> Vec<(f32, f32)> {
    const FIRST_MIN: f32 = 96.0;
    let inner = rect.shrink2(vec2(space::LG, 0.0));
    let mut shown = columns.len();
    let width = |shown: usize| -> f32 { columns[1..shown].iter().map(|column| column.width).sum() };
    while shown > 1 && inner.width() - width(shown) < FIRST_MIN.max(columns[0].width) {
        shown -= 1;
    }
    let mut left = inner.right() - width(shown);
    let mut edges = vec![(inner.left(), left)];
    for column in &columns[1..shown] {
        edges.push((left, left + column.width));
        left += column.width;
    }
    edges
}

/// Draws a table inside padded content so that its text lines up with the headings around it.
pub fn flush<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(-(space::LG as i8), 0))
        .show(ui, content)
        .inner
}

/// Draws the headings. `sorted` is the column that decides the order and whether it descends.
/// Returns the column that the user clicked, if sorting is possible.
pub fn header(
    ui: &mut Ui,
    palette: &Palette,
    columns: &[Column],
    sorted: Option<(usize, bool)>,
) -> Option<usize> {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), HIT_TARGET_MIN), Sense::hover());
    let mut clicked = None;
    for (index, (left, right)) in edges(columns, rect).into_iter().enumerate() {
        let title = columns[index].title;
        let active = sorted.filter(|(column, _)| *column == index);
        let descending = active.is_some_and(|(_, descending)| descending);
        if sorted.is_some() {
            let hit = Rect::from_x_y_ranges(left..=right, rect.y_range());
            let response = ui.interact(hit, ui.scope_id().with(("column", title)), Sense::click());
            response.widget_info(|| {
                let order = match (active.is_some(), descending) {
                    (false, _) => "",
                    (true, true) => ", largest first",
                    (true, false) => ", smallest first",
                };
                WidgetInfo::labeled(Role::Button, true, format!("Sort by {title}{order}"))
            });
            if response.hovered() {
                ui.painter()
                    .rect_filled(hit, radius::CONTROL, palette.hover);
            }
            if response.has_focus() {
                focus_ring(ui.painter(), hit, palette);
            }
            if response.clicked() {
                clicked = Some(index);
            }
        }
        let (font, ink) = if active.is_some() {
            (data_strong(text::TABLE), palette.text)
        } else {
            (data_font(text::TABLE), palette.text_secondary)
        };
        let (at, align) = place(index, left, right, rect.center().y);
        let label = label_at(ui.painter(), at, align, title, font, ink, right - left);
        if active.is_some() {
            let x = if index == 0 {
                label.right() + 3.0
            } else {
                label.left() - 14.0
            };
            let origin = pos2(x, rect.center().y - 5.5);
            if descending {
                icon(ui.painter(), Icon::ChevronDown, origin, 11.0, palette.text);
            } else {
                chevron_up(ui, origin, palette);
            }
        }
    }
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(stroke::HAIRLINE, palette.border),
    );
    clicked
}

fn chevron_up(ui: &Ui, origin: egui::Pos2, palette: &Palette) {
    let at = |x: f32, y: f32| origin + vec2(x, y) * 11.0 / 16.0;
    ui.painter().line(
        vec![at(4.0, 10.0), at(8.0, 6.0), at(12.0, 10.0)],
        Stroke::new(stroke::HAIRLINE, palette.text),
    );
}

fn place(index: usize, left: f32, right: f32, y: f32) -> (egui::Pos2, Align2) {
    if index == 0 {
        (pos2(left, y), Align2::LEFT_CENTER)
    } else {
        (pos2(right, y), Align2::RIGHT_CENTER)
    }
}

/// How a row looks.
#[derive(Clone, Copy, Debug, Default)]
pub struct RowStyle {
    /// Whether it is the chosen row.
    pub selected: bool,
    /// The column drawn in the heavier weight.
    pub strong: Option<usize>,
    /// Whether the row can be clicked and focused.
    pub clickable: bool,
    /// Whether the row is less important than the others.
    pub quiet: bool,
}

/// Draws one row. An empty cell is a missing value and is announced as "not reported".
pub fn row(
    ui: &mut Ui,
    palette: &Palette,
    columns: &[Column],
    cells: &[String],
    style: RowStyle,
) -> Response {
    let height = row_height(ui);
    let sense = if style.clickable {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), sense);
    let describe = || {
        let cells = columns.iter().zip(cells).enumerate();
        let parts: Vec<String> = cells
            .map(|(index, (column, cell))| match (index, cell.as_str()) {
                (0, name) => name.to_owned(),
                (_, "") => format!("{} not reported", column.title),
                (_, value) => format!("{} {value}", column.title),
            })
            .collect();
        parts.join(", ")
    };
    response.widget_info(|| {
        if style.clickable {
            WidgetInfo::selected(Role::Row, true, style.selected, describe())
        } else {
            WidgetInfo::labeled(Role::Label, true, describe())
        }
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    if style.selected || (style.clickable && response.hovered()) {
        let fill = if style.selected {
            palette.selected
        } else {
            palette.hover
        };
        painter.rect_filled(rect, 0.0, fill);
    }
    let ink = if style.quiet {
        palette.text_secondary
    } else {
        palette.text
    };
    let edges = edges(columns, rect);
    for (index, ((left, right), cell)) in edges.iter().zip(cells).enumerate() {
        let font = if style.strong == Some(index) {
            data_strong(text::TABLE)
        } else {
            data_font(text::TABLE)
        };
        let (at, align) = place(index, *left, *right, rect.center().y);
        let width = right - left - space::SM;
        label_at(painter, at, align, cell, font, ink, width);
    }
    painter.hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(stroke::HAIRLINE, palette.grid),
    );
    if response.has_focus() {
        focus_ring(painter, rect.shrink(2.0), palette);
    }
    let missing = response.hover_pos().is_some_and(|pointer| {
        edges
            .iter()
            .zip(cells)
            .any(|((left, right), cell)| cell.is_empty() && (*left..*right).contains(&pointer.x))
    });
    if missing {
        response.on_hover_text_at_pointer("Not reported")
    } else {
        response
    }
}

/// The height of a row at the current density.
#[must_use]
pub fn row_height(ui: &Ui) -> f32 {
    ui.spacing().interact_size.y
}
