//! Which adapters are counted, and the internet quality checks.

use egui::Ui;
use slothbar_core::Topic;
use slothbar_core::settings::{
    InterfaceSelection, ProbeTarget, PublicAddressSettings, QualitySettings, Settings,
    SpeedTestServer, SpeedTestSettings,
};
use slothbar_core::source::SourceId;
use slothbar_theme::tokens::space;

use super::plans::optional_amount;
use super::{profiles, section};
use crate::View;
use crate::controls::{button, caption, choice, field, note_below, option_row, show_focus};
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

/// What is typed or waiting for an answer on this page.
#[derive(Debug, Default)]
pub(super) struct State {
    new_target: String,
    /// The address of the user's own speed test server. It is contacted only once it is used, and
    /// not while it is half typed.
    speed_server: Option<String>,
    /// The services for the public address, IPv4 and IPv6, while they are edited.
    address_services: Option<[String; 2]>,
    /// Whether to ask before results are published by Measurement Lab.
    publish: bool,
}

/// Who takes part in a speed test, without the address.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Server {
    Nobody,
    MLab,
    Own,
}

pub(super) fn show(ui: &mut Ui, view: &View<'_>, state: &mut State, settings: &mut Settings) {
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
        quality(ui, view, &mut state.new_target, &mut settings.quality);
    }
    section(ui, view, "Speed tests");
    speed_test(ui, view, state, &mut settings.speed_test);
    section(ui, view, "Internet plan");
    let note = "The speeds that your provider promises. Speed tests are compared with them.";
    ui.label(caption(note, palette));
    ui.add_space(space::SM);
    let plan = &mut settings.internet_plan;
    for (name, speed) in [
        ("Download", &mut plan.download),
        ("Upload", &mut plan.upload),
    ] {
        field(ui, palette, name, |ui| {
            let name = format!("{name} speed of the plan");
            optional_amount(ui, view, &name, speed, (1e6, " Mbps"), "Not entered");
        });
    }
    section(ui, view, "Addresses and names");
    if view.host.topics.contains(&Topic::PublicAddress) {
        let services = &settings.public_address;
        let note = format!(
            "Shows the address that other computers see. SlothBar asks {} when the network changes and every 30 minutes. That service sees your address, as any server does.",
            address_services(services)
        );
        let on = &mut settings.public_address.enabled;
        option_row(ui, palette, "Look up my public address", &note, on);
        choose_services(ui, view, state, &mut settings.public_address);
    }
    option_row(
        ui,
        palette,
        "Show the name of the Wi-Fi network",
        "The name can reveal where you are, and is never saved. Only Windows tells it so far.",
        &mut settings.wifi_name,
    );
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

/// The services that tell the public address, by their host names.
pub(super) fn address_services(settings: &PublicAddressSettings) -> String {
    let host = |url: &str| {
        let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
        rest.split(['/', '?', '#'])
            .next()
            .unwrap_or(rest)
            .to_owned()
    };
    let hosts: Vec<String> = [&settings.v4_url, &settings.v6_url]
        .into_iter()
        .filter(|url| !url.is_empty())
        .map(|url| host(url))
        .collect();
    hosts.join(" and ")
}

/// Lets the user name other services for the public address. They are used only after a click.
fn choose_services(
    ui: &mut Ui,
    view: &View<'_>,
    state: &mut State,
    settings: &mut PublicAddressSettings,
) {
    let palette = view.palette;
    let Some(typed) = &mut state.address_services else {
        ui.horizontal_wrapped(|ui| {
            if button(ui, palette, "Choose another service").clicked() {
                let current = [&settings.v4_url, &settings.v6_url];
                state.address_services = Some(current.map(Clone::clone));
            }
            let default = PublicAddressSettings {
                enabled: settings.enabled,
                ..PublicAddressSettings::default()
            };
            if *settings != default && button(ui, palette, "Use ipify again").clicked() {
                *settings = default;
            }
        });
        ui.add_space(space::MD);
        return;
    };
    let note = "Each service must answer with the address and nothing else, over an encrypted connection. Leave IPv6 empty to skip it.";
    ui.add(egui::Label::new(caption(note, palette)).wrap());
    ui.add_space(space::SM);
    for (name, address) in ["IPv4", "IPv6"].into_iter().zip(typed.iter_mut()) {
        field(ui, palette, name, |ui| {
            let edit = egui::TextEdit::singleline(address).desired_width(240.0);
            let edit = ui.add(edit);
            show_focus(ui, &edit, palette);
            let _ = edit.accessible_name(format!("Service for the {name} address"));
        });
    }
    let [v4, v6] = [&typed[0], &typed[1]].map(|address| address.trim().to_owned());
    let valid = |address: &str| {
        let host = address.strip_prefix("https://");
        host.is_some_and(|host| !host.is_empty() && !host.starts_with('/') && !host.contains('@'))
    };
    let usable = valid(&v4) && (v6.is_empty() || valid(&v6));
    ui.horizontal_wrapped(|ui| {
        let use_them = ui.add_enabled_ui(usable, |ui| {
            button(ui, palette, "Use these services").clicked()
        });
        let cancel = button(ui, palette, "Cancel").clicked();
        if !usable {
            ui.label(caption("Write the whole address, with https://", palette));
        }
        if use_them.inner {
            (settings.v4_url, settings.v6_url) = (v4, v6);
        }
        if use_them.inner || cancel {
            state.address_services = None;
        }
    });
    ui.add_space(space::MD);
}

