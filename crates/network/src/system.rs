//! Interfaces on systems other than Windows, through `sysinfo`.

use std::collections::HashMap;
use std::ffi::OsStr;

use slothbar_core::sample::{
    AdapterAddress, AdapterDetails, AdapterDetailsSample, InterfaceKind, ProcessKey,
};
use slothbar_core::{CollectorError, Reading, SourceId};
use sysinfo::{
    InterfaceOperationalState, NetworkData, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate,
    System,
};

use crate::connections::Socket;
use crate::details::LinkState;
use crate::{InterfaceCounters, InterfaceSource};

/// Reads this computer's interfaces.
#[derive(Default)]
pub struct SystemInterfaces {
    networks: Option<Networks>,
    /// The identity and kind of each interface. A replacement has another hardware address.
    known: HashMap<(Vec<u8>, [u8; 6]), (SourceId, InterfaceKind)>,
}

impl InterfaceSource for SystemInterfaces {
    fn read(&mut self) -> Result<Vec<InterfaceCounters>, CollectorError> {
        let networks = match &mut self.networks {
            Some(networks) => networks,
            None => self.networks.insert(Networks::new().map_err(classify)?),
        };
        networks.refresh(true);
        let routed = routed_interfaces();
        let mut current = HashMap::with_capacity(self.known.len());
        let interfaces = networks
            .iter()
            .map(|(name, data)| {
                let key = (name.as_encoded_bytes().to_vec(), data.mac_address().0);
                let (id, kind) = self
                    .known
                    .remove(&key)
                    .unwrap_or_else(|| (identity(name, data), kind(name)));
                current.insert(key, (id.clone(), kind));
                InterfaceCounters {
                    id,
                    kind,
                    connected: connected(data),
                    default_route: routed
                        .as_ref()
                        .map(|routed| routed.iter().any(|routed| OsStr::new(routed) == name)),
                    name: name.to_string_lossy().into_owned(),
                    received: data.total_received(),
                    transmitted: data.total_transmitted(),
                }
            })
            .collect();
        self.known = current;
        Ok(interfaces)
    }
}

fn classify(error: sysinfo::Error) -> CollectorError {
    match error {
        sysinfo::Error::Unsupported => CollectorError::Unsupported("network interfaces".to_owned()),
        _ => CollectorError::Failed("Could not read network interfaces".to_owned()),
    }
}

fn connected(data: &NetworkData) -> Reading<bool> {
    match data.operational_state() {
        InterfaceOperationalState::Up => Reading::Available(true),
        InterfaceOperationalState::Down
        | InterfaceOperationalState::NotPresent
        | InterfaceOperationalState::LowerLayerDown => Reading::Available(false),
        _ => Reading::unsupported(),
    }
}

/// Wi-Fi adapters can use another random address on each network, so prefer the built-in one.
fn identity(name: &OsStr, data: &NetworkData) -> SourceId {
    let address = data.mac_address().0;
    #[cfg(target_os = "linux")]
    let address = crate::linux::radio_address(name).unwrap_or(address);
    SourceId::from_parts("net", &[name.as_encoded_bytes(), &address])
}

fn kind(name: &OsStr) -> InterfaceKind {
    #[cfg(target_os = "linux")]
    if let Some(kind) = crate::linux::kind(name) {
        return kind;
    }
    crate::classify(&name.to_string_lossy())
}

fn routed_interfaces() -> Option<Vec<String>> {
    #[cfg(target_os = "linux")]
    return crate::linux::default_routes()
        .map(|routes| routes.into_iter().map(|route| route.interface).collect());
    #[cfg(not(target_os = "linux"))]
    None
}

pub(crate) fn read_details(_wifi_name: bool) -> Result<AdapterDetailsSample, CollectorError> {
    let networks = Networks::new_with_refreshed_list().map_err(classify)?;
    let mut adapters: Vec<_> = networks
        .iter()
        .map(|(name, data)| {
            let addresses = data
                .ip_networks()
                .iter()
                .map(|network| AdapterAddress {
                    address: network.addr,
                    prefix: network.prefix,
                })
                .collect();
            AdapterDetails {
                id: identity(name, data),
                name: name.to_string_lossy().into_owned(),
                description: Reading::unsupported(),
                kind: kind(name),
                connected: connected(data),
                addresses: Reading::Available(addresses),
                gateways: Reading::unsupported(),
                link_speed: Reading::unsupported(),
                wifi_signal_percent: Reading::unsupported(),
                wifi_name: Reading::unsupported(),
            }
        })
        .collect();
    adapters.sort_by(|a, b| a.name.cmp(&b.name));
    #[cfg(target_os = "linux")]
    crate::linux::add_details(&mut adapters);
    Ok(AdapterDetailsSample {
        adapters,
        dns_servers: Reading::from_option(
            dns_servers().map(|servers| servers.iter().map(|server| server.ip()).collect()),
        ),
    })
}

