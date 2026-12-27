//! What was running at the moment under the cursor.

use egui::{RichText, ScrollArea, Ui};
use slothbar_analytics::view::{NoActivity, PastActivity};
use slothbar_core::activity::{ActivityRow, ActivitySample};
use slothbar_core::layout::{GraphStyle, Metric};
use slothbar_core::sample::ProcessKey;
use slothbar_core::units::UnitFormat;
use slothbar_core::{Timestamp, Topic, UnavailableKind};
use slothbar_theme::tokens::{space, text};
use slothbar_theme::{Icon, data_font};

use super::lanes::Timeline;
use crate::controls::{
    Explanation, button, caption, explain, heading, link, metric_color, primary_button,
};
use crate::records::Question;
use crate::table::{self, RowStyle, column};
use crate::window::{Page, Section};
use crate::{Action, Points, View, timeline, value};

/// What the panel asks the window to do.
#[derive(Debug, Default)]
pub struct Requests {
    /// Actions for the application.
    pub actions: Vec<Action>,
    /// Another page to open.
    pub open: Option<Page>,
}

/// The share of `metric` that belongs to one process.
#[must_use]
pub fn amount(metric: Metric, row: &ActivityRow) -> Option<f64> {
    match metric {
        Metric::Gpu => row.gpu.map(f64::from),
        Metric::Memory => Some(row.memory as f64),
        Metric::Download => row.received_rate,
        Metric::Upload => row.transmitted_rate,
        Metric::Disk => match (row.disk_read_rate, row.disk_write_rate) {
            (None, None) => None,
            (read, write) => Some(read.unwrap_or(0.0) + write.unwrap_or(0.0)),
        },
        _ => row.cpu.map(f64::from),
    }
}

/// The metric that decides the order when the cursor is on `metric`.
const fn ranked_by(metric: Metric) -> Metric {
    match metric {
        Metric::Gpu | Metric::Memory | Metric::Download | Metric::Upload | Metric::Disk => metric,
        _ => Metric::Cpu,
    }
}

const fn beside(metric: Metric) -> Metric {
    match metric {
        Metric::Cpu => Metric::Disk,
        Metric::Download => Metric::Upload,
        Metric::Upload => Metric::Download,
        _ => Metric::Cpu,
    }
}

const fn heading_of(metric: Metric) -> &'static str {
    match metric {
        Metric::Gpu => "GPU",
        Metric::Memory => "RAM",
        Metric::Download => "Down",
        Metric::Upload => "Up",
        Metric::Disk => "Disk",
        _ => "CPU",
    }
}

/// Formats one process's share. Percentages get a decimal, because many are below one.
#[must_use]
pub fn amount_text(metric: Metric, amount: Option<f64>, units: UnitFormat) -> String {
    let Some(amount) = amount else {
        return String::new();
    };
    match metric {
        Metric::Memory => units.memory(amount as u64),
        Metric::Disk => value::disk_rate(amount, units),
        Metric::Download | Metric::Upload => units.rate(amount),
        _ => format!("{amount:.1}%"),
    }
}

fn summary(metric: Metric, row: &ActivityRow, units: UnitFormat) -> Option<String> {
    let amount = amount(metric, row).filter(|amount| *amount > 0.0)?;
    let text = amount_text(metric, Some(amount), units);
    let name = &row.name;
    Some(match metric {
        Metric::Gpu => format!("{name} used {text} of the GPU"),
        Metric::Memory => format!("{name} used {text} of memory"),
        Metric::Download => format!("{name} downloaded at {text}"),
        Metric::Upload => format!("{name} uploaded at {text}"),
        Metric::Disk => format!("{name} read and wrote {text}"),
        _ => format!("{name} used {text} of the processor"),
    })
}

/// Why no row has a value: the system never reports it, or the first of the two measurements that
/// a rate needs was just taken.
fn no_values(view: &View<'_>, metric: Metric, past: bool) -> String {
    let processes = view.snapshot.processes.reading.value();
    let pending = processes.is_some_and(|table| {
        let mut reasons = table.processes.iter().map(|process| process.cpu.reason());
        reasons.all(|reason| reason.is_some_and(|why| why.kind == UnavailableKind::Pending))
    });
    if metric != Metric::Cpu && !pending {
        format!(
            "{} use per application is not reported here",
            heading_of(metric)
        )
    } else if past {
        "Not measured per application at this moment".to_owned()
    } else {
        "Measuring".to_owned()
    }
}

/// What to ask saved history about a moment. All moments of a minute have the same answer.
#[must_use]
pub fn question(at: Timestamp) -> Question {
    Question::Activity(minute(at))
}

