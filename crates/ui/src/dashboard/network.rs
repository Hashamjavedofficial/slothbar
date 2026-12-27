//! Transfer rates, adapters, connections and internet quality.

use std::collections::HashMap;

use egui::{RichText, ScrollArea, Ui};
use slothbar_core::layout::Metric;
use slothbar_core::sample::{
    AdapterDetails, Connection, ConnectionState, InterfaceKind, InterfaceSample, OutageEnd,
    ProcessKey, QualitySample, TcpState, TransportProtocol,
};
use slothbar_core::{Reading, Topic, UnavailableKind};
use slothbar_theme::tokens::{space, text};
use slothbar_theme::{Icon, ui_medium};

use super::lanes::{self, Timeline};
use super::speed;
use crate::controls::{Explanation, button, caption, explain, explanation, heading, rule, toggle};
use crate::table::{self, Column, RowStyle, column};
use crate::window::{Page, Section};
use crate::{Action, View, value};

const ADAPTERS: [Column; 6] = [
    column("Adapter", 150.0),
    column("In total", 66.0),
    column("Down", 92.0),
    column("Up", 92.0),
    column("Link", 92.0),
    column("Signal", 62.0),
];
const CONNECTIONS: [Column; 5] = [
    column("Process", 120.0),
    column("Remote", 210.0),
    column("Local", 190.0),
    column("State", 84.0),
    column("Type", 44.0),
];
/// Shown in place of addresses and names in privacy mode.
pub const HIDDEN: &str = "Hidden";

/// What is unfolded on the page.
#[derive(Debug, Default)]
pub struct Network {
    /// Whether the connection list is open. It is only measured while it is.
    pub connections: bool,
    /// Whether every speed test is listed, and not only the latest ones.
    pub all_speed_tests: bool,
}

/// Draws the page. Returns another page to open, if the user asked for one.
pub fn show(
    ui: &mut Ui,
    view: &View<'_>,
    timeline: &mut Timeline,
    state: &mut Network,
    actions: &mut Vec<Action>,
) -> Option<Page> {
    let mut open = None;
    let palette = view.palette;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let mut metrics = vec![Metric::Download, Metric::Upload];
        if view.settings.quality.enabled && view.measures(Metric::Latency) {
            metrics.push(Metric::Latency);
        }
        let height = 34.0 + 110.0 * metrics.len() as f32;
        lanes::show(ui, view, timeline, &metrics, height);
        ui.add_space(space::MD);
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(space::LG as i8, 0))
            .show(ui, |ui| {
                if adapters(ui, view) {
                    open = Some(Page::Settings(Section::Network));
                }
                if view.host.topics.contains(&Topic::PublicAddress) {
                    section(ui, view, "Public address");
                    if public_address(ui, view) {
                        open = Some(Page::Settings(Section::Network));
                    }
                }
                if view.host.topics.contains(&Topic::Quality) {
                    section(ui, view, "Internet quality");
                    if quality(ui, view) {
                        open = Some(Page::Settings(Section::Network));
                    }
                }
                section(ui, view, "Internet speed");
                open = speed::show(ui, view, &mut state.all_speed_tests, actions).or(open);
                if view.host.topics.contains(&Topic::Connections) {
                    section(ui, view, "Connections");
                    toggle(
                        ui,
                        palette,
                        "Show open connections",
                        if state.connections {
                            "Hide the list"
                        } else {
                            "Show the list"
                        },
                        &mut state.connections,
                    );
                    if state.connections {
                        connections(ui, view);
                    }
                }
                ui.add_space(space::XL);
            });
    });
    open
}

fn section(ui: &mut Ui, view: &View<'_>, title: &str) {
    ui.add_space(space::LG);
    rule(ui, view.palette);
    ui.add_space(space::SM);
    heading(ui, view.palette, title);
}

/// A server to probe, with its operator where that is known.
#[must_use]
pub fn server_name(target: &str) -> String {
    let operator = match target {
        "1.1.1.1" => "Cloudflare",
        "8.8.8.8" => "Google",
        "9.9.9.9" => "Quad9",
        _ => return target.to_owned(),
    };
    format!("{operator} ({target})")
}

/// The servers to probe, in one line.
#[must_use]
pub fn server_names(targets: &[String]) -> String {
    let names: Vec<String> = targets.iter().map(|target| server_name(target)).collect();
    names.join(", ")
}

