//! Views.
//!
//! Views only read a snapshot. They never collect, query a database or block.

pub mod overlay;

use slothbar_core::layout::Metric;
use slothbar_core::settings::Settings;
use slothbar_core::{Reading, Snapshot, Timestamp};
use slothbar_theme::tokens::space;
use slothbar_widgets::{missing_text, strip};

/// Draws the overview and returns the metric the user activated, if any.
pub fn overview(
    ui: &mut egui::Ui,
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
) -> Option<Metric> {
    let activated = strip(ui, &settings.layout, snapshot, now, settings);
    if let Some(error) = &snapshot.recording_error {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("History is not being saved: {error}"),
        );
    }
    ui.separator();
    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            network(ui, snapshot, settings);
            ui.add_space(space::LG);
            processes(ui, snapshot, settings);
        });
    activated
}

fn network(ui: &mut egui::Ui, snapshot: &Snapshot, settings: &Settings) {
    ui.strong("Network");
    let network = match &snapshot.network.reading {
        Reading::Available(network) => network,
        Reading::Unavailable(reason) => {
            explain(ui, reason);
            return;
        }
    };
    ui.weak(&network.selection.explanation);
    egui::Grid::new("interfaces")
        .striped(true)
        .num_columns(3)
        .show(ui, |ui| {
            for interface in &network.interfaces {
                ui.label(&interface.name);
                let rate = interface.rate();
                for value in [
                    rate.clone().map(|rate| rate.received),
                    rate.map(|rate| rate.transmitted),
                ] {
                    ui.monospace(match value {
                        Reading::Available(value) => settings.units.rate(value),
                        Reading::Unavailable(reason) => missing_text(reason.kind).to_owned(),
                    });
                }
                ui.end_row();
            }
        });
}

fn processes(ui: &mut egui::Ui, snapshot: &Snapshot, settings: &Settings) {
    const ROWS: usize = 12;
    ui.strong("Busiest processes");
    let table = match &snapshot.processes.reading {
        Reading::Available(table) => table,
        Reading::Unavailable(reason) => {
            explain(ui, reason);
            return;
        }
    };
    let mut rows: Vec<_> = table.processes.iter().collect();
    let cpu = |reading: &Reading<f32>| reading.value().copied().unwrap_or(-1.0);
    rows.sort_by(|a, b| {
        cpu(&b.cpu)
            .total_cmp(&cpu(&a.cpu))
            .then(b.memory.cmp(&a.memory))
            .then(a.key.cmp(&b.key))
    });
    egui::Grid::new("processes")
        .striped(true)
        .num_columns(4)
        .show(ui, |ui| {
            for heading in ["Name", "CPU", "Memory", "PID"] {
                ui.weak(heading);
            }
            ui.end_row();
            for process in rows.into_iter().take(ROWS) {
                ui.label(&*process.name);
                ui.monospace(match &process.cpu {
                    Reading::Available(percent) => format!("{percent:.1}%"),
                    Reading::Unavailable(reason) => missing_text(reason.kind).to_owned(),
                });
                ui.monospace(settings.units.memory(process.memory));
                ui.monospace(process.key.pid.to_string());
                ui.end_row();
            }
        });
}

fn explain(ui: &mut egui::Ui, reason: &slothbar_core::Unavailable) {
    ui.label(
        reason
            .detail
            .as_deref()
            .unwrap_or(missing_text(reason.kind)),
    );
    if let Some(recovery) = &reason.recovery {
        ui.weak(&**recovery);
    }
}
