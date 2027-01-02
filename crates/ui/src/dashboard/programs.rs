//! What each program reads from and writes to disks, now and over longer times.

use egui::{RichText, Ui};
use slothbar_analytics::view::{DiskUse, ProgramUse};
use slothbar_core::applications::{Usage, group};
use slothbar_core::usage::Cycle;
use slothbar_core::{Reading, Topic};
use slothbar_theme::tokens::space;

use crate::controls::{
    button, caption, explain, explanation, heading, link, primary_button, segmented,
};
use crate::records::Question;
use crate::table::{self, Column, RowStyle, column};
use crate::{Action, View, value};

/// Rows in the list before the rest is added up.
const ROWS: usize = 15;

/// Programs that read and write less than this many bytes per second together are idle.
const IDLE: f64 = 1.0;

/// The time that the list covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Span {
    #[default]
    Now,
    Today,
    Week,
    Month,
    Year,
}

/// What the list shows.
#[derive(Debug, Default)]
pub struct Programs {
    span: Span,
    /// Whether all programs are listed.
    all: bool,
}

impl Programs {
    /// What the list wants to know from saved history.
    #[must_use]
    pub fn question(&self) -> Option<Question> {
        Some(Question::DiskUse(match self.span {
            Span::Now => return None,
            Span::Today => Cycle::Day,
            Span::Week => Cycle::Week,
            Span::Month => Cycle::Month { day: 1 },
            Span::Year => Cycle::Year,
        }))
    }
}

/// Draws the list. Returns actions.
pub fn show(ui: &mut Ui, view: &View<'_>, state: &mut Programs) -> Vec<Action> {
    let palette = view.palette;
    let mut actions = Vec::new();
    heading(ui, palette, "Programs");
    ui.label(caption(
        "Reads and writes across all disks. These totals cannot be assigned to one drive.",
        palette,
    ));
    let spans = [
        (Span::Now, "Now"),
        (Span::Today, "Today"),
        (Span::Week, "This week"),
        (Span::Month, "This month"),
        (Span::Year, "This year"),
    ];
    segmented(ui, palette, "Disk use of programs", &spans, &mut state.span);
    ui.add_space(space::SM);
    let recording = view.settings.usage.record_disk_use;
    if !recording {
        offer(ui, view, &mut actions);
        ui.add_space(space::MD);
    }
    let Some(question) = state.question() else {
        now(ui, view, &mut state.all);
        return actions;
    };
    match view.records.disk_use(&question) {
        Some(Ok(saved)) => {
            if !saved.programs.is_empty() {
                total(ui, view, saved, &mut state.all);
            } else if recording {
                let note = if saved.recorded.is_zero() {
                    "SlothBar has just started to add this up. The first totals appear within a minute."
                } else {
                    "No program has used a disk in this time."
                };
                ui.label(note);
            }
        }
        Some(Err(error)) => {
            ui.label(format!("Saved disk use is not available: {error}."));
        }
        None => {
            ui.label(caption("Adding it up", palette));
        }
    }
    if recording {
        ui.add_space(space::SM);
        if button(ui, palette, "Stop tracking").clicked() {
            actions.push(record(view, false));
        }
    }
    actions
}

fn record(view: &View<'_>, on: bool) -> Action {
    let mut settings = view.settings.clone();
    settings.usage.record_disk_use = on;
    Action::Change(Box::new(settings))
}

/// Explains what tracking does, with the button that starts it.
fn offer(ui: &mut Ui, view: &View<'_>, actions: &mut Vec<Action>) {
    let palette = view.palette;
    let note = "SlothBar can add up how much each program reads and writes, by day, week and month. The names of programs and their totals are saved on this computer only, and you can delete them at any time. Programs are then measured while no window is open too.";
    ui.add(egui::Label::new(RichText::new(note).color(palette.text_secondary)).wrap());
    ui.add_space(space::SM);
    if primary_button(ui, palette, "Start tracking").clicked() {
        actions.push(record(view, true));
    }
}

