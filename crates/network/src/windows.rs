//! Interfaces, addresses and sockets on Windows.

use std::collections::HashMap;
use std::io;
use std::net::{IpAddr, SocketAddr};

use slothbar_core::sample::{
    AdapterAddress, AdapterDetails, AdapterDetailsSample, InterfaceKind, LinkSpeed, ProcessKey,
    TcpState, TransportProtocol,
};
use slothbar_core::{CollectorError, Reading, SourceId, Unavailable, UnavailableKind};
use slothbar_native::network::{self as native, Adapter, DefaultRoute, Interface};
use slothbar_native::processes::ProcessList;
use slothbar_native::wifi;

use crate::classify::{IF_TYPE_LOOPBACK, WindowsFacts, classify_windows};
use crate::connections::Socket;
use crate::details::LinkState;
use crate::{InterfaceCounters, InterfaceSource};

/// Reads this computer's interfaces, with counters that are 64 bits wide.
#[derive(Default)]
pub struct SystemInterfaces(());

impl InterfaceSource for SystemInterfaces {
    fn read(&mut self) -> Result<Vec<InterfaceCounters>, CollectorError> {
        // Without routes the selection falls back to every physical adapter.
        let routes = native::default_routes().ok();
        Ok(interfaces()?
            .map(|interface| InterfaceCounters {
                id: identity(&interface),
                kind: kind(&interface),
                connected: Reading::Available(interface.up),
                default_route: routes
                    .as_ref()
                    .map(|routes| routes.iter().any(|route| route.luid == interface.luid)),
                name: interface.alias,
                received: interface.received,
                transmitted: interface.transmitted,
            })
            .collect())
    }
}

fn failure(error: &io::Error, what: &str) -> CollectorError {
    match error.kind() {
        io::ErrorKind::PermissionDenied => CollectorError::PermissionDenied(what.to_owned()),
        io::ErrorKind::Unsupported => CollectorError::Unsupported(what.to_owned()),
        _ => CollectorError::Failed(format!(
            "Could not read {what} (Windows error {})",
            error.raw_os_error().unwrap_or_default()
        )),
    }
}

/// Leaves out filter layers, which repeat an adapter's counters, and entries no user would know.
fn interfaces() -> Result<impl Iterator<Item = Interface>, CollectorError> {
    let all = native::interfaces().map_err(|error| failure(&error, "network adapters"))?;
    Ok(all.into_iter().filter(|interface| {
        !interface.filter
            && !interface.description.starts_with("WAN Miniport")
            && !interface.description.starts_with("Microsoft Kernel Debug")
    }))
}

/// Windows keeps the identifier through renames and restarts, and gives a replacement a new one.
fn identity(interface: &Interface) -> SourceId {
    SourceId::from_parts("net", &[&interface.guid])
}

fn kind(interface: &Interface) -> InterfaceKind {
    classify_windows(&WindowsFacts {
        interface_type: interface.interface_type,
        physical_medium: interface.physical_medium,
        hardware: interface.hardware,
        name: &interface.alias,
        description: &interface.description,
    })
}

/// The adapter's cheapest default route and its total cost.
fn best_route<'a>(
    adapter: &Adapter,
    routes: &'a [DefaultRoute],
) -> Option<(u64, &'a DefaultRoute)> {
    routes
        .iter()
        .filter(|route| route.luid == adapter.luid && adapter.up)
        .map(|route| {
            let own = if route.v4 {
                adapter.metric_v4
            } else {
                adapter.metric_v6
            };
            (u64::from(route.metric) + u64::from(own), route)
        })
        .min_by_key(|(cost, route)| (*cost, !route.v4))
}

/// Lists adapters the way Windows prefers them, by the cost of their default route.
fn adapters(routes: &[DefaultRoute]) -> Result<Vec<Adapter>, CollectorError> {
    let mut adapters = native::adapters().map_err(|error| failure(&error, "network addresses"))?;
    adapters.sort_by_key(|adapter| best_route(adapter, routes).map_or(u64::MAX, |(cost, _)| cost));
    Ok(adapters)
}

fn dns_servers(adapters: &[Adapter]) -> Vec<SocketAddr> {
    // Windows still lists these retired addresses on adapters without a name server.
    let placeholder = |address: &SocketAddr| matches!(address.ip(), IpAddr::V6(ip) if ip.segments()[..3] == [0xfec0, 0, 0]);
    let mut servers: Vec<SocketAddr> = Vec::new();
    for server in adapters
        .iter()
        .filter(|adapter| adapter.up)
        .flat_map(|adapter| &adapter.dns_servers)
    {
        let mut server = *server;
        server.set_port(53);
        if !placeholder(&server) && !servers.contains(&server) {
            servers.push(server);
        }
    }
    servers
}

/// Whether Windows treats the connection as metered, or `None` if unknown.
pub(crate) fn metered() -> Option<bool> {
    wifi::metered().ok().flatten()
}

fn wifi_signal(guid: &[u8; 16], up: bool) -> Reading<u8> {
    if !up {
        return Unavailable::new(UnavailableKind::Disconnected).into();
    }
    match wifi::signal_dbm(guid) {
        Ok(level) => Reading::Available((2 * (level + 100)).clamp(0, 100) as u8),
        Err(error) => Unavailable::from(failure(&error, "the Wi-Fi signal")).into(),
    }
}