/// The name of an adapter with its kind, unless the name already says it.
#[must_use]
pub fn adapter_name(name: &str, kind: InterfaceKind) -> String {
    let kind = kind_name(kind);
    if name.to_lowercase().contains(&kind.to_lowercase()) {
        name.to_owned()
    } else {
        format!("{name}, {kind}")
    }
}

/// The name of an interface kind.
#[must_use]
pub const fn kind_name(kind: InterfaceKind) -> &'static str {
    match kind {
        InterfaceKind::Ethernet => "Ethernet",
        InterfaceKind::WiFi => "Wi-Fi",
        InterfaceKind::Mobile => "Mobile",
        InterfaceKind::Vpn => "VPN",
        InterfaceKind::Virtual => "Virtual",
        InterfaceKind::Loopback => "This computer",
        InterfaceKind::Unknown => "Unknown type",
    }
}

fn adapters(ui: &mut Ui, view: &View<'_>) -> bool {
    let (palette, units) = (view.palette, view.settings.units);
    heading(ui, palette, "Adapters");
    let network = match &view.snapshot.network.reading {
        Reading::Available(network) => network,
        Reading::Unavailable(reason) => {
            explain(ui, palette, &explanation("network activity", reason));
            return false;
        }
    };
    ui.label(caption(&network.selection.explanation, palette));
    let details: HashMap<_, &AdapterDetails> = view
        .snapshot
        .adapter_details
        .reading
        .value()
        .iter()
        .flat_map(|sample| &sample.adapters)
        .map(|adapter| (&adapter.id, adapter))
        .collect();

    table::flush(ui, |ui| {
        table::header(ui, palette, &ADAPTERS, None);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut interfaces: Vec<&InterfaceSample> = network.interfaces.iter().collect();
            let chosen =
                |interface: &InterfaceSample| network.selection.ids.contains(&interface.id);
            interfaces.sort_by_key(|interface| {
                (
                    !chosen(interface),
                    interface.connected.value() == Some(&false),
                    interface.name.to_lowercase(),
                )
            });
            for interface in interfaces {
                let detail = details.get(&interface.id);
                let offline = interface.connected.value() == Some(&false);
                let rate = interface.rate();
                let rate = rate.value().filter(|_| !offline);
                let link = detail.and_then(|detail| detail.link_speed.value());
                let signal = detail.and_then(|detail| detail.wifi_signal_percent.value());
                let cells = [
                    format!(
                        "{}{}",
                        adapter_name(&interface.name, interface.kind),
                        if offline { ", not connected" } else { "" }
                    ),
                    if chosen(interface) { "Yes" } else { "No" }.to_owned(),
                    rate.map(|rate| units.rate(rate.received))
                        .unwrap_or_default(),
                    rate.map(|rate| units.rate(rate.transmitted))
                        .unwrap_or_default(),
                    link.map(|link| units.rate(link.receive as f64 / 8.0))
                        .unwrap_or_default(),
                    signal
                        .map(|signal| format!("{signal}%"))
                        .unwrap_or_default(),
                ];
                let style = RowStyle {
                    quiet: !chosen(interface),
                    ..RowStyle::default()
                };
                table::row(ui, palette, &ADAPTERS, &cells, style);
            }
        });
    });
    ui.add_space(space::SM);
    let change = button(ui, palette, "Choose adapters").clicked();
    addresses(ui, view);
    change
}

/// Addresses of the adapters that are counted, unless privacy mode hides them.
fn addresses(ui: &mut Ui, view: &View<'_>) {
    let Some(sample) = view.snapshot.adapter_details.reading.value() else {
        return;
    };
    let chosen = view
        .snapshot
        .network
        .reading
        .value()
        .map(|n| &n.selection.ids);
    let hidden = view.settings.privacy_mode;
    let list = |values: Vec<String>| {
        if hidden {
            HIDDEN.to_owned()
        } else {
            values.join(", ")
        }
    };
    ui.add_space(space::SM);
    for adapter in &sample.adapters {
        if !chosen.is_some_and(|ids| ids.contains(&adapter.id)) {
            continue;
        }
        let mut facts = Vec::new();
        if let Some(name) = adapter.wifi_name.value() {
            facts.push(("Wi-Fi network", list(vec![name.clone()])));
        }
        if let Some(addresses) = adapter.addresses.value() {
            let addresses = addresses.iter().map(|entry| entry.address.to_string());
            facts.push(("Local address", list(addresses.collect())));
        }
        if let Some(gateways) = adapter.gateways.value().filter(|list| !list.is_empty()) {
            let gateways = gateways.iter().map(ToString::to_string).collect();
            facts.push(("Router", list(gateways)));
        }
        show_facts(ui, view, &adapter.name, &facts);
    }
    if let Some(servers) = sample.dns_servers.value().filter(|list| !list.is_empty()) {
        let servers = servers.iter().map(ToString::to_string).collect();
        show_facts(ui, view, "All adapters", &[("Name servers", list(servers))]);
    }
}

