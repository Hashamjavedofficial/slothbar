//! The disks: how they are doing, what they have done in their lives, and who uses them.

use std::sync::Arc;

use egui::{RichText, Role, ScrollArea, Ui};
use slothbar_core::disk::{DiskHealth, DiskKind, DiskStatus};
use slothbar_core::layout::Metric;
use slothbar_core::sample::{DiskActivity, Volume};
use slothbar_core::{Reading, SourceId, Topic};
use slothbar_theme::data_strong;
use slothbar_theme::tokens::{space, text};

use super::hardware::{Facts, meters, page, with};
use super::lanes::{self, Timeline};
use super::programs::{self, Programs};
use crate::controls::{
    button, caption, describe_choices, explain, explanation, heading, link, list_entry,
};
use crate::records::Question;
use crate::table::{self, Column, RowStyle, column};
use crate::{Action, View, value};

/// Topics that the page needs.
pub const TOPICS: &[Topic] = &[
    Topic::DiskActivity,
    Topic::DiskHealth,
    Topic::StorageCapacity,
    Topic::Processes,
];

/// What the page remembers.
#[derive(Debug, Default)]
pub struct Disks {
    /// The disk that is shown, or `None` for the first.
    pub chosen: Option<SourceId>,
    programs: Programs,
    /// Whether the serial number is shown. It is hidden at first, for pictures of the window.
    serial_shown: bool,
}

impl Disks {
    /// What the page wants to know from saved history.
    #[must_use]
    pub fn questions(&self) -> Vec<Question> {
        self.programs.question().into_iter().collect()
    }
}

/// One disk, from whatever is known about it.
struct Entry {
    id: SourceId,
    name: String,
    health: Option<DiskHealth>,
    activity: Option<DiskActivity>,
}

fn entries(view: &View<'_>) -> Vec<Entry> {
    let health = view.snapshot.disk_health.reading.value();
    let activity = view.snapshot.disk_activity.reading.value();
    let mut all: Vec<Entry> = health
        .iter()
        .flat_map(|sample| &sample.disks)
        .map(|disk| Entry {
            id: disk.id.clone(),
            name: disk.name.clone(),
            health: Some(disk.clone()),
            activity: None,
        })
        .collect();
    for disk in activity.iter().flat_map(|sample| &sample.devices) {
        match all.iter_mut().find(|entry| entry.id == disk.id) {
            Some(entry) => entry.activity = Some(disk.clone()),
            None => all.push(Entry {
                id: disk.id.clone(),
                name: disk.name.clone(),
                health: None,
                activity: Some(disk.clone()),
            }),
        }
    }
    all
}

/// Draws the page. Returns actions.
pub fn show(
    ui: &mut Ui,
    view: &View<'_>,
    timeline: &mut Timeline,
    state: &mut Disks,
) -> Vec<Action> {
    let mut actions = Vec::new();
    let all = entries(view);
    let shown = all
        .iter()
        .position(|entry| Some(&entry.id) == state.chosen.as_ref())
        .unwrap_or(0);
    if all.len() > 1 {
        egui::Panel::left("disks")
            .exact_size(180.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(view.palette.window))
            .show(ui, |ui| {
                describe_choices(ui, Role::TabList, "Disks");
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(space::MD);
                for (index, entry) in all.iter().enumerate() {
                    let selected = index == shown;
                    if list_entry(ui, view.palette, Role::Tab, &entry.name, selected).clicked() {
                        state.chosen = Some(entry.id.clone());
                    }
                }
            });
    }
    egui::CentralPanel::no_frame().show(ui, |ui| {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            page(ui, |ui| match all.get(shown) {
                Some(entry) => one(ui, view, entry, state),
                None => missing(ui, view),
            });
            lanes::show(ui, view, timeline, &[Metric::Disk], 184.0);
            page(ui, |ui| {
                actions.extend(programs::show(ui, view, &mut state.programs));
                ui.add_space(space::LG);
                space_left(ui, view, all.get(shown), all.len());
            });
        });
    });
    actions
}

/// Says why there is no disk to show.
fn missing(ui: &mut Ui, view: &View<'_>) {
    let health = view.snapshot.disk_health.reading.reason();
    match health.or(view.snapshot.disk_activity.reading.reason()) {
        Some(reason) => explain(ui, view.palette, &explanation("disks", reason)),
        None => {
            ui.label("SlothBar found no disk.");
        }
    }
}

