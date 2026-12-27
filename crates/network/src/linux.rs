//! Details that only Linux provides, from `/sys/class/net` and `/proc/net`.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::path::Path;

use slothbar_core::sample::{
    AdapterDetails, InterfaceKind, LinkSpeed, TcpState, TransportProtocol,
};
use slothbar_core::{CollectorError, Reading};

use crate::classify::{LinuxFacts, classify_linux};
use crate::connections::Socket;

const INTERFACES: &str = "/sys/class/net";

fn read(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    Some(text.trim().to_owned())
}

/// The kind of an interface, or `None` if `/sys` does not describe it.
pub(crate) fn kind(name: &OsStr) -> Option<InterfaceKind> {
    let directory = Path::new(INTERFACES).join(name);
    let hardware_type = read(&directory.join("type"))?.parse().ok();
    let uevent = read(&directory.join("uevent")).unwrap_or_default();
    let tap = read(&directory.join("tun_flags"))
        .and_then(|flags| u32::from_str_radix(flags.trim_start_matches("0x"), 16).ok())
        .map(|flags| flags & 0x2 != 0);
    Some(classify_linux(&LinuxFacts {
        name: &name.to_string_lossy(),
        hardware_type,
        device_type: uevent
            .lines()
            .find_map(|line| line.strip_prefix("DEVTYPE=")),
        wireless: directory.join("wireless").exists() || directory.join("phy80211").exists(),
        has_device: directory.join("device").exists(),
        tap,
    }))
}

/// The built-in address of a Wi-Fi adapter.
pub(crate) fn radio_address(name: &OsStr) -> Option<[u8; 6]> {
    let path = Path::new(INTERFACES).join(name).join("phy80211/macaddress");
    let text = read(&path)?;
    let mut parts = text.split(':').map(|part| u8::from_str_radix(part, 16));
    let mut address = [0; 6];
    for byte in &mut address {
        *byte = parts.next()?.ok()?;
    }
    Some(address)
}

/// A route to everywhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DefaultRoute {
    pub interface: String,
    pub gateway: Option<IpAddr>,
    pub metric: u32,
}

/// The default routes, or `None` if the system does not show them.
pub(crate) fn default_routes() -> Option<Vec<DefaultRoute>> {
    let v4 = fs::read_to_string("/proc/net/route").ok()?;
    // Missing when IPv6 is off.
    let v6 = fs::read_to_string("/proc/net/ipv6_route").unwrap_or_default();
    let mut routes = parse_v4_routes(&v4);
    routes.extend(parse_v6_routes(&v6));
    Some(routes)
}

const ROUTE_UP: u32 = 0x1;
const ROUTE_REJECT: u32 = 0x200;

fn parse_v4_routes(text: &str) -> Vec<DefaultRoute> {
    text.lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            let [
                interface,
                destination,
                gateway,
                flags,
                _,
                _,
                metric,
                mask,
                ..,
            ] = fields[..]
            else {
                return None;
            };
            let flags = u32::from_str_radix(flags, 16).ok()?;
            if destination != "00000000"
                || mask != "00000000"
                || flags & ROUTE_UP == 0
                || flags & ROUTE_REJECT != 0
            {
                return None;
            }
            let gateway = Ipv4Addr::from(u32::from_str_radix(gateway, 16).ok()?.to_ne_bytes());
            Some(DefaultRoute {
                interface: interface.to_owned(),
                gateway: (!gateway.is_unspecified()).then_some(gateway.into()),
                metric: metric.parse().ok()?,
            })
        })
        .collect()
}

fn parse_v6_routes(text: &str) -> Vec<DefaultRoute> {
    const ANY: &str = "00000000000000000000000000000000";
    text.lines()
        .filter_map(|line| {
            let fields: Vec<_> = line.split_whitespace().collect();
            let [
                destination,
                length,
                _,
                _,
                gateway,
                metric,
                _,
                _,
                flags,
                interface,
            ] = fields[..]
            else {
                return None;
            };
            let flags = u32::from_str_radix(flags, 16).ok()?;
            // The kernel keeps a rejecting default route on the loopback interface.
            if destination != ANY
                || length != "00"
                || flags & ROUTE_UP == 0
                || flags & ROUTE_REJECT != 0
                || interface == "lo"
            {
                return None;
            }
            let gateway = Ipv6Addr::from(u128::from_str_radix(gateway, 16).ok()?);
            Some(DefaultRoute {
                interface: interface.to_owned(),
                gateway: (!gateway.is_unspecified()).then_some(gateway.into()),
                metric: u32::from_str_radix(metric, 16).ok()?,
            })
        })
        .collect()
}

