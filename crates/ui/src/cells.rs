//! Compact metric cells, as they appear on the strip, in its preview and in the floating widget.

use std::time::{Duration, Instant};

use egui::{Align2, FontId, Pos2, Rect, Response, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use slothbar_core::layout::{Arrangement, FontFace, FontWeight, Metric, MetricItem};
use slothbar_core::units::RateUnit;
use slothbar_core::{Reading, Unavailable, UnavailableKind};
use slothbar_theme::tokens::{HIT_TARGET_MIN, space, stroke, text};
use slothbar_theme::{data_font, data_strong, focus_ring, hang_line, icon, ui_font, ui_medium};
use slothbar_widgets::{label, missing_text};

use crate::View;
use crate::controls::{color, metric_color, metric_icon};
use crate::timeline::{self, Range, Window};
use crate::value::{self, Figure};

/// Height of a cell with the label above the value.
pub const TALL: f32 = 48.0;
/// Height of a cell on one line. Two of them stack to a tall one.
pub const LINE: f32 = HIT_TARGET_MIN;
const ICON: f32 = 14.0;

/// How a group of cells is drawn.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    /// The direction in which cells are placed.
    pub arrangement: Arrangement,
    /// Space between two cells.
    pub spacing: f32,
    /// A cell to emphasize, such as the one being edited.
    pub highlighted: Option<Metric>,
}

/// The font chosen for a value.
#[must_use]
pub fn value_font(item: &MetricItem) -> FontId {
    let size = f32::from(item.font_size);
    match (item.font, item.font_weight) {
        (FontFace::Condensed, FontWeight::Regular) => data_font(size),
        (FontFace::Condensed, FontWeight::Strong) => data_strong(size),
        (FontFace::Sans, FontWeight::Regular) => ui_font(size),
        (FontFace::Sans, FontWeight::Strong) => ui_medium(size),
    }
}

/// The widest text a metric can show, so that neighbors never move.
fn widest(item: &MetricItem, view: &View<'_>) -> String {
    let units = view.settings.units;
    let shown = |value| value::figure(item.metric, value, units, item.decimals).text();
    match item.metric {
        Metric::Download | Metric::Upload if units.rate == RateUnit::Bits => shown(111.1e6),
        Metric::Download | Metric::Upload | Metric::Disk => shown(888.8e6),
        Metric::Clock => "00:00".to_owned(),
        Metric::Latency => shown(888.0),
        _ => shown(100.0),
    }
}

/// The value to show now. An item with a refresh interval keeps its value until that has passed.
fn reading(ui: &Ui, view: &View<'_>, item: &MetricItem) -> Reading<Figure> {
    let fresh = || {
        if !view.measures(item.metric) {
            return Unavailable::new(UnavailableKind::Unsupported)
                .with_detail("Not measured on this computer")
                .into();
        }
        value::latest(
            item.metric,
            view.snapshot,
            view.now,
            view.settings,
            item.decimals,
            &view.host.time_zone,
        )
    };
    let Some(millis) = item.refresh_millis.filter(|millis| *millis > 0) else {
        return fresh();
    };
    let id = ui.scope_id().with(("held value", item.metric));
    let interval = Duration::from_millis(u64::from(millis));
    let held: Option<(Instant, Reading<Figure>)> = ui.data(|data| data.get_temp(id));
    if let Some((since, reading)) = held
        && since.elapsed() < interval
        // A missing value is replaced as soon as there is one.
        && reading.value().is_some()
    {
        return reading;
    }
    let reading = fresh();
    ui.data_mut(|data| data.insert_temp(id, (Instant::now(), reading.clone())));
    reading
}

/// Measured sizes of one cell.
struct Shape<'a> {
    item: &'a MetricItem,
    tall: bool,
    label: f32,
    value: f32,
}

