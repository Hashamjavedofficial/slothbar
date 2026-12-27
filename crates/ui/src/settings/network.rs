//! Which adapters are counted, and the internet quality checks.

use egui::Ui;
use slothbar_core::Topic;
use slothbar_core::settings::{InterfaceSelection, ProbeTarget, QualitySettings, Settings};
use slothbar_core::source::SourceId;
use slothbar_theme::tokens::space;

use super::section;
use crate::View;
use crate::controls::{button, caption, option_row, show_focus};
pub(super) use crate::dashboard::network::server_names;
use crate::dashboard::network::{adapter_name, server_name};

/// The kinds of selection, without the adapters that some of them hold.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Automatic,
    Physical,
    Only,
    Except,
}

pub(super) fn show(ui: &mut Ui, view: &View<'_>, new_target: &mut String, settings: &mut Settings) {
    let palette = view.palette;
    ui.label("Adapters in the total speed");
    ui.add_space(space::SM);
    let mode = match &settings.network {
        InterfaceSelection::Automatic => Mode::Automatic,
        InterfaceSelection::Physical => Mode::Physical,
        InterfaceSelection::Only(_) => Mode::Only,
        InterfaceSelection::Except(_) => Mode::Except,
    };
    let sample = view.snapshot.network.reading.value();
    let mut chosen = mode;
    for (option, name) in [
        (Mode::Automatic, "Choose automatically"),
        (Mode::Physical, "All physical adapters"),
        (Mode::Only, "Only the ones ticked below"),
        (Mode::Except, "Automatically, without the ones ticked below"),
    ] {
        let response = ui.radio_value(&mut chosen, option, name);
        show_focus(ui, &response, palette);
    }
    if chosen != mode {
        settings.network = match chosen {
            Mode::Automatic => InterfaceSelection::Automatic,
            Mode::Physical => InterfaceSelection::Physical,
            // Start from what is counted now, so that the total does not disappear.
            Mode::Only => InterfaceSelection::Only(
                sample.map_or_else(Vec::new, |sample| sample.selection.ids.clone()),
            ),
            Mode::Except => InterfaceSelection::Except(Vec::new()),
        };
    }
    if let InterfaceSelection::Only(ids) | InterfaceSelection::Except(ids) = &mut settings.network {
        ui.add_space(space::SM);
        adapters(ui, view, ids);
        if ids.is_empty() && chosen == Mode::Only {
            let note = "Tick at least one adapter, or no speed can be shown.";
            ui.label(caption(note, palette).color(palette.warning));
        }
    }
    if view.host.topics.contains(&Topic::Quality) {
        section(ui, view, "Internet quality");
        quality(ui, view, new_target, &mut settings.quality);
    }
}

pub(super) fn adapters(ui: &mut Ui, view: &View<'_>, ids: &mut Vec<SourceId>) {
    let sample = view.snapshot.network.reading.value();
    let interfaces = sample.map_or(&[][..], |sample| sample.interfaces.as_slice());
    for interface in interfaces {
        let mut on = ids.contains(&interface.id);
        let name = adapter_name(&interface.name, interface.kind);
        let response = ui.checkbox(&mut on, name);
        show_focus(ui, &response, view.palette);
        if response.changed() {
            if on {
                ids.push(interface.id.clone());
            } else {
                ids.retain(|id| *id != interface.id);
            }
        }
    }
    let present = |id: &SourceId| interfaces.iter().any(|interface| interface.id == *id);
    let absent = ids.iter().filter(|id| !present(id)).count();
    if absent > 0 {
        ui.horizontal(|ui| {
            let what = if absent == 1 {
                "adapter is"
            } else {
                "adapters are"
            };
            let note = format!("{absent} chosen {what} not connected now");
            ui.label(caption(note, view.palette));
            if button(ui, view.palette, "Forget").clicked() {
                ids.retain(present);
            }
        });
    }
}

fn quality(ui: &mut Ui, view: &View<'_>, new_target: &mut String, quality: &mut QualitySettings) {
    let palette = view.palette;
    option_row(
        ui,
        palette,
        "Check internet quality",
        "Sends small probes to the servers below to measure latency, loss and outages. They see your public address, as any server does.",
        &mut quality.enabled,
    );
    ui.hyperlink_to(
        "What is sent, and how often",
        format!("{}/blob/main/SECURITY.md", super::REPOSITORY),
    );
    ui.add_space(space::SM);
    ui.label("Servers");
    let mut removed = None;
    for (index, target) in quality.targets.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.monospace(server_name(target));
            let remove = button(ui, palette, "Remove");
            if remove.accessible_name(format!("Remove {target}")).clicked() {
                removed = Some(index);
            }
        });
    }
    if let Some(index) = removed {
        quality.targets.remove(index);
    }
    if quality.targets.len() < QualitySettings::MAX_TARGETS {
        add_target(ui, view, new_target, &mut quality.targets);
    }
    if quality.targets.len() < 2 {
        let note = "Use at least two. With one server, SlothBar cannot tell an outage from a problem at that server.";
        ui.add(egui::Label::new(caption(note, palette)).wrap());
    }
    if !quality.dns_name.is_empty() {
        ui.add_space(space::SM);
        let note = format!("Name lookups are timed with {}.", quality.dns_name);
        ui.label(caption(note, palette));
    }
}

fn add_target(ui: &mut Ui, view: &View<'_>, new_target: &mut String, targets: &mut Vec<String>) {
    let palette = view.palette;
    ui.horizontal(|ui| {
        let edit = ui.add(
            egui::TextEdit::singleline(new_target)
                .hint_text("Address or name")
                .desired_width(200.0),
        );
        show_focus(ui, &edit, palette);
        let _ = edit.accessible_name("New server");
        let entry = new_target.trim().to_owned();
        let valid = entry.parse::<ProbeTarget>().is_ok();
        let known = targets.contains(&entry);
        let add = ui.add_enabled_ui(valid && !known, |ui| button(ui, palette, "Add").clicked());
        if add.inner {
            targets.push(entry);
            new_target.clear();
        } else if known {
            ui.label(caption("Already in the list", palette));
        } else if !valid && !entry.is_empty() {
            let problem = "Not a server address";
            ui.label(caption(problem, palette).color(palette.warning));
        }
    });
}