fn show_facts(ui: &mut Ui, view: &View<'_>, title: &str, facts: &[(&str, String)]) {
    if facts.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(title).font(ui_medium(text::TABLE)));
        for (name, value) in facts {
            ui.label(caption(*name, view.palette));
            ui.monospace(value);
        }
    });
}

/// The address that other computers see. Returns whether to open the settings.
fn public_address(ui: &mut Ui, view: &View<'_>) -> bool {
    let palette = view.palette;
    if !view.settings.public_address.enabled {
        let note = "This is the address that other computers see. A service on the internet has to tell it.";
        ui.add(egui::Label::new(caption(note, palette)).wrap());
        return button(ui, palette, "Set up the lookup").clicked();
    }
    let sample = match &view.snapshot.public_address.reading {
        Reading::Available(sample) => sample,
        Reading::Unavailable(reason) => {
            explain(ui, palette, &explanation("the public address", reason));
            return false;
        }
    };
    let hidden = view.settings.privacy_mode;
    let show = |address: String| if hidden { HIDDEN.to_owned() } else { address };
    let missing = |reason: &slothbar_core::Unavailable| {
        let detail = reason.detail.as_deref();
        detail.unwrap_or("Not available").to_owned()
    };
    let v4 = match &sample.v4 {
        Reading::Available(address) => show(address.to_string()),
        Reading::Unavailable(reason) => missing(reason),
    };
    let v6 = match &sample.v6 {
        Reading::Available(address) => show(address.to_string()),
        Reading::Unavailable(reason) => missing(reason),
    };
    show_facts(ui, view, "Yours", &[("IPv4", v4), ("IPv6", v6)]);
    let zone = &view.host.time_zone;
    let mut line = String::new();
    if let Some(at) = sample.checked_at {
        line = format!("Checked at {}.", value::time_of_day(at, zone, false));
    }
    if let Some(change) = &sample.change {
        let at = value::time_of_day(change.at, zone, false);
        let from = show(change.from.to_string());
        line.push_str(&format!(" It changed at {at}. Before, it was {from}."));
    }
    ui.add(egui::Label::new(caption(line.trim(), palette)).wrap());
    false
}

/// What a connection state means, in a few words.
#[must_use]
pub const fn state_text(state: ConnectionState) -> &'static str {
    match state {
        ConnectionState::Online => "Online",
        ConnectionState::LocalDown => "No local network",
        ConnectionState::GatewayUnreachable => "The router does not answer",
        ConnectionState::DnsFailure => "Names cannot be looked up",
        ConnectionState::EndpointFailure => "One target does not answer",
        ConnectionState::Offline => "Offline",
        ConnectionState::Uncertain => "Not certain",
    }
}

fn quality(ui: &mut Ui, view: &View<'_>) -> bool {
    let palette = view.palette;
    if !view.settings.quality.enabled {
        ui.label(caption(
            "Checks are off. They send small probes to servers that you choose.",
            palette,
        ));
        return button(ui, palette, "Set up checks").clicked();
    }
    match &view.snapshot.quality.reading {
        Reading::Available(sample) => measured_quality(ui, view, sample),
        Reading::Unavailable(reason) => {
            explain(ui, palette, &explanation("internet quality", reason));
        }
    }
    false
}