fn one(ui: &mut Ui, view: &View<'_>, entry: &Entry, state: &mut Disks) {
    let (palette, units) = (view.palette, view.settings.units);
    heading(ui, palette, &entry.name);
    if let Some(disk) = &entry.health {
        verdict(ui, view, disk);
        totals(ui, view, disk);
    } else if let Some(reason) = view.snapshot.disk_health.reading.reason() {
        explain(ui, palette, &explanation("The health of the disk", reason));
    }
    if let Some(activity) = &entry.activity {
        let mut facts = Facts::default();
        let rate = |rate: &f64| value::disk_rate(*rate, units);
        facts.add("Reads now", &activity.read_rate, rate);
        facts.add("Writes now", &activity.write_rate, rate);
        facts.add("Busy", &activity.busy_percent, |share| {
            format!("{share:.0}%")
        });
        facts.show(ui, view);
    }
    if let Some(disk) = &entry.health {
        details(ui, view, disk, &mut state.serial_shown);
        attributes(ui, view, disk);
    }
}

/// The status with its reasons and what to do about them.
fn verdict(ui: &mut Ui, view: &View<'_>, disk: &DiskHealth) {
    let palette = view.palette;
    let verdict = disk.verdict();
    match &verdict.status {
        Reading::Available(status) => {
            let color = match status {
                DiskStatus::Good => palette.ok,
                DiskStatus::Caution => palette.warning,
                DiskStatus::Bad => palette.critical,
            };
            let life = disk.life_left_percent.value();
            let label = match life {
                Some(left) => format!("Health: {}, {left}% life left", status.name()),
                None => format!("Health: {}", status.name()),
            };
            ui.label(
                RichText::new(label)
                    .font(data_strong(text::READING))
                    .color(color),
            );
            for finding in &verdict.findings {
                ui.add(egui::Label::new(&finding.text).wrap());
            }
            let advice = match status {
                DiskStatus::Good => None,
                DiskStatus::Caution => {
                    Some("Make sure that you have a backup, and look at this page again soon.")
                }
                DiskStatus::Bad => {
                    Some("Save your data to another disk now, and replace this one.")
                }
            };
            if let Some(advice) = advice {
                let advice = RichText::new(advice).strong().color(palette.text);
                ui.add(egui::Label::new(advice).wrap());
            }
        }
        Reading::Unavailable(_) if disk.kind == DiskKind::Virtual => {
            ui.label("This is a virtual disk, so it has no health of its own.");
        }
        Reading::Unavailable(reason) => {
            explain(ui, palette, &explanation("The health of this disk", reason));
        }
    }
    ui.add_space(space::MD);
}

/// What the disk has done since it was made.
fn totals(ui: &mut Ui, view: &View<'_>, disk: &DiskHealth) {
    let units = view.settings.units;
    let mut facts = Facts::default();
    facts.add("Total written (TBW)", &disk.written_bytes, |n| {
        units.bytes(*n)
    });
    facts.add("Total read", &disk.read_bytes, |n| units.bytes(*n));
    facts.add("Temperature", &disk.temperature_celsius, |heat| {
        units.temperature(*heat)
    });
    facts.add("Too hot from", &disk.temperature_limit_celsius, |heat| {
        units.temperature(*heat)
    });
    facts.add("Time switched on", &disk.power_on_hours, |hours| {
        value::duration(hours.saturating_mul(3600))
    });
    facts.add("Times switched on", &disk.power_cycles, ToString::to_string);
    facts.add(
        "Sudden power losses",
        &disk.unsafe_shutdowns,
        ToString::to_string,
    );
    facts.add("Reserve left", &disk.spare_percent, |n| format!("{n}%"));
    facts.add("Data errors", &disk.media_errors, ToString::to_string);
    if disk.kind == DiskKind::HardDisk {
        for (name, count) in [
            ("Replaced sectors", &disk.reallocated_sectors),
            ("Unreadable sectors", &disk.pending_sectors),
            ("Uncorrectable sectors", &disk.uncorrectable_sectors),
        ] {
            facts.add(name, count, ToString::to_string);
        }
    }
    if let Some(hours) = disk.hours_left() {
        let left = value::duration(hours.saturating_mul(3600));
        facts.known("Use left at this pace", left);
    }
    facts.show(ui, view);
}