/// Whether the connection is paid by volume, or `None` if unknown.
pub(crate) fn metered() -> Option<bool> {
    None
}

pub(crate) fn link_state() -> Result<LinkState, CollectorError> {
    let networks = Networks::new_with_refreshed_list().map_err(classify)?;
    let states: Vec<_> = networks
        .iter()
        .filter(|(name, _)| kind(name) != InterfaceKind::Loopback)
        .map(|(_, data)| connected(data))
        .collect();
    // Tunnels often report no state, so "nothing is connected" needs every state to be known.
    let connected = if states.iter().any(|state| state.value() == Some(&true)) {
        Some(true)
    } else if states.iter().all(|state| state.value() == Some(&false)) {
        Some(false)
    } else {
        None
    };
    #[cfg(target_os = "linux")]
    let (default_route, gateway) = match crate::linux::default_routes() {
        Some(routes) => (
            Some(!routes.is_empty()),
            crate::linux::best_gateway(&routes),
        ),
        None => (None, None),
    };
    #[cfg(not(target_os = "linux"))]
    let (default_route, gateway) = (None, None);
    Ok(LinkState {
        connected,
        default_route,
        gateway,
        dns_servers: dns_servers().unwrap_or_default(),
    })
}

fn dns_servers() -> Option<Vec<std::net::SocketAddr>> {
    let read = |path| {
        std::fs::read_to_string(path)
            .ok()
            .map(|text| parse_resolv_conf(&text))
    };
    let servers = read("/etc/resolv.conf")?;
    // systemd-resolved puts its own local address there and lists the real servers elsewhere.
    if cfg!(target_os = "linux")
        && servers.iter().all(|server| server.ip().is_loopback())
        && let Some(real) = read("/run/systemd/resolve/resolv.conf")
        && !real.is_empty()
    {
        return Some(real);
    }
    Some(servers)
}

fn parse_resolv_conf(text: &str) -> Vec<std::net::SocketAddr> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("nameserver"))
        .filter_map(|rest| {
            // A link-local server names its interface after a percent sign.
            let address = rest.split_whitespace().next()?;
            address.split('%').next()?.parse().ok()
        })
        .map(|address: std::net::IpAddr| (address, 53).into())
        .collect()
}

pub(crate) fn read_sockets() -> Result<Vec<Socket>, CollectorError> {
    #[cfg(target_os = "linux")]
    return crate::linux::read_sockets();
    #[cfg(not(target_os = "linux"))]
    Err(CollectorError::Unsupported(
        "Connections per application on this system".to_owned(),
    ))
}

/// Finds start times, so that a reused process id does not join two programs.
#[derive(Default)]
pub(crate) struct Owners {
    system: Option<System>,
}

impl Owners {
    pub(crate) fn look_up(&mut self, sockets: &[Socket]) -> HashMap<u32, ProcessKey> {
        let mut pids: Vec<_> = sockets.iter().filter_map(|socket| socket.pid).collect();
        pids.sort_unstable();
        pids.dedup();
        let pids: Vec<_> = pids.into_iter().map(Pid::from_u32).collect();
        let system = match &mut self.system {
            Some(system) => system,
            None => match System::new() {
                Ok(system) => self.system.insert(system),
                Err(_) => return HashMap::new(),
            },
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&pids),
            true,
            ProcessRefreshKind::nothing(),
        );
        pids.iter()
            .filter_map(|pid| {
                #[cfg(target_os = "linux")]
                let stat = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
                // The name in it can be cut inside a letter.
                #[cfg(target_os = "linux")]
                let key =
                    ProcessKey::from_proc_stat(pid.as_u32(), &String::from_utf8_lossy(&stat))?;
                #[cfg(not(target_os = "linux"))]
                let key = ProcessKey {
                    pid: pid.as_u32(),
                    start: system.process(*pid)?.start_time(),
                };
                Some((key.pid, key))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_servers_are_read_from_the_system_file() {
        let servers = parse_resolv_conf(
            "# comment\nsearch example.com\nnameserver 192.0.2.1\n nameserver fe80::1%eth0\nnameserver bad\n",
        );
        let servers: Vec<_> = servers
            .iter()
            .map(|server| server.ip().to_string())
            .collect();
        assert_eq!(servers, ["192.0.2.1", "fe80::1"]);
    }
}