/// The gateway the system prefers. IPv4 comes first, because more gateways answer on it.
pub(crate) fn best_gateway(routes: &[DefaultRoute]) -> Option<SocketAddr> {
    let (route, gateway) = routes
        .iter()
        .filter_map(|route| Some((route, route.gateway?)))
        .min_by_key(|(route, gateway)| (gateway.is_ipv6(), route.metric))?;
    Some(match gateway {
        IpAddr::V4(gateway) => (gateway, 0).into(),
        IpAddr::V6(gateway) => {
            let index = Path::new(INTERFACES).join(&route.interface).join("ifindex");
            let scope = read(&index).and_then(|index| index.parse().ok());
            SocketAddrV6::new(gateway, 0, 0, scope.unwrap_or(0)).into()
        }
    })
}

pub(crate) fn add_details(adapters: &mut [AdapterDetails]) {
    let routes = default_routes();
    let wireless = fs::read_to_string("/proc/net/wireless").unwrap_or_default();
    for adapter in adapters {
        if let Some(routes) = &routes {
            adapter.gateways = Reading::Available(
                routes
                    .iter()
                    .filter(|route| route.interface == adapter.name)
                    .filter_map(|route| route.gateway)
                    .collect(),
            );
        }
        // The kernel reports -1 when it does not know the speed, as for Wi-Fi.
        let speed = read(&Path::new(INTERFACES).join(&adapter.name).join("speed"))
            .and_then(|speed| speed.parse::<u64>().ok())
            .filter(|megabits| *megabits > 0 && *megabits < u64::from(u32::MAX))
            .map(|megabits| megabits * 1_000_000);
        adapter.link_speed = Reading::from_option(speed.map(|speed| LinkSpeed {
            receive: speed,
            transmit: speed,
        }));
        adapter.wifi_signal_percent =
            Reading::from_option(signal_percent(&wireless, &adapter.name));
    }
}

/// The signal of `name` in `/proc/net/wireless`, on the scale that Windows documents.
fn signal_percent(text: &str, name: &str) -> Option<u8> {
    let line = text
        .lines()
        .find_map(|line| line.trim().strip_prefix(name)?.strip_prefix(':'))?;
    let level: f32 = line
        .split_whitespace()
        .nth(2)?
        .trim_end_matches('.')
        .parse()
        .ok()?;
    // Some drivers give an unsigned byte instead of a negative number.
    let level = if level > 0.0 { level - 256.0 } else { level };
    Some((2.0 * (level + 100.0)).clamp(0.0, 100.0) as u8)
}

/// Lists every TCP and UDP socket. Owners are known only for processes that this user may inspect.
pub(crate) fn read_sockets() -> Result<Vec<Socket>, CollectorError> {
    let mut entries = Vec::new();
    for (file, protocol, required) in [
        ("tcp", TransportProtocol::Tcp, true),
        ("udp", TransportProtocol::Udp, true),
        ("tcp6", TransportProtocol::Tcp, false),
        ("udp6", TransportProtocol::Udp, false),
    ] {
        match fs::read_to_string(Path::new("/proc/net").join(file)) {
            Ok(text) => entries.extend(parse_sockets(&text, protocol)),
            Err(error) if required && error.kind() == io::ErrorKind::PermissionDenied => {
                return Err(CollectorError::PermissionDenied(
                    "network connections".to_owned(),
                ));
            }
            Err(_) if required => {
                return Err(CollectorError::Failed(
                    "Could not read network connections".to_owned(),
                ));
            }
            // IPv6 can be turned off.
            Err(_) => {}
        }
    }
    let owners = socket_owners();
    Ok(entries
        .into_iter()
        .map(|(inode, socket)| Socket {
            pid: owners.get(&inode).copied(),
            ..socket
        })
        .collect())
}

fn parse_sockets(
    text: &str,
    protocol: TransportProtocol,
) -> impl Iterator<Item = (u64, Socket)> + '_ {
    text.lines().skip(1).filter_map(move |line| {
        let fields: Vec<_> = line.split_whitespace().collect();
        let local = parse_endpoint(fields.get(1)?)?;
        let remote = parse_endpoint(fields.get(2)?)?;
        let state = match protocol {
            TransportProtocol::Udp => None,
            TransportProtocol::Tcp => Some(match *fields.get(3)? {
                "01" => TcpState::Established,
                "02" | "03" | "0C" => TcpState::Opening,
                "04" | "05" | "08" | "09" | "0B" => TcpState::Closing,
                "06" => TcpState::TimeWait,
                "0A" => TcpState::Listening,
                _ => return None,
            }),
        };
        let connected = state != Some(TcpState::Listening) && remote.port() != 0;
        Some((
            fields.get(9)?.parse().ok()?,
            Socket {
                pid: None,
                protocol,
                local,
                remote: connected.then_some(remote),
                state,
            },
        ))
    })
}

