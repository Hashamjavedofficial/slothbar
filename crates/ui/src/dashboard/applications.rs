//! Every running process in one sortable, searchable table.

use std::cmp::Ordering;
use std::collections::HashMap;

use egui::{Key, ScrollArea, Ui};
use slothbar_core::sample::{ProcessKey, ProcessSample, TransferRate};
use slothbar_core::{Reading, Topic};
use slothbar_theme::tokens::{space, text};
use slothbar_theme::{Icon, ui_font};

use crate::controls::{Explanation, caption, explain, explanation, primary_button, show_focus};
use crate::table::{self, Column, RowStyle, column};
use crate::{Action, View, value};

const COLUMNS: [Column; 8] = [
    column("Process", 150.0),
    column("CPU", 66.0),
    column("RAM", 78.0),
    column("Disk", 84.0),
    column("GPU", 62.0),
    column("Down", 84.0),
    column("Up", 84.0),
    column("PID", 62.0),
];

/// Search, order and selection.
#[derive(Debug)]
pub struct Applications {
    search: String,
    column: usize,
    descending: bool,
    /// The chosen process.
    pub chosen: Option<ProcessKey>,
    /// Order while the pointer is over the table, so that rows do not move away from a click.
    held: Vec<ProcessKey>,
}

impl Default for Applications {
    fn default() -> Self {
        Self {
            search: String::new(),
            column: 1,
            descending: true,
            chosen: None,
            held: Vec::new(),
        }
    }
}

struct Entry<'a> {
    process: &'a ProcessSample,
    disk: Option<f64>,
    gpu: Option<f32>,
    network: Option<TransferRate>,
}

impl Entry<'_> {
    fn compare(&self, other: &Self, column: usize, descending: bool) -> Ordering {
        // Missing values stay at the end in both directions.
        let numbers = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) if descending => b.total_cmp(&a),
            (Some(a), Some(b)) => a.total_cmp(&b),
            (a, b) => b.is_some().cmp(&a.is_some()),
        };
        let cpu = |entry: &Self| entry.process.cpu.value().copied().map(f64::from);
        let order = match column {
            0 => {
                let name = |entry: &Self| entry.process.name.to_lowercase();
                let order = name(self).cmp(&name(other));
                if descending { order.reverse() } else { order }
            }
            1 => numbers(cpu(self), cpu(other)),
            2 => numbers(
                Some(self.process.memory as f64),
                Some(other.process.memory as f64),
            ),
            3 => numbers(self.disk, other.disk),
            4 => numbers(self.gpu.map(f64::from), other.gpu.map(f64::from)),
            5 => numbers(
                self.network.map(|rate| rate.received),
                other.network.map(|rate| rate.received),
            ),
            6 => numbers(
                self.network.map(|rate| rate.transmitted),
                other.network.map(|rate| rate.transmitted),
            ),
            _ => numbers(
                Some(f64::from(self.process.key.pid)),
                Some(f64::from(other.process.key.pid)),
            ),
        };
        order.then(self.process.key.cmp(&other.process.key))
    }

    fn cells(&self, view: &View<'_>) -> [String; 8] {
        let units = view.settings.units;
        let rate = |rate: Option<f64>| rate.map(|rate| units.rate(rate)).unwrap_or_default();
        let percent = |value: Option<f32>| value.map(|v| format!("{v:.1}%")).unwrap_or_default();
        [
            self.process.name.to_string(),
            percent(self.process.cpu.value().copied()),
            units.memory(self.process.memory),
            self.disk
                .map(|disk| value::disk_rate(disk, units))
                .unwrap_or_default(),
            percent(self.gpu),
            rate(self.network.map(|rate| rate.received)),
            rate(self.network.map(|rate| rate.transmitted)),
            self.process.key.pid.to_string(),
        ]
    }
}