const fn minute(at: Timestamp) -> i64 {
    at.unix_millis - at.unix_millis.rem_euclid(60_000)
}

/// Draws the panel.
pub fn show(
    ui: &mut Ui,
    view: &View<'_>,
    timeline: &mut Timeline,
    chosen: &mut Option<ProcessKey>,
) -> Requests {
    let mut requests = Requests::default();
    let (palette, units) = (view.palette, view.settings.units);
    let metric = ranked_by(timeline.metric);
    let moment = timeline.cursor.unwrap_or_else(|| view.edge());
    let reach = view.interval(Topic::Processes).mul_f64(2.5);
    let live = view.activity.nearest(moment, reach);
    let saved = timeline
        .cursor
        .and_then(|at| view.records.activity(minute(at)));
    let sample = match (&live, saved) {
        (Some(sample), _) => Some(&**sample),
        (None, Some(Ok(PastActivity::Recorded(sample)))) => Some(sample),
        _ => None,
    };

    let when = timeline.cursor.map_or_else(
        || "now".to_owned(),
        |at| {
            let time = value::time_of_day(at.unix_millis, &view.host.time_zone, true);
            format!("at {time}")
        },
    );
    ui.add_space(space::LG);
    let margin = |ui: &mut Ui, content: &mut dyn FnMut(&mut Ui)| {
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(space::LG as i8, 0))
            .show(ui, |ui| content(ui));
    };

    let Some(sample) = sample else {
        margin(ui, &mut |ui| {
            heading(ui, palette, &format!("{} {when}", heading_of(metric)));
            ui.add_space(space::SM);
            missing(ui, view, timeline, &mut requests);
        });
        return requests;
    };

    let mut rows: Vec<&ActivityRow> = sample.rows.iter().collect();
    rows.sort_by(|a, b| {
        let order = |row| amount(metric, row).unwrap_or(-1.0);
        order(b)
            .total_cmp(&order(a))
            .then(a.process.cmp(&b.process))
    });
    margin(ui, &mut |ui| {
        heading(ui, palette, &format!("{} {when}", heading_of(metric)));
        let summary = rows.first().and_then(|row| summary(metric, row, units));
        let line = summary.unwrap_or_else(|| match rows.first() {
            Some(row) if amount(metric, row).is_none() => {
                no_values(view, metric, timeline.cursor.is_some())
            }
            _ => "Nothing stands out".to_owned(),
        });
        ui.label(RichText::new(line).color(palette.text_secondary));
        if timeline.cursor.is_some() && link(ui, palette, "Back to now").clicked() {
            timeline.cursor = None;
        }
    });
    ui.add_space(space::XS);

    let columns = [
        column("Process", 0.0),
        column(heading_of(metric), 72.0),
        column(heading_of(beside(metric)), 72.0),
    ];
    table::header(ui, palette, &columns, None);
    let details = if chosen.is_some() { 190.0 } else { 0.0 };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ScrollArea::vertical()
            .id_salt("running")
            .max_height((ui.available_height() - details).max(80.0))
            .show(ui, |ui| {
                for row in &rows {
                    let cells = [
                        row.name.to_string(),
                        amount_text(metric, amount(metric, row), units),
                        amount_text(beside(metric), amount(beside(metric), row), units),
                    ];
                    let style = RowStyle {
                        selected: *chosen == Some(row.process),
                        strong: Some(1),
                        clickable: true,
                        quiet: false,
                    };
                    let response = ui.push_id(row.process, |ui| {
                        table::row(ui, palette, &columns, &cells, style)
                    });
                    if response.inner.clicked() {
                        *chosen = (*chosen != Some(row.process)).then_some(row.process);
                    }
                }
                rest(ui, view, sample, metric, &columns);
            });
    });

    if let Some(key) = *chosen {
        margin(ui, &mut |ui| {
            ui.add_space(space::MD);
            details_of(ui, view, timeline, key, sample, metric, &mut requests);
        });
    }
    requests
}

/// The processes that the sample left out.
fn rest(
    ui: &mut Ui,
    view: &View<'_>,
    sample: &ActivitySample,
    metric: Metric,
    columns: &[table::Column],
) {
    if sample.omitted.processes == 0 {
        return;
    }
    let cpu = |shown| {
        if shown == Metric::Cpu {
            amount_text(
                Metric::Cpu,
                Some(f64::from(sample.omitted.cpu)),
                view.settings.units,
            )
        } else {
            String::new()
        }
    };
    let cells = [
        format!("{} less busy processes", sample.omitted.processes),
        cpu(metric),
        cpu(beside(metric)),
    ];
    let style = RowStyle {
        quiet: true,
        ..RowStyle::default()
    };
    table::row(ui, view.palette, columns, &cells, style);
}