/// Windows documents this as the way to read the name without location access. It stays the user's
/// choice, because the name itself can reveal a place.
fn wifi_name(guid: &[u8; 16], up: bool, wanted: bool) -> Reading<String> {
    if !wanted {
        return Unavailable::new(UnavailableKind::Disabled)
            .with_detail(
                "The Wi-Fi name can reveal where you are, so it is off until you turn it on",
            )
            .into();
    }
    if !up {
        return Unavailable::new(UnavailableKind::Disconnected).into();
    }
    match wifi::connected_name(guid) {
        Ok(Some(name)) => Reading::Available(name),
        Ok(None) => Unavailable::new(UnavailableKind::Unsupported)
            .with_detail("Windows does not report the name of this network")
            .into(),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            Unavailable::new(UnavailableKind::PermissionDenied)
                .with_detail("Windows did not allow SlothBar to read the Wi-Fi name")
                .with_recovery("Allow it in Windows Settings, Privacy & security, Location")
                .into()
        }
        Err(error) => Unavailable::from(failure(&error, "the Wi-Fi name")).into(),
    }
}

pub(crate) fn read_details(show_wifi_name: bool) -> Result<AdapterDetailsSample, CollectorError> {
    let addressed = adapters(&native::default_routes().unwrap_or_default())?;
    let adapters = interfaces()?
        .map(|interface| {
            let adapter = addressed
                .iter()
                .find(|adapter| adapter.luid == interface.luid);
            let kind = kind(&interface);
            let (wifi_signal_percent, wifi_name) = if kind == InterfaceKind::WiFi {
                (
                    wifi_signal(&interface.guid, interface.up),
                    wifi_name(&interface.guid, interface.up, show_wifi_name),
                )
            } else {
                (Reading::unsupported(), Reading::unsupported())
            };
            let speed = match (interface.receive_speed, interface.transmit_speed) {
                (Some(receive), Some(transmit)) if interface.up => {
                    Some(LinkSpeed { receive, transmit })
                }
                _ => None,
            };
            AdapterDetails {
                id: identity(&interface),
                kind,
                connected: Reading::Available(interface.up),
                addresses: Reading::Available(adapter.map_or_else(Vec::new, |adapter| {
                    adapter
                        .addresses
                        .iter()
                        .map(|(address, prefix)| AdapterAddress {
                            address: *address,
                            prefix: *prefix,
                        })
                        .collect()
                })),
                gateways: Reading::Available(
                    adapter.map_or_else(Vec::new, |adapter| adapter.gateways.clone()),
                ),
                link_speed: Reading::from_option(speed),
                wifi_signal_percent,
                wifi_name,
                name: interface.alias,
                description: Reading::Available(interface.description),
            }
        })
        .collect();
    let servers = dns_servers(&addressed);
    Ok(AdapterDetailsSample {
        adapters,
        dns_servers: Reading::Available(servers.iter().map(SocketAddr::ip).collect()),
    })
}

pub(crate) fn link_state() -> Result<LinkState, CollectorError> {
    let routes = native::default_routes().map_err(|error| failure(&error, "network routes"))?;
    let adapters = adapters(&routes)?;
    let mut usable: Vec<_> = adapters
        .iter()
        .flat_map(|adapter| {
            routes
                .iter()
                .filter(|route| route.luid == adapter.luid && adapter.up)
        })
        .collect();
    let default_route = !usable.is_empty();
    // Adapters are in order of preference. IPv4 comes first, because more gateways answer on it.
    usable.sort_by_key(|route| !route.v4);
    Ok(LinkState {
        connected: Some(
            adapters
                .iter()
                .any(|adapter| adapter.up && adapter.interface_type != IF_TYPE_LOOPBACK),
        ),
        default_route: Some(default_route),
        gateway: usable.iter().find_map(|route| route.gateway),
        dns_servers: dns_servers(&adapters),
    })
}

fn tcp_state(state: u32) -> Option<TcpState> {
    Some(match state {
        2 => TcpState::Listening,
        3 | 4 => TcpState::Opening,
        5 => TcpState::Established,
        6..=10 => TcpState::Closing,
        11 => TcpState::TimeWait,
        // Closed, or about to be deleted.
        _ => return None,
    })
}

/// Lists every TCP and UDP socket with its owner. No administrator rights are needed.
pub(crate) fn read_sockets() -> Result<Vec<Socket>, CollectorError> {
    let failed = |error| failure(&error, "network connections");
    // Windows gives sockets without an owner, such as those in TIME_WAIT, to process 0.
    let owner = |pid: u32| (pid != 0).then_some(pid);
    let tcp = native::tcp_sockets().map_err(failed)?;
    let udp = native::udp_sockets().map_err(failed)?;
    Ok(tcp
        .iter()
        .filter_map(|socket| {
            let state = tcp_state(socket.state)?;
            Some(Socket {
                pid: owner(socket.pid),
                protocol: TransportProtocol::Tcp,
                local: socket.local,
                remote: (state != TcpState::Listening).then_some(socket.remote),
                state: Some(state),
            })
        })
        .chain(udp.iter().map(|socket| Socket {
            pid: owner(socket.pid),
            protocol: TransportProtocol::Udp,
            local: socket.local,
            remote: None,
            state: None,
        }))
        .collect())
}

/// Finds start times, so that a reused process id does not join two programs.
///
/// The process list has them for every process, including those that refuse a handle.
#[derive(Default)]
pub(crate) struct Owners {
    list: ProcessList,
}

impl Owners {
    pub(crate) fn look_up(&mut self, sockets: &[Socket]) -> HashMap<u32, ProcessKey> {
        let mut owners = HashMap::new();
        if let Err(error) = self.list.refresh() {
            tracing::warn!(%error, "could not read the process list");
            return owners;
        }
        self.list.for_each(|entry, _| {
            if sockets.iter().any(|socket| socket.pid == Some(entry.pid)) {
                owners.insert(
                    entry.pid,
                    ProcessKey {
                        pid: entry.pid,
                        started_at: entry.started_at(),
                    },
                );
            }
        });
        owners
    }
}