impl<'a> Shape<'a> {
    fn new(ui: &Ui, view: &View<'_>, item: &'a MetricItem, tall: bool) -> Self {
        let width = |text: &str, font: FontId| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font, view.palette.text)
                .size()
                .x
        };
        let label_font = data_font(text::CAPTION);
        Self {
            item,
            tall,
            label: if item.label {
                width(label(item.metric), label_font)
            } else {
                0.0
            },
            value: if item.value {
                width(&widest(item, view), value_font(item))
            } else {
                0.0
            },
        }
    }

    fn graph(&self) -> f32 {
        if self.item.graph {
            f32::from(self.item.graph_width)
        } else {
            0.0
        }
    }

    fn icon(&self) -> f32 {
        if self.item.icon { ICON } else { 0.0 }
    }

    /// The widths of the parts from left to right. Label and value share one on a tall cell.
    fn parts(&self) -> [f32; 4] {
        if self.tall {
            [self.icon(), self.label.max(self.value), 0.0, self.graph()]
        } else {
            [self.icon(), self.label, self.value, self.graph()]
        }
    }

    fn size(&self) -> Vec2 {
        let parts = self.parts();
        let shown = parts.iter().filter(|width| **width > 0.0).count();
        let gaps = space::SM * shown.saturating_sub(1) as f32;
        let width = parts.iter().sum::<f32>() + gaps + 2.0 * space::SM;
        vec2(
            width.max(HIT_TARGET_MIN),
            if self.tall { TALL } else { LINE },
        )
    }
}

/// Draws `items` and returns the one that was activated.
///
/// Transfer rates that follow each other share one column when cells are side by side, each with
/// its own target.
pub fn show(ui: &mut Ui, view: &View<'_>, items: &[&MetricItem], style: Style) -> Option<Metric> {
    let mut activated = None;
    let columns = arrange(items, style.arrangement);
    let vertical = style.arrangement == Arrangement::Vertical;
    let place = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing = if vertical {
            vec2(0.0, style.spacing / 4.0)
        } else {
            vec2(style.spacing, 0.0)
        };
        let widest_row = columns
            .iter()
            .flatten()
            .map(|item| Shape::new(ui, view, item, false).size().x)
            .fold(0.0, f32::max);
        for column in &columns {
            let tall = style.arrangement == Arrangement::Horizontal && column.len() == 1;
            let shapes: Vec<Shape<'_>> = column
                .iter()
                .map(|item| Shape::new(ui, view, item, tall))
                .collect();
            let width = if vertical {
                widest_row
            } else {
                shapes
                    .iter()
                    .map(|shape| shape.size().x)
                    .fold(0.0, f32::max)
            };
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for shape in &shapes {
                    let size = vec2(width, shape.size().y);
                    if cell(ui, view, shape, size, style, columns.len() == 1 || vertical).clicked()
                    {
                        activated = Some(shape.item.metric);
                    }
                }
            });
        }
    };
    if vertical {
        ui.vertical(place);
    } else {
        // From the top, so that a column of two lines is not pushed down.
        ui.horizontal_top(place);
    }
    activated
}

/// Groups items into columns: one each, except for a pair of transfer rates.
fn arrange<'a>(items: &[&'a MetricItem], arrangement: Arrangement) -> Vec<Vec<&'a MetricItem>> {
    let is_rate = |item: &MetricItem| matches!(item.metric, Metric::Download | Metric::Upload);
    let mut columns: Vec<Vec<&MetricItem>> = Vec::new();
    for &item in items {
        match columns.last_mut() {
            Some(column)
                if arrangement == Arrangement::Horizontal
                    && column.len() == 1
                    && is_rate(column[0])
                    && is_rate(item) =>
            {
                column.push(item);
            }
            _ => columns.push(vec![item]),
        }
    }
    columns
}