fn measured_quality(ui: &mut Ui, view: &View<'_>, sample: &QualitySample) {
    let palette = view.palette;
    let (symbol, ink) = match sample.state {
        ConnectionState::Online => (Icon::Check, palette.ok),
        ConnectionState::Uncertain => (Icon::Info, palette.info),
        _ => (Icon::Warning, palette.critical),
    };
    ui.horizontal(|ui| {
        let size = egui::Vec2::splat(16.0);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        slothbar_theme::icon(ui.painter(), symbol, rect.min, 16.0, ink);
        ui.strong(state_text(sample.state));
        ui.label(caption(&sample.explanation, palette));
    });
    let millis = |reading: &Reading<f64>| match reading {
        Reading::Available(value) => format!("{value:.0} ms"),
        Reading::Unavailable(_) => "not reported".to_owned(),
    };
    let loss = match &sample.loss_percent {
        Reading::Available(value) => format!("{value:.1}%"),
        Reading::Unavailable(_) => "not reported".to_owned(),
    };
    show_facts(
        ui,
        view,
        "Latest",
        &[
            ("Latency", millis(&sample.latency_millis)),
            ("Jitter", millis(&sample.jitter_millis)),
            ("Loss", loss),
            ("Name lookup", millis(&sample.dns_millis)),
            ("Router", millis(&sample.gateway_millis)),
        ],
    );
    if sample.outages.is_empty() {
        ui.label(caption("No outage since monitoring started", palette));
        return;
    }
    ui.add_space(space::SM);
    ui.strong("Outages");
    let zone = &view.host.time_zone;
    for outage in sample.outages.iter().rev().take(5) {
        let start = value::time_of_day(outage.started_at, zone, true);
        let length = u64::try_from((outage.until - outage.started_at) / 1000).unwrap_or(0);
        let end = match outage.end {
            OutageEnd::Ongoing => "and still going on".to_owned(),
            OutageEnd::Recovered => format!("for {}", value::duration(length)),
            OutageEnd::Unknown => format!("for at least {}", value::duration(length)),
        };
        ui.label(format!("{start} {end}. {}", state_text(outage.cause)));
    }
}

fn connections(ui: &mut Ui, view: &View<'_>) {
    const ROWS: usize = 200;
    let palette = view.palette;
    let table = match &view.snapshot.connections.reading {
        Reading::Available(table) => table,
        Reading::Unavailable(reason) => {
            explain(ui, palette, &explanation("the connection list", reason));
            return;
        }
    };
    let names: HashMap<ProcessKey, &str> = view
        .snapshot
        .processes
        .reading
        .value()
        .iter()
        .flat_map(|table| &table.processes)
        .map(|process| (process.key, &*process.name))
        .collect();
    let name = |connection: &Connection| {
        connection
            .process
            .map_or("Owner not reported", |key| {
                names.get(&key).copied().unwrap_or("Closed process")
            })
            .to_owned()
    };
    let mut open: Vec<(String, &Connection)> = table
        .connections
        .iter()
        .filter(|connection| connection.state.is_some_and(TcpState::is_open))
        .map(|connection| (name(connection), connection))
        .collect();
    open.sort_by_cached_key(|(name, connection)| (name.to_lowercase(), connection.remote));
    if open.is_empty() {
        let nothing = Explanation {
            icon: Icon::Info,
            title: "No open connection".to_owned(),
            detail: Some("The list fills in when a program connects.".to_owned()),
            recovery: None,
        };
        explain(ui, palette, &nothing);
        return;
    }
    let total = open.len();
    ui.label(caption(
        if total > ROWS {
            format!("First {ROWS} of {total} open TCP connections")
        } else {
            format!("{total} open TCP connections")
        },
        palette,
    ));
    table::flush(ui, |ui| {
        table::header(ui, palette, &CONNECTIONS, None);
        ui.spacing_mut().item_spacing.y = 0.0;
        let address = |address: Option<std::net::SocketAddr>| match address {
            Some(_) if view.settings.privacy_mode => HIDDEN.to_owned(),
            Some(address) => address.to_string(),
            None => String::new(),
        };
        for (name, connection) in open.into_iter().take(ROWS) {
            let state = match connection.state {
                Some(TcpState::Opening) => "Opening",
                Some(TcpState::Closing) => "Closing",
                _ => "Open",
            };
            let protocol = match connection.protocol {
                TransportProtocol::Tcp => "TCP",
                TransportProtocol::Udp => "UDP",
            };
            let cells = [
                name,
                address(connection.remote),
                address(Some(connection.local)),
                state.to_owned(),
                protocol.to_owned(),
            ];
            table::row(ui, palette, &CONNECTIONS, &cells, RowStyle::default());
        }
    });
}

/// Topics that the page needs.
#[must_use]
pub fn topics(state: &Network) -> Vec<Topic> {
    let mut topics = vec![
        Topic::Network,
        Topic::AdapterDetails,
        Topic::Quality,
        Topic::PublicAddress,
    ];
    if state.connections {
        topics.extend([Topic::Connections, Topic::Processes]);
    }
    topics
}

/// Whether a reading is missing for good on this computer.
#[must_use]
pub fn unsupported<T>(reading: &Reading<T>) -> bool {
    reading
        .reason()
        .is_some_and(|reason| reason.kind == UnavailableKind::Unsupported)
}
