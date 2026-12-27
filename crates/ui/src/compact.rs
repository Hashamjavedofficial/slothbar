//! The compact dashboard: one line per metric and the busiest applications.

use egui::{Align2, Frame, Margin, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use slothbar_core::layout::{Metric, MetricItem, Placement};
use slothbar_core::{Reading, Topic};
use slothbar_theme::tokens::{space, stroke, text};
use slothbar_theme::{Icon, data_font, data_strong, icon, ui_font, ui_medium};
use slothbar_widgets::missing_text;

use crate::controls::{bar, caption, icon_button, label_at, metric_color, metric_icon};
use crate::dashboard::side::{amount, amount_text};
use crate::table::{self, RowStyle, column};
use crate::window::Page;
use crate::{Action, View, cells, value};

/// The size of the window while the compact dashboard is shown.
pub const SIZE: [f32; 2] = [300.0, 430.0];

const ROW: f32 = 44.0;
const BUSIEST: usize = 3;

/// The compact dashboard.
#[derive(Debug, Default)]
pub struct Compact {
    /// Whether the window stays above others.
    pub pinned: bool,
}

/// Topics it needs.
pub const TOPICS: [Topic; 6] = [
    Topic::Cpu,
    Topic::Memory,
    Topic::Gpu,
    Topic::Network,
    Topic::DiskActivity,
    Topic::Processes,
];

/// Draws it. Returns actions, and the page to go back to if the user asked for one.
pub fn show(ui: &mut Ui, view: &View<'_>, state: &mut Compact) -> (Vec<Action>, Option<Page>) {
    let (mut actions, mut open) = (Vec::new(), None);
    let palette = view.palette;
    ui.spacing_mut().item_spacing.y = 0.0;
    Frame::new()
        .fill(palette.window)
        .inner_margin(Margin::symmetric(space::LG as i8, space::XS as i8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("SlothBar").font(ui_medium(text::BODY)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_button(ui, palette, Icon::OpenDashboard, "Full dashboard", false)
                        .clicked()
                    {
                        actions.push(Action::SetCompact {
                            compact: false,
                            on_top: false,
                        });
                        open = Some(Page::default());
                    }
                    let name = "Keep above other windows";
                    if icon_button(ui, palette, Icon::Pin, name, state.pinned).clicked() {
                        state.pinned = !state.pinned;
                        actions.push(Action::SetCompact {
                            compact: true,
                            on_top: state.pinned,
                        });
                    }
                });
            });
        });
    bar(ui, palette.accent);
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for metric in [
            Metric::Cpu,
            Metric::Gpu,
            Metric::Memory,
            Metric::Download,
            Metric::Upload,
            Metric::Disk,
        ] {
            line(ui, view, metric);
        }
        busiest(ui, view);
    });
    (actions, open)
}

fn line(ui: &mut Ui, view: &View<'_>, metric: Metric) {
    let palette = view.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let reading = value::current(metric, view.snapshot, view.now, view.settings)
        .map(|value| value::figure(metric, value, view.settings.units, None));
    let shown = match &reading {
        Reading::Available(figure) => figure.text(),
        Reading::Unavailable(reason) => missing_text(reason.kind).to_owned(),
    };
    response.widget_info(|| {
        let label = format!("{} {shown}", value::name(metric));
        egui::WidgetInfo::labeled(egui::Role::Label, true, label)
    });
    let (painter, y) = (ui.painter(), rect.center().y);
    let color = metric_color(metric, palette);
    let left = rect.left() + space::LG;
    icon(
        painter,
        metric_icon(metric),
        pos2(left, y - 7.0),
        14.0,
        color,
    );
    let name = value::name(metric);
    let ink = palette.text_secondary;
    painter.text(
        pos2(left + 22.0, y),
        Align2::LEFT_CENTER,
        name,
        ui_font(text::BODY),
        ink,
    );
    let plot = Rect::from_min_max(
        pos2(rect.left() + 104.0, y - 12.0),
        pos2(rect.right() - 96.0, y + 12.0),
    );
    if plot.is_positive() && view.measures(metric) {
        let item = MetricItem::new(metric, Placement::Floating);
        cells::miniature(ui, view, &item, plot, color);
    }
    let right = rect.right() - space::LG;
    if let Reading::Available(figure) = &reading {
        let unit = painter.text(
            pos2(right, y + 1.0),
            Align2::RIGHT_CENTER,
            &figure.unit,
            data_font(text::CAPTION),
            ink,
        );
        painter.text(
            pos2(unit.left() - space::HAIR, y),
            Align2::RIGHT_CENTER,
            &figure.number,
            data_strong(text::TITLE),
            palette.text,
        );
    } else {
        let at = pos2(right, y);
        let font = data_font(text::TABLE);
        label_at(painter, at, Align2::RIGHT_CENTER, &shown, font, ink, 80.0);
    }
    painter.hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(stroke::HAIRLINE, palette.border),
    );
}

fn busiest(ui: &mut Ui, view: &View<'_>) {
    let reach = view.interval(Topic::Processes).mul_f64(2.5);
    let Some(sample) = view.activity.nearest(view.edge(), reach) else {
        return;
    };
    ui.add_space(space::MD);
    ui.horizontal(|ui| {
        ui.add_space(space::LG);
        ui.label(caption("Busiest right now", view.palette));
    });
    let columns = [column("Process", 0.0), column("CPU", 72.0)];
    for row in sample.rows.iter().take(BUSIEST) {
        let cpu = amount_text(Metric::Cpu, amount(Metric::Cpu, row), view.settings.units);
        let cells = [row.name.to_string(), cpu];
        table::row(ui, view.palette, &columns, &cells, RowStyle::default());
    }
}