/// Explains an empty panel. The current process list is never used to explain the past.
fn missing(ui: &mut Ui, view: &View<'_>, timeline: &mut Timeline, requests: &mut Requests) {
    let palette = view.palette;
    if timeline.cursor.is_none() {
        let explanation = match view.snapshot.processes.reading.reason() {
            Some(reason) => crate::controls::explanation("the process list", reason),
            None => Explanation {
                icon: Icon::Info,
                title: "Measuring".to_owned(),
                detail: None,
                recovery: None,
            },
        };
        explain(ui, palette, &explanation);
        return;
    }
    let saved = timeline.cursor.map(|at| view.records.activity(minute(at)));
    let detail = match saved {
        Some(None) => {
            ui.label(caption("Looking it up", palette));
            return;
        }
        Some(Some(Err(error))) => format!("Saved history could not be read: {error}"),
        Some(Some(Ok(PastActivity::Unknown(NoActivity::ComputerOff)))) => {
            "The computer was off or asleep.".to_owned()
        }
        Some(Some(Ok(PastActivity::Unknown(NoActivity::NotRunning)))) => {
            "SlothBar was not running then, or was paused.".to_owned()
        }
        Some(Some(Ok(PastActivity::Unknown(NoActivity::Expired)))) => {
            "It is older than applications are kept.".to_owned()
        }
        _ => "Applications were not being recorded then, so SlothBar cannot say what caused this."
            .to_owned(),
    };
    let explanation = Explanation {
        icon: Icon::History,
        title: "No application history for this time".to_owned(),
        detail: Some(detail),
        recovery: None,
    };
    explain(ui, palette, &explanation);
    ui.add_space(space::MD);
    ui.horizontal_wrapped(|ui| {
        if primary_button(ui, palette, "Back to now").clicked() {
            timeline.cursor = None;
        }
        if !view.settings.application_history && button(ui, palette, "History settings").clicked() {
            requests.open = Some(Page::Settings(Section::Privacy));
        }
    });
}

fn details_of(
    ui: &mut Ui,
    view: &View<'_>,
    timeline: &Timeline,
    key: ProcessKey,
    sample: &ActivitySample,
    metric: Metric,
    requests: &mut Requests,
) {
    let palette = view.palette;
    let window = timeline.window(view);
    let samples = view.activity.between(window.start(), window.end);
    let find = |sample: &ActivitySample| sample.rows.iter().find(|row| row.process == key).cloned();
    let Some(row) = find(sample).or_else(|| samples.iter().rev().find_map(|s| find(s))) else {
        ui.label(caption(
            "Not among the busiest processes in this period",
            palette,
        ));
        return;
    };
    let table = view.snapshot.processes.reading.value();
    let running = table.map(|table| table.processes.iter().any(|process| process.key == key));
    ui.horizontal(|ui| {
        heading(ui, palette, &row.name);
        let state = match running {
            Some(true) => "Running",
            Some(false) => "No longer running",
            None => "",
        };
        ui.label(caption(state, palette));
    });
    let now = u64::try_from(sample.at.unix_millis / 1000).ok();
    if let Some(seconds) = now
        .zip(row.started_at)
        .and_then(|(now, then)| now.checked_sub(then))
    {
        let age = format!("Had been running for {}", value::duration(seconds));
        ui.label(caption(age, palette));
    }

    let points: Points = samples
        .iter()
        .filter_map(|sample| Some((sample.at, amount(metric, &find(sample)?)?)))
        .collect();
    let highest = points.iter().map(|point| point.1).fold(0.0, f64::max);
    if points.len() > 1 && highest > 0.0 {
        ui.add_space(space::SM);
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::hover());
        let columns = rect.width() as usize;
        let interval = view.interval(Topic::Processes);
        let lines = timeline::lines(&points, window, interval, columns);
        let color = metric_color(metric, palette);
        timeline::paint(ui.painter(), rect, &lines, highest, color, GraphStyle::Area);
        let peak = amount_text(metric, Some(highest), view.settings.units);
        let note = format!("Last {}, highest {peak}", timeline.range.label());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &note));
        ui.label(
            RichText::new(note)
                .font(data_font(text::CAPTION))
                .color(palette.text_tertiary),
        );
    }
    if view.host.inspector && running == Some(true) {
        ui.add_space(space::SM);
        if primary_button(ui, palette, "Inspect").clicked() {
            requests.actions.push(Action::Inspect(key));
        }
    }
}