fn speed_test(ui: &mut Ui, view: &View<'_>, state: &mut State, settings: &mut SpeedTestSettings) {
    let palette = view.palette;
    let used = match &settings.server {
        None => Server::Nobody,
        Some(SpeedTestServer::MLab) => Server::MLab,
        Some(SpeedTestServer::LibreSpeed(_)) => Server::Own,
    };
    let mut chosen = if state.speed_server.is_some() {
        Server::Own
    } else {
        used
    };
    let before = chosen;
    for (option, name, note) in [
        (Server::Nobody, "No speed tests", ""),
        (
            Server::MLab,
            "Measurement Lab",
            "A public research project with servers around the world. It publishes every result together with your public IP address.",
        ),
        (
            Server::Own,
            "A LibreSpeed server",
            "A server that you or someone you trust runs. SlothBar does not send it the results.",
        ),
    ] {
        let radio = ui.radio_value(&mut chosen, option, name);
        show_focus(ui, &radio, palette);
        if !note.is_empty() {
            note_below(ui, palette, note);
        }
        if option == Server::MLab {
            ui.horizontal(|ui| {
                ui.add_space(ui.spacing().icon_width);
                let policy = "https://www.measurementlab.net/privacy/";
                ui.hyperlink_to("Privacy policy of Measurement Lab", policy);
            });
        }
    }
    if chosen != before {
        state.speed_server = None;
        match chosen {
            Server::Nobody => settings.server = None,
            Server::MLab => state.publish = true,
            Server::Own => state.speed_server = Some(String::new()),
        }
    }
    if state.publish {
        let question = "Let Measurement Lab publish your results?";
        let detail = "Each test sends it your public IP address, SlothBar's name and version, and the results. It publishes all of that for anyone to see, and SlothBar cannot take it back.";
        if let Some(agreed) = profiles::confirm(ui, view, question, detail, "Agree and use it") {
            if agreed {
                settings.server = Some(SpeedTestServer::MLab);
            }
            state.publish = false;
        }
    }
    own_server(ui, view, state, settings);
    if settings.server.is_none() {
        return;
    }
    ui.add_space(space::SM);
    field(ui, palette, "Automatic tests", |ui| {
        let options = [
            (0, "None".to_owned()),
            (1, "Once a day".to_owned()),
            (2, "Twice a day".to_owned()),
            (3, "3 times a day".to_owned()),
            (4, "4 times a day".to_owned()),
        ];
        choice(
            ui,
            palette,
            "Automatic tests",
            &options,
            &mut settings.per_day,
        );
    });
    field(ui, palette, "Data per test", |ui| {
        let limit = egui::DragValue::new(&mut settings.limit_megabytes)
            .range(SpeedTestSettings::LIMIT_RANGE)
            .speed(10)
            .prefix("at most ")
            .suffix(" MB");
        let limit = ui.add(limit);
        show_focus(ui, &limit, palette);
        let _ = limit.accessible_name("Most data per test, in megabytes");
    });
    if settings.per_day > 0 {
        let most = settings.most_monthly_megabytes().saturating_mul(1_000_000);
        let note = format!(
            "Automatic tests run at random times and use up to {} in 30 days. On Windows they are left out on metered connections. On Linux and macOS SlothBar cannot tell, so choose none there if you pay by volume.",
            view.settings.units.bytes(most)
        );
        ui.add(egui::Label::new(caption(note, palette)).wrap());
    }
}

/// The address of the user's own server, which is used only after a click.
fn own_server(ui: &mut Ui, view: &View<'_>, state: &mut State, settings: &mut SpeedTestSettings) {
    let palette = view.palette;
    let used = match &settings.server {
        Some(SpeedTestServer::LibreSpeed(address)) => Some(address.clone()),
        _ => None,
    };
    if used.is_none() && state.speed_server.is_none() {
        return;
    }
    let mut typed = state
        .speed_server
        .clone()
        .or_else(|| used.clone())
        .unwrap_or_default();
    ui.add_space(space::SM);
    ui.horizontal_wrapped(|ui| {
        let edit = egui::TextEdit::singleline(&mut typed)
            .hint_text("https://speed.example.com/")
            .desired_width(240.0);
        let edit = ui.add(edit);
        show_focus(ui, &edit, palette);
        let _ = edit.accessible_name("Address of the LibreSpeed server");
        let address = typed.trim().to_owned();
        let changed = used.as_ref() != Some(&address);
        state.speed_server = changed.then(|| typed.clone());
        let host = address
            .strip_prefix("https://")
            .or_else(|| address.strip_prefix("http://"));
        let valid = host.is_some_and(|host| !host.is_empty() && !host.starts_with('/'));
        let use_it = ui.add_enabled_ui(changed && valid, |ui| {
            button(ui, palette, "Use this server").clicked()
        });
        if use_it.inner {
            settings.server = Some(SpeedTestServer::LibreSpeed(address));
            state.speed_server = None;
        } else if changed && !valid {
            ui.label(caption("Write the whole address, with https://", palette));
        } else if changed {
            ui.label(caption("Not used yet", palette));
        }
    });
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