/// What is read and written at the moment.
fn now(ui: &mut Ui, view: &View<'_>, all: &mut bool) {
    const COLUMNS: [Column; 3] = [
        column("Program", 140.0),
        column("Read", 90.0),
        column("Write", 90.0),
    ];
    let units = view.settings.units;
    let max_age = view.settings.sampling.max_age(Topic::Processes);
    let table = match view.snapshot.processes.fresh(view.now, max_age) {
        Reading::Available(table) => table,
        Reading::Unavailable(reason) => {
            explain(
                ui,
                view.palette,
                &explanation("Disk use of programs", &reason),
            );
            return;
        }
    };
    let none = Reading::unsupported();
    let used = |usage: &Usage| {
        usage.disk_read.value().unwrap_or(&0.0) + usage.disk_write.value().unwrap_or(&0.0)
    };
    let mut programs = group(&table, &none, &Reading::unsupported(), None);
    let measured = programs
        .iter()
        .any(|program| program.usage.disk_read.value().is_some());
    if !measured {
        let reason = programs
            .iter()
            .find_map(|program| program.usage.disk_read.reason());
        if let Some(reason) = reason {
            explain(
                ui,
                view.palette,
                &explanation("Disk use of programs", reason),
            );
        }
        return;
    }
    programs.retain(|program| used(&program.usage) >= IDLE);
    programs.sort_by(|a, b| used(&b.usage).total_cmp(&used(&a.usage)));
    if programs.is_empty() {
        ui.label("No program is using a disk at the moment.");
        return;
    }
    let rate = |reading: &Reading<f64>| {
        let rate = reading.value().map(|rate| value::disk_rate(*rate, units));
        rate.unwrap_or_default()
    };
    let rows: Vec<_> = programs
        .iter()
        .map(|program| {
            [
                program.name.to_string(),
                rate(&program.usage.disk_read),
                rate(&program.usage.disk_write),
            ]
        })
        .collect();
    list(ui, view, &COLUMNS, &rows, all);
    counted(ui, view);
}

/// What was read and written in a period.
fn total(ui: &mut Ui, view: &View<'_>, saved: &DiskUse, all: &mut bool) {
    const COLUMNS: [Column; 4] = [
        column("Program", 140.0),
        column("Read", 90.0),
        column("Written", 90.0),
        column("Total", 90.0),
    ];
    let units = view.settings.units;
    let cells = |name: &str, read: u64, written: u64| {
        [
            name.to_owned(),
            units.bytes(read),
            units.bytes(written),
            units.bytes(read.saturating_add(written)),
        ]
    };
    let sum = |part: fn(&ProgramUse) -> u64| {
        let parts = saved.programs.iter().map(part);
        parts.fold(0, u64::saturating_add)
    };
    let mut rows = vec![cells(
        "All programs",
        sum(|program| program.read),
        sum(|program| program.written),
    )];
    rows.extend(
        saved
            .programs
            .iter()
            .map(|program| cells(&program.name, program.read, program.written)),
    );
    list(ui, view, &COLUMNS, &rows, all);
    let recorded = value::duration(saved.recorded.as_secs());
    ui.add(
        egui::Label::new(caption(
            format!(
                "Recorded for {recorded} of this time. Programs of the same name count together."
            ),
            view.palette,
        ))
        .wrap(),
    );
    counted(ui, view);
}

/// Draws the first rows, and all of them when the user asks.
fn list<const N: usize>(
    ui: &mut Ui,
    view: &View<'_>,
    columns: &[Column; N],
    rows: &[[String; N]],
    all: &mut bool,
) {
    let shown = if *all { rows.len() } else { ROWS };
    table::flush(ui, |ui| {
        table::header(ui, view.palette, columns, None);
        for cells in rows.iter().take(shown) {
            table::row(ui, view.palette, columns, cells, RowStyle::default());
        }
    });
    ui.add_space(space::XS);
    if rows.len() > ROWS {
        let label = if *all {
            "Show fewer".to_owned()
        } else {
            format!("Show {} more", rows.len() - ROWS)
        };
        if link(ui, view.palette, &label).clicked() {
            *all = !*all;
        }
    }
}

/// Says what the numbers include.
fn counted(ui: &mut Ui, view: &View<'_>) {
    let note = if cfg!(windows) {
        "Windows counts everything that a program reads and writes as a file. That includes files on the network and files that are still in memory, so it can be more than the disk itself moved."
    } else {
        "This counts what really came from or went to a disk. The system hides the use of programs that belong to other users."
    };
    ui.add(egui::Label::new(caption(note, view.palette)).wrap());
}