fn details(ui: &mut Ui, view: &View<'_>, disk: &DiskHealth, serial_shown: &mut bool) {
    let units = view.settings.units;
    let mut facts = Facts::default();
    match disk.kind {
        DiskKind::Ssd => facts.known("Kind", "Solid-state disk"),
        DiskKind::HardDisk => facts.known("Kind", "Hard disk"),
        DiskKind::Virtual => facts.known("Kind", "Virtual disk"),
        DiskKind::Other => {}
    }
    facts.add("Connection", &disk.interface, |interface| {
        interface.name().to_owned()
    });
    facts.add("Size", &disk.capacity, |n| units.bytes(*n));
    facts.add("Speed", &disk.rotation_rpm, |rpm| format!("{rpm} rpm"));
    facts.add("Firmware", &disk.firmware, Clone::clone);
    if !disk.volumes.is_empty() {
        facts.known("Volumes", disk.volumes.join(" "));
    }
    let hides = view.settings.privacy_mode;
    if *serial_shown && !hides {
        facts.add("Serial number", &disk.serial, Clone::clone);
    }
    facts.show(ui, view);
    ui.horizontal(|ui| {
        if disk.serial.value().is_some() && !hides {
            let label = if *serial_shown {
                "Hide serial number"
            } else {
                "Show serial number"
            };
            if link(ui, view.palette, label).clicked() {
                *serial_shown = !*serial_shown;
            }
        }
        if button(ui, view.palette, "Copy details").clicked() {
            ui.ctx().copy_text(disk.describe(units));
        }
    });
    ui.add_space(space::LG);
}

/// Everything that the disk counts.
fn attributes(ui: &mut Ui, view: &View<'_>, disk: &DiskHealth) {
    const PLAIN: [Column; 2] = [column("Value", 200.0), column("Number", 130.0)];
    const RATED: [Column; 6] = [
        column("Value", 180.0),
        column("Number", 130.0),
        column("Rating", 60.0),
        column("Worst", 60.0),
        column("Limit", 60.0),
        column("ID", 40.0),
    ];
    if disk.attributes.is_empty() {
        return;
    }
    egui::CollapsingHeader::new("All values that the disk reports").show(ui, |ui| {
        let rated = disk.attributes.iter().any(|entry| entry.id.is_some());
        table::flush(ui, |ui| {
            if rated {
                table::header(ui, view.palette, &RATED, None);
            } else {
                table::header(ui, view.palette, &PLAIN, None);
            }
            for entry in &disk.attributes {
                let name = if entry.name.is_empty() {
                    "Known to the maker only".to_owned()
                } else {
                    entry.name.clone()
                };
                let raw = entry
                    .raw
                    .map_or_else(|| "Unit unknown".into(), |n| n.to_string());
                let part = |value: Option<u8>| value.map(|v| v.to_string()).unwrap_or_default();
                if rated {
                    let cells = [
                        name,
                        raw,
                        part(entry.value),
                        part(entry.worst),
                        part(entry.threshold),
                        part(entry.id),
                    ];
                    table::row(ui, view.palette, &RATED, &cells, RowStyle::default());
                } else {
                    let cells = [name, raw];
                    table::row(ui, view.palette, &PLAIN, &cells, RowStyle::default());
                }
            }
        });
    });
}

/// The free space on the volumes of the disk, or on all if it is not known where they are.
fn space_left(ui: &mut Ui, view: &View<'_>, entry: Option<&Entry>, disks: usize) {
    let (palette, units) = (view.palette, view.settings.units);
    heading(ui, palette, "Space");
    let own = entry
        .and_then(|entry| entry.health.as_ref())
        .map(|disk| disk.volumes.as_slice())
        .unwrap_or_default();
    let reading: &Reading<Arc<_>> = &view.snapshot.storage_capacity.reading;
    with(ui, view, "storage space", reading, |ui, view, sample| {
        let volumes: Vec<&Volume> = sample.volumes.iter().filter(|v| v.total > 0).collect();
        let on_this = |volume: &&&Volume| {
            let mount = volume.mount.trim_end_matches('\\');
            own.iter().any(|name| name.trim_end_matches('\\') == mount)
        };
        let here: Vec<&Volume> = volumes.iter().filter(on_this).copied().collect();
        let chosen = if here.is_empty() { &volumes } else { &here };
        if here.is_empty() && disks > 1 {
            ui.label(caption("The volumes of all disks.", palette));
        }
        let all: Vec<_> = chosen
            .iter()
            .map(|volume| {
                let used = volume.total.saturating_sub(volume.available);
                let share = (used as f64 / volume.total as f64 * 100.0) as f32;
                let note = format!(
                    "{} free of {}",
                    units.bytes(volume.available),
                    units.bytes(volume.total)
                );
                (volume.mount.clone(), Some(share), note)
            })
            .collect();
        meters(ui, view, palette.disk, &all);
    });
}