fn entries<'a>(view: &View<'a>, processes: &'a [ProcessSample]) -> Vec<Entry<'a>> {
    let mut gpu: HashMap<ProcessKey, f32> = HashMap::new();
    let table = view
        .snapshot
        .process_gpu
        .fresh(view.now, view.settings.sampling.max_age(Topic::ProcessGpu));
    for entry in table.value().iter().flat_map(|table| &table.entries) {
        if let Some(value) = entry.utilization.value() {
            // Engines run in parallel, so the busiest one counts and not their sum.
            let busiest = gpu.entry(entry.process).or_default();
            *busiest = busiest.max(*value);
        }
    }
    let table = view.snapshot.process_network.fresh(
        view.now,
        view.settings.sampling.max_age(Topic::ProcessNetwork),
    );
    let network: HashMap<ProcessKey, TransferRate> = table
        .value()
        .iter()
        .flat_map(|table| &table.entries)
        .filter_map(|entry| Some((entry.process, *entry.rate.value()?)))
        .collect();
    processes
        .iter()
        .map(|process| Entry {
            process,
            disk: match (
                process.disk_read_rate.value(),
                process.disk_write_rate.value(),
            ) {
                (None, None) => None,
                (read, write) => Some(read.unwrap_or(&0.0) + write.unwrap_or(&0.0)),
            },
            gpu: gpu.get(&process.key).copied(),
            network: network.get(&process.key).copied(),
        })
        .collect()
}

/// Draws the table.
pub fn show(ui: &mut Ui, view: &View<'_>, state: &mut Applications) -> Vec<Action> {
    let mut actions = Vec::new();
    let palette = view.palette;
    let table = match &view.snapshot.processes.reading {
        Reading::Available(table) => table,
        Reading::Unavailable(reason) => {
            explain(ui, palette, &explanation("the process list", reason));
            return actions;
        }
    };
    let mut entries = entries(view, &table.processes);
    let all = entries.len();
    let needle = state.search.trim().to_lowercase();
    if !needle.is_empty() {
        entries.retain(|entry| {
            entry.process.name.to_lowercase().contains(&needle)
                || entry.process.key.pid.to_string() == needle
        });
    }

    ui.horizontal(|ui| {
        let search = ui.add(
            egui::TextEdit::singleline(&mut state.search)
                .hint_text("Search processes")
                .font(ui_font(text::BODY))
                .desired_width(240.0),
        );
        show_focus(ui, &search, palette);
        let search = search.accessible_name("Search processes");
        if search.has_focus() && ui.input(|input| input.key_pressed(Key::Escape)) {
            state.search.clear();
        }
        ui.label(caption(
            if needle.is_empty() {
                format!("{all} processes")
            } else {
                format!("{} of {all} processes", entries.len())
            },
            palette,
        ));
        let chosen = state
            .chosen
            .filter(|key| table.processes.iter().any(|process| process.key == *key));
        if view.host.inspector
            && let Some(key) = chosen
            && primary_button(ui, palette, "Inspect").clicked()
        {
            actions.push(Action::Inspect(key));
        }
    });
    ui.add_space(space::XS);

    if entries.is_empty() {
        let explanation = Explanation {
            icon: Icon::Search,
            title: format!("No process matches “{}”", state.search.trim()),
            detail: None,
            recovery: None,
        };
        explain(ui, palette, &explanation);
        return actions;
    }

    table::flush(ui, |ui| {
        if let Some(column) = table::header(
            ui,
            palette,
            &COLUMNS,
            Some((state.column, state.descending)),
        ) {
            // Names read best from A to Z, and numbers from the largest.
            state.descending = if column == state.column {
                !state.descending
            } else {
                column != 0
            };
            state.column = column;
            state.held.clear();
        }

        let area = ui.available_rect_before_wrap();
        let hovering = ui.rect_contains_pointer(area);
        entries.sort_by(|a, b| a.compare(b, state.column, state.descending));
        if hovering && needle.is_empty() && !state.held.is_empty() {
            let place: HashMap<ProcessKey, usize> = state
                .held
                .iter()
                .enumerate()
                .map(|(index, key)| (*key, index))
                .collect();
            entries
                .sort_by_key(|entry| place.get(&entry.process.key).copied().unwrap_or(usize::MAX));
        }
        state.held.clear();
        state
            .held
            .extend(entries.iter().map(|entry| entry.process.key));

        ui.spacing_mut().item_spacing.y = 0.0;
        let height = table::row_height(ui);
        ScrollArea::vertical().auto_shrink(false).show_rows(
            ui,
            height,
            entries.len(),
            |ui, visible| {
                for entry in &entries[visible] {
                    let key = entry.process.key;
                    let style = RowStyle {
                        selected: state.chosen == Some(key),
                        strong: Some(state.column),
                        clickable: true,
                        quiet: false,
                    };
                    let response = ui
                        .push_id(key, |ui| {
                            table::row(ui, palette, &COLUMNS, &entry.cells(view), style)
                        })
                        .inner;
                    if response.clicked() {
                        state.chosen = Some(key);
                    }
                    if view.host.inspector && response.double_clicked() {
                        actions.push(Action::Inspect(key));
                    }
                }
            },
        );
    });
    actions
}