fn cell(
    ui: &mut Ui,
    view: &View<'_>,
    shape: &Shape<'_>,
    size: Vec2,
    style: Style,
    spread: bool,
) -> Response {
    let palette = view.palette;
    let item = shape.item;
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    let reading = reading(ui, view, item);
    let name = value::name(item.metric);
    let shown = match &reading {
        Reading::Available(figure) => figure.text(),
        Reading::Unavailable(reason) => missing_text(reason.kind).to_owned(),
    };
    response.widget_info(|| {
        WidgetInfo::labeled(Role::Button, true, format!("{name} {shown}, open details"))
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let highlighted = style.highlighted == Some(item.metric);
    let ink = item
        .color
        .map_or_else(|| metric_color(item.metric, palette), color);
    if highlighted || response.hovered() {
        let fill = if highlighted {
            palette.selected
        } else {
            palette.hover
        };
        ui.painter().rect_filled(rect, 0.0, fill);
    }
    if highlighted {
        hang_line(ui.painter(), rect.min, rect.width(), ink);
    }

    let mut x = rect.left() + space::SM;
    let [icon_width, first, second, graph] = shape.parts();
    if icon_width > 0.0 {
        let origin = pos2(x, rect.center().y - ICON / 2.0);
        icon(ui.painter(), metric_icon(item.metric), origin, ICON, ink);
        x += icon_width + space::SM;
    }
    let caption = data_font(text::CAPTION);
    if shape.tall {
        let middle = rect.center().y;
        let (label_y, value_y) = if item.label && item.value {
            (middle - 9.0, middle + 6.0)
        } else {
            (middle, middle)
        };
        if item.label {
            let label = label(item.metric);
            let at = pos2(x, label_y);
            ui.painter().text(
                at,
                Align2::LEFT_CENTER,
                label,
                caption,
                palette.text_secondary,
            );
        }
        if item.value {
            let at = pos2(x, value_y);
            let font = value_font(item);
            ui.painter()
                .text(at, Align2::LEFT_CENTER, &shown, font, palette.text);
        }
        x += first + space::SM;
    } else {
        if item.label {
            let at = pos2(x, rect.center().y);
            let label = label(item.metric);
            let label_ink = if matches!(item.metric, Metric::Download | Metric::Upload) {
                // The arrow is the metric's mark, like an icon.
                ink
            } else {
                palette.text_secondary
            };
            ui.painter()
                .text(at, Align2::LEFT_CENTER, label, caption, label_ink);
            x += first + space::SM;
        }
        if item.value {
            let right = if spread && graph == 0.0 {
                rect.right() - space::SM
            } else if spread {
                rect.right() - space::SM - graph - space::SM
            } else {
                x + second
            };
            let at = pos2(right, rect.center().y);
            let font = value_font(item);
            ui.painter()
                .text(at, Align2::RIGHT_CENTER, &shown, font, palette.text);
        }
    }
    if graph > 0.0 {
        let height = if shape.tall { 24.0 } else { 16.0 };
        let right = rect.right() - space::SM;
        let area = Rect::from_min_max(
            pos2((right - graph).max(x), rect.center().y - height / 2.0),
            pos2(right, rect.center().y + height / 2.0),
        );
        miniature(ui, view, item, area, ink);
    }
    if response.has_focus() {
        focus_ring(ui.painter(), rect.shrink(2.0), palette);
    }
    if let Reading::Unavailable(reason) = &reading
        && let Some(detail) = &reason.detail
    {
        response = response.on_hover_text(format!("{name}. {detail}"));
    }
    response
}

/// The last minute, on the same scale rules as the large graphs.
pub fn miniature(ui: &Ui, view: &View<'_>, item: &MetricItem, area: Rect, ink: egui::Color32) {
    let Some(topic) = value::topic(item.metric) else {
        return;
    };
    let window = Window {
        end: view.edge(),
        length: Range::Minute.duration(),
    };
    let points = (view.history)(item.metric, window.start());
    let highest = points.iter().map(|point| point.1).fold(0.0, f64::max);
    let ceiling = timeline::ceiling(item.metric, highest, view.settings.units);
    let columns = area.width().max(1.0) as usize;
    let lines = timeline::lines(&points, window, view.interval(topic), columns);
    timeline::paint(ui.painter(), area, &lines, ceiling, ink, item.graph_style);
    ui.painter().hline(
        area.x_range(),
        area.bottom(),
        egui::Stroke::new(stroke::HAIRLINE, ink),
    );
}

/// Where a dragged item would land in a list of rows, given the pointer's height.
#[must_use]
pub fn insertion(rows: &[Rect], pointer: Pos2) -> usize {
    rows.iter()
        .take_while(|row| pointer.y > row.center().y)
        .count()
}