/// Parses an address that the kernel printed as 32-bit words in memory order, and a port.
fn parse_endpoint(text: &str) -> Option<SocketAddr> {
    let (address, port) = text.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let word = |index: usize| {
        let digits = address.get(index * 8..index * 8 + 8)?;
        Some(u32::from_str_radix(digits, 16).ok()?.to_ne_bytes())
    };
    match address.len() {
        8 => Some((Ipv4Addr::from(word(0)?), port).into()),
        32 => {
            let mut bytes = [0; 16];
            for (index, chunk) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                *chunk = word(index)?;
            }
            // An IPv6 socket that talks to an IPv4 address shows that address.
            Some((Ipv6Addr::from(bytes).to_canonical(), port).into())
        }
        _ => None,
    }
}

/// Maps socket numbers to process ids. A socket that several processes share goes to the lowest
/// id, which is usually the parent.
fn socket_owners() -> HashMap<u64, u32> {
    let mut owners = HashMap::new();
    let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
    for process in processes {
        let Some(pid) = process
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<u32>().ok())
        else {
            continue;
        };
        // Other users' processes refuse this.
        let Ok(descriptors) = fs::read_dir(process.path().join("fd")) else {
            continue;
        };
        for descriptor in descriptors.flatten() {
            let inode = fs::read_link(descriptor.path()).ok().and_then(|target| {
                let target = target.to_str()?;
                target
                    .strip_prefix("socket:[")?
                    .strip_suffix(']')?
                    .parse::<u64>()
                    .ok()
            });
            if let Some(inode) = inode {
                owners
                    .entry(inode)
                    .and_modify(|owner: &mut u32| *owner = pid.min(*owner))
                    .or_insert(pid);
            }
        }
    }
    owners
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_routes_are_told_apart_from_other_routes() {
        // The kernel prints addresses in memory order, so the fixture is built the same way.
        let gateway = format!("{:08X}", u32::from_ne_bytes([192, 0, 2, 1]));
        let routes = parse_v4_routes(&format!(
            "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n\
             eth0\t00000000\t{gateway}\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
             tun0\t00000000\t00000000\t0001\t0\t0\t50\t00000000\t0\t0\t0\n\
             tun0\t00000000\t00000000\t0001\t0\t0\t0\t00000080\t0\t0\t0\n\
             eth1\t00000000\t00000000\t0201\t0\t0\t0\t00000000\t0\t0\t0\n"
        ));
        assert_eq!(
            routes,
            [
                DefaultRoute {
                    interface: "eth0".to_owned(),
                    gateway: Some([192, 0, 2, 1].into()),
                    metric: 100
                },
                DefaultRoute {
                    interface: "tun0".to_owned(),
                    gateway: None,
                    metric: 50
                },
            ]
        );
        assert_eq!(
            best_gateway(&routes),
            Some(([192, 0, 2, 1], 0).into()),
            "a tunnel without a gateway cannot be probed"
        );

        let any = "0".repeat(32);
        let v6 = parse_v6_routes(&format!(
            "{any} 00 {any} 00 fe800000000000000000000000000001 00000400 00000001 00000000 00450003     eth0\n\
             {any} 00 {any} 00 {any} ffffffff 00000001 00000000 00200200       lo\n"
        ));
        assert_eq!(v6.len(), 1);
        assert_eq!(v6[0].metric, 1024);
        assert_eq!(v6[0].gateway, "fe80::1".parse().ok());
    }

    #[test]
    fn wifi_signal_uses_the_documented_scale() {
        let text = "Inter-| sta-|   Quality        |\n face | tus | link level noise |\n wlan0: 0000   54.  -56.  -256        0\n wlan1: 0000   70.  200.  0  0\n";
        assert_eq!(signal_percent(text, "wlan0"), Some(88));
        assert_eq!(signal_percent(text, "wlan1"), Some(88));
        assert_eq!(signal_percent(text, "wlan"), None);
    }

    #[test]
    fn sockets_are_parsed_with_their_state() {
        let v4 =
            |octets: [u8; 4], port: u16| format!("{:08X}:{port:04X}", u32::from_ne_bytes(octets));
        let mapped = {
            let bytes = Ipv4Addr::new(192, 0, 2, 9).to_ipv6_mapped().octets();
            let words: String = bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|word| format!("{:08X}", u32::from_ne_bytes(*word)))
                .collect();
            format!("{words}:01BB")
        };
        let local = v4([127, 0, 0, 1], 8080);
        let text = format!(
            "header\n\
             0: {local} 00000000:0000 0A 0:0 0:0 0 1000 0 77 1\n\
             1: {local} {mapped} 01 0:0 0:0 0 1000 0 78 1\n\
             2: {local} {local} 07 0:0 0:0 0 1000 0 79 1\n"
        );
        let sockets: Vec<_> = parse_sockets(&text, TransportProtocol::Tcp).collect();
        assert_eq!(sockets.len(), 2, "a closed socket is left out");
        assert_eq!(sockets[0].0, 77);
        assert_eq!(sockets[0].1.state, Some(TcpState::Listening));
        assert_eq!(sockets[0].1.remote, None);
        assert_eq!(sockets[1].1.remote, Some(([192, 0, 2, 9], 443).into()));
    }
}
