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
use crate::records::{Question, Reply};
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
    serial_for: Option<SourceId>,
    history_open: bool,
}

impl Disks {
    /// What the page wants to know from saved history.
    #[must_use]
    pub fn questions(&self) -> Vec<Question> {
        self.programs
            .question()
            .into_iter()
            .chain(self.history_open.then_some(Question::DiskHistory))
            .collect()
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
        if disk.cached {
            ui.label(caption(
                "No new reading. The disk is asleep or its power state is unknown.",
                palette,
            ));
        }
        if let Some(at) = disk.reported_at {
            ui.label(caption(
                format!("Last system report • {}", when(at)),
                palette,
            ));
        }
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
        let mut shown = state.serial_for.as_ref() == Some(&disk.id) && !view.settings.privacy_mode;
        details(ui, view, disk, &mut shown);
        state.serial_for = shown.then(|| disk.id.clone());
        let title = if state.history_open {
            "Hide health history"
        } else {
            "Show health history"
        };
        if button(ui, palette, title).clicked() {
            state.history_open = !state.history_open;
        }
        if state.history_open {
            history(ui, view, disk);
        }
        ui.add_space(space::SM);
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
        format!("{hours} h")
    });
    facts.add("Times switched on", &disk.power_cycles, ToString::to_string);
    facts.add(
        "Sudden power losses",
        &disk.unsafe_shutdowns,
        ToString::to_string,
    );
    facts.add("Reserve left", &disk.spare_percent, |n| format!("{n}%"));
    facts.add("Reserve threshold", &disk.spare_threshold_percent, |n| {
        format!("{n}%")
    });
    facts.add("Data errors", &disk.media_errors, ToString::to_string);
    for (name, count) in [
        ("Replaced sectors", &disk.reallocated_sectors),
        ("Unreadable sectors", &disk.pending_sectors),
        ("Uncorrectable sectors", &disk.uncorrectable_sectors),
    ] {
        facts.add(name, count, ToString::to_string);
    }
    if disk.verdict().status.value().is_none() {
        facts.add("Rated life left", &disk.life_left_percent, |n| {
            format!("{n}%")
        });
    }
    let mut absent = Vec::new();
    for (field, reason) in [
        ("Life left", disk.life_left_percent.reason()),
        ("TBW", disk.written_bytes.reason()),
        ("Total read", disk.read_bytes.reason()),
        ("Temperature", disk.temperature_celsius.reason()),
        ("Power-on hours", disk.power_on_hours.reason()),
        ("Power cycles", disk.power_cycles.reason()),
        ("Firmware", disk.firmware.reason()),
        ("Capacity", disk.capacity.reason()),
        ("Interface", disk.interface.reason()),
        ("Serial number", disk.serial.reason()),
    ] {
        if let Some(reason) = reason {
            let why = reason
                .detail
                .as_deref()
                .unwrap_or("The device or driver did not report this value");
            absent.push((field, why));
        }
    }
    if !absent.is_empty() {
        egui::CollapsingHeader::new(format!("Unavailable readings ({})", absent.len())).show(
            ui,
            |ui| {
                for (field, why) in absent {
                    ui.label(format!("{field} — {why}"));
                }
            },
        );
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
        if rated {
            ui.label(caption("SMART raw numbers use the maker’s units. A dash means that the driver did not supply a rating or limit.",view.palette));
        }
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
                let part = |value: Option<u8>| value.map_or_else(||"–".into(),|v|v.to_string());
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

fn when(at: i64) -> String {
    jiff::Timestamp::from_millisecond(at).map_or_else(
        |_| "Unknown date".into(),
        |t| t.strftime("%Y-%m-%d %H:%M UTC").to_string(),
    )
}

/// Each column is one day. Leave a gap where there was no measurement.
fn history(ui: &mut Ui, view: &View<'_>, disk: &DiskHealth) {
    use egui::{Sense, Stroke, pos2, vec2};
    const DAY: i64 = 86_400_000;
    let palette = view.palette;
    ui.add_space(space::MD);
    heading(ui, palette, "Health history");
    if !view.settings.usage.record_metrics {
        ui.label("Recording and disk warnings are off. Turn them on in History settings.");
    }
    let saved = match view.records.get(&Question::DiskHistory) {
        Some(Ok(Reply::DiskHistory(data))) => data,
        Some(Err(error)) => {
            ui.label(format!("Cannot read health history ({error})"));
            return;
        }
        _ => {
            ui.label("Loading health history…");
            return;
        }
    };
    let days: Vec<_> = saved.days.iter().filter(|d| d.id == disk.id).collect();
    if days.is_empty() {
        ui.label(caption(
            "No saved readings for this disk in the last 90 days.",
            palette,
        ));
        return;
    }
    ui.label(caption(
        "Last 90 days in UTC • Last reading each day • Gaps mean no reading",
        palette,
    ));
    ui.horizontal_wrapped(|ui| {
        for (text, color) in [
            ("Good", palette.ok),
            ("Caution", palette.warning),
            ("Bad", palette.critical),
            ("Unknown", palette.text_secondary),
            ("Life left (0–100%)", palette.disk),
        ] {
            ui.colored_label(color, text);
        }
    });
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 104.0), Sense::hover());
    let draw = ui.painter_at(rect);
    draw.rect_filled(rect, 4.0, palette.window);
    let today = view.now.unix_millis.div_euclid(DAY);
    let width = rect.width() / 90.0;
    let top = rect.top() + 6.0;
    let bottom = rect.bottom() - 20.0;
    for y in [top, (top + bottom) / 2.0, bottom] {
        draw.hline(
            rect.x_range(),
            y,
            Stroke::new(1.0, palette.text_secondary.gamma_multiply(0.22)),
        );
    }
    let mut last = None;
    let mut selected = days[days.len() - 1];
    for day in days {
        let n = day.at.div_euclid(DAY);
        let x = rect.right() - ((today - n) as f32 + 0.5) * width;
        let color = match day.status {
            Some(DiskStatus::Good) => palette.ok,
            Some(DiskStatus::Caution) => palette.warning,
            Some(DiskStatus::Bad) => palette.critical,
            None => palette.text_secondary,
        };
        draw.rect_filled(
            egui::Rect::from_center_size(
                pos2(x, rect.bottom() - 9.0),
                vec2((width - 1.0).max(1.0), 9.0),
            ),
            1.0,
            color,
        );
        if let Some(life) = day.life {
            let point = pos2(x, bottom - (bottom - top) * f32::from(life) / 100.0);
            if let Some((prev, p)) = last
                && prev == n - 1
            {
                draw.line_segment([p, point], Stroke::new(1.6, palette.disk));
            }
            draw.circle_filled(point, 2.4, palette.disk);
            last = Some((n, point));
        }
        if response
            .hover_pos()
            .is_some_and(|p| (p.x - x).abs() <= width / 2.0)
        {
            selected = day;
            draw.vline(x, rect.y_range(), Stroke::new(1.0, palette.text_secondary));
        }
    }
    let mut line = vec![
        when(selected.at),
        selected
            .status
            .map_or("Unknown", DiskStatus::name)
            .to_owned(),
    ];
    line.extend(selected.life.map(|n| format!("{n}% life left")));
    line.extend(
        selected
            .temperature
            .map(|n| view.settings.units.temperature(n)),
    );
    line.extend(
        selected
            .written
            .map(|n| format!("{} written", view.settings.units.bytes(n))),
    );
    ui.label(line.join("  ·  "));
    egui::CollapsingHeader::new("Changes in error counts").show(ui, |ui| {
        let changes: Vec<_> = saved
            .changes
            .iter()
            .filter(|row| row.id == disk.id)
            .collect();
        if changes.is_empty() {
            ui.label("No changes recorded in this period.");
        }
        ScrollArea::vertical()
            .id_salt("disk-errors")
            .max_height(210.0)
            .show(ui, |ui| {
                for c in changes {
                    ui.label(format!(
                        "{}  ·  {}  {} → {}",
                        when(c.at),
                        c.counter,
                        c.before,
                        c.after
                    ));
                }
            });
    });
    ui.add_space(space::MD);
}
