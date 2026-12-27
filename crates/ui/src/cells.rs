//! What the strip says, for its preview and for the floating widget, and small graphs.

use egui::{Pos2, Rect, Ui};
use slothbar_core::history::History;
use slothbar_core::layout::{Layout, Metric, MetricItem};
use slothbar_theme::tokens::stroke;
use slothbar_widgets::compact::{self, Cell, Group, HistorySource};

use crate::View;
use crate::timeline::{self, Range, Window};
use crate::value;

/// Recorded values of the last minute.
struct Recorded<'a>(&'a View<'a>);

impl HistorySource for Recorded<'_> {
    fn with_series(&self, metric: Metric, read: &mut dyn FnMut(Option<&History<f64>>)) {
        let minute = Window {
            end: self.0.now,
            length: Range::Minute.duration(),
        };
        let points = (self.0.history)(metric, minute.start());
        let mut series = History::new(points.len());
        for (at, value) in points {
            series.push(at, value);
        }
        read(Some(&series));
    }
}

/// The metrics of `layout` with their current values, and the places where they appear on this
/// computer.
#[must_use]
pub fn content(view: &View<'_>, layout: &Layout) -> (Vec<Cell>, Vec<Group>) {
    let mut layout = layout.clone();
    for item in &mut layout.items {
        item.placement = view.host.effective(item.placement);
    }
    let mut cells = compact::cells(
        &layout,
        view.snapshot,
        &Recorded(view),
        view.now,
        view.settings,
    );
    for cell in &mut cells {
        if view.host.paused {
            cell.pause();
        } else if !view.measures(cell.item.metric) {
            cell.unsupported("Not measured on this computer");
        }
    }
    (cells, compact::groups(&layout))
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
