//! Network tables and pings from the Windows IP Helper API.
//!
//! None of these calls needs administrator rights.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::ptr::{self, NonNull};
use std::slice;
use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_BUFFER_OVERFLOW, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_DATA, ERROR_NOT_SUPPORTED,
    ERROR_SUCCESS, HANDLE, WIN32_ERROR,
};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_INCLUDE_GATEWAYS, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST,
    GET_ADAPTERS_ADDRESSES_FLAGS, GetAdaptersAddresses, GetExtendedTcpTable, GetExtendedUdpTable,
    GetIfTable2, GetIpForwardTable2, ICMP_ECHO_REPLY, ICMPV6_ECHO_REPLY_LH,
    IP_ADAPTER_ADDRESSES_LH, IP_SUCCESS, Icmp6CreateFile, Icmp6SendEcho2, IcmpCloseHandle,
    IcmpCreateFile, IcmpSendEcho, MIB_IF_ROW2, MIB_IF_TABLE2, MIB_IPFORWARD_ROW2,
    MIB_IPFORWARD_TABLE2, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID, MIB_UDP6ROW_OWNER_PID,
    MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    ADDRESS_FAMILY, AF_INET, AF_INET6, AF_UNSPEC, IN6_ADDR, IN6_ADDR_0, SOCKADDR_IN, SOCKADDR_IN6,
    SOCKET_ADDRESS,
};

/// One entry of the interface table.
#[derive(Clone, Debug)]
pub struct Interface {
    /// Identifies the interface until restart, and joins it with [`Adapter`] and [`DefaultRoute`].
    pub luid: u64,
    /// Identifies the interface for its whole life, through restarts and renames.
    pub guid: [u8; 16],
    /// The name the user sees and can change.
    pub alias: String,
    /// The name the driver gives.
    pub description: String,
    /// The interface type assigned by IANA.
    pub interface_type: u32,
    /// The kind of physical medium, as an `NDIS_PHYSICAL_MEDIUM` value.
    pub physical_medium: i32,
    /// Whether it is hardware.
    pub hardware: bool,
    /// Whether it is a filter layer that repeats the counters of the interface below.
    pub filter: bool,
    /// Whether it can pass packets.
    pub up: bool,
    /// Bits per second, or `None` while the driver does not know.
    pub receive_speed: Option<u64>,
    /// Bits per second, or `None` while the driver does not know.
    pub transmit_speed: Option<u64>,
    /// Bytes received since the driver started.
    pub received: u64,
    /// Bytes sent since the driver started.
    pub transmitted: u64,
}

/// A route to everywhere.
#[derive(Clone, Debug)]
pub struct DefaultRoute {
    /// The interface it uses.
    pub luid: u64,
    /// Its own cost. Add the interface's metric before comparing two routes.
    pub metric: u32,
    /// The next hop, or `None` on links without one, such as many VPNs.
    pub gateway: Option<SocketAddr>,
    /// Whether it is for IPv4 rather than IPv6.
    pub v4: bool,
}

/// Addresses of one adapter.
#[derive(Clone, Debug)]
pub struct Adapter {
    /// The interface.
    pub luid: u64,
    /// Whether it can pass packets.
    pub up: bool,
    /// The interface type assigned by IANA.
    pub interface_type: u32,
    /// Cost of using it for IPv4.
    pub metric_v4: u32,
    /// Cost of using it for IPv6.
    pub metric_v6: u32,
    /// This computer's addresses with the length of the network prefix.
    pub addresses: Vec<(IpAddr, u8)>,
    /// Gateways.
    pub gateways: Vec<IpAddr>,
    /// Name servers.
    pub dns_servers: Vec<SocketAddr>,
}

/// One TCP socket.
#[derive(Clone, Copy, Debug)]
pub struct TcpSocket {
    /// The owner, or 0 when it no longer has one.
    pub pid: u32,
    /// This computer's end.
    pub local: SocketAddr,
    /// The other end. Meaningless while listening.
    pub remote: SocketAddr,
    /// A `MIB_TCP_STATE` value.
    pub state: u32,
}

/// One UDP socket.
#[derive(Clone, Copy, Debug)]
pub struct UdpSocket {
    /// The owner.
    pub pid: u32,
    /// This computer's end.
    pub local: SocketAddr,
}

/// A table that the IP Helper API allocated.
struct Table<T: TableLayout>(NonNull<T>);

/// A structure that starts with a row count and ends with that many rows.
trait TableLayout {
    type Row;
    fn count(&self) -> u32;
    fn first(this: *const Self) -> *const Self::Row;
}

impl TableLayout for MIB_IF_TABLE2 {
    type Row = MIB_IF_ROW2;
    fn count(&self) -> u32 {
        self.NumEntries
    }
    fn first(this: *const Self) -> *const MIB_IF_ROW2 {
        this.wrapping_byte_add(std::mem::offset_of!(Self, Table))
            .cast()
    }
}

impl TableLayout for MIB_IPFORWARD_TABLE2 {
    type Row = MIB_IPFORWARD_ROW2;
    fn count(&self) -> u32 {
        self.NumEntries
    }
    fn first(this: *const Self) -> *const MIB_IPFORWARD_ROW2 {
        this.wrapping_byte_add(std::mem::offset_of!(Self, Table))
            .cast()
    }
}

impl<T: TableLayout> Table<T> {
    fn rows(&self) -> &[T::Row] {
        // SAFETY: the API filled the table, which starts with `count` and holds that many rows. It
        // lives until `self` is dropped, and nothing changes it.
        unsafe {
            let count = self.0.as_ref().count() as usize;
            slice::from_raw_parts(T::first(self.0.as_ptr()), count)
        }
    }
}

impl<T: TableLayout> Drop for Table<T> {
    fn drop(&mut self) {
        // SAFETY: the pointer came from an IP Helper function and is freed only here.
        unsafe { FreeMibTable(self.0.as_ptr().cast()) }
    }
}

/// Lists every interface with 64-bit counters, including filter layers.
///
/// # Errors
///
/// Returns the error of `GetIfTable2`.
pub fn interfaces() -> Result<Vec<Interface>, io::Error> {
    /// Bits of `MIB_IF_ROW2::InterfaceAndOperStatusFlags`.
    const HARDWARE_INTERFACE: u8 = 1;
    const FILTER_INTERFACE: u8 = 1 << 1;

    let mut table = ptr::null_mut();
    // SAFETY: `table` is a valid place for the pointer.
    let code = unsafe { GetIfTable2(&raw mut table) };
    let table = match NonNull::new(table) {
        Some(table) if code == ERROR_SUCCESS => Table(table),
        _ => return Err(failure(code)),
    };
    Ok(table
        .rows()
        .iter()
        .map(|row| {
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            let guid = &row.InterfaceGuid;
            let mut id = [0; 16];
            id[..4].copy_from_slice(&guid.data1.to_le_bytes());
            id[4..6].copy_from_slice(&guid.data2.to_le_bytes());
            id[6..8].copy_from_slice(&guid.data3.to_le_bytes());
            id[8..].copy_from_slice(&guid.data4);
            // Drivers report zero or all ones when they do not know the speed.
            let speed = |value| (!matches!(value, 0 | u64::MAX)).then_some(value);
            Interface {
                // SAFETY: every member of the union is a plain 64-bit value.
                luid: unsafe { row.InterfaceLuid.Value },
                guid: id,
                alias: super::text(&row.Alias),
                description: super::text(&row.Description),
                interface_type: row.Type,
                physical_medium: row.PhysicalMediumType.0,
                hardware: flags & HARDWARE_INTERFACE != 0,
                filter: flags & FILTER_INTERFACE != 0,
                up: row.OperStatus == IfOperStatusUp,
                receive_speed: speed(row.ReceiveLinkSpeed),
                transmit_speed: speed(row.TransmitLinkSpeed),
                received: row.InOctets,
                transmitted: row.OutOctets,
            }
        })
        .collect())
}

fn failure(code: WIN32_ERROR) -> io::Error {
    io::Error::from_raw_os_error(code.0.cast_signed())
}

/// Asks for IPv4 and IPv6 together, or for IPv4 alone on a computer that has IPv6 removed.
fn every_family<T>(call: impl Fn(ADDRESS_FAMILY) -> Result<T, WIN32_ERROR>) -> io::Result<T> {
    match call(AF_UNSPEC) {
        Err(ERROR_NOT_SUPPORTED) => call(AF_INET),
        result => result,
    }
    .map_err(failure)
}

/// Lists the default routes of IPv4 and IPv6.
///
/// # Errors
///
/// Returns the error of `GetIpForwardTable2`.
pub fn default_routes() -> Result<Vec<DefaultRoute>, io::Error> {
    let table = every_family(|family| {
        let mut table: *mut MIB_IPFORWARD_TABLE2 = ptr::null_mut();
        // SAFETY: `table` is a valid place for the pointer.
        let code = unsafe { GetIpForwardTable2(family, &raw mut table) };
        match NonNull::new(table) {
            Some(table) if code == ERROR_SUCCESS => Ok(Table(table)),
            _ => Err(code),
        }
    })?;
    Ok(table
        .rows()
        .iter()
        .filter(|row| row.DestinationPrefix.PrefixLength == 0)
        .map(|row| {
            // SAFETY: `si_family` is the first field of every member of the union, and it says
            // which of them is filled.
            let (family, next_hop) = unsafe {
                let family = row.NextHop.si_family;
                let next_hop = match family {
                    AF_INET => Some(from_v4(&row.NextHop.Ipv4)),
                    AF_INET6 => Some(from_v6(&row.NextHop.Ipv6)),
                    _ => None,
                };
                (family, next_hop)
            };
            DefaultRoute {
                // SAFETY: every member of the union is a plain 64-bit value.
                luid: unsafe { row.InterfaceLuid.Value },
                metric: row.Metric,
                gateway: next_hop
                    .filter(|address| !address.ip().is_unspecified())
                    .map(|address| with_scope(address, row.InterfaceIndex)),
                v4: family == AF_INET,
            }
        })
        .collect())
}

/// Link-local IPv6 addresses need to say which adapter they belong to.
fn with_scope(address: SocketAddr, index: u32) -> SocketAddr {
    match address {
        SocketAddr::V6(v6) if v6.scope_id() == 0 && v6.ip().is_unicast_link_local() => {
            SocketAddrV6::new(*v6.ip(), v6.port(), 0, index).into()
        }
        other => other,
    }
}

fn from_v4(address: &SOCKADDR_IN) -> SocketAddr {
    // SAFETY: every bit pattern is valid for every member of the union.
    let ip = unsafe { address.sin_addr.S_un.S_addr };
    SocketAddr::from((
        Ipv4Addr::from(ip.to_ne_bytes()),
        u16::from_be(address.sin_port),
    ))
}

fn from_v6(address: &SOCKADDR_IN6) -> SocketAddr {
    // SAFETY: every bit pattern is valid for every member of both unions.
    let (ip, scope) = unsafe { (address.sin6_addr.u.Byte, address.Anonymous.sin6_scope_id) };
    SocketAddrV6::new(
        Ipv6Addr::from(ip),
        u16::from_be(address.sin6_port),
        0,
        scope,
    )
    .into()
}

/// # Safety
///
/// `address` must be empty or point to as many readable bytes as its length says.
unsafe fn from_socket_address(address: &SOCKET_ADDRESS) -> Option<SocketAddr> {
    let length = usize::try_from(address.iSockaddrLength).ok()?;
    if address.lpSockaddr.is_null() || length < size_of::<u16>() {
        return None;
    }
    // SAFETY: the caller promises that the pointer covers `length` bytes. The family says which
    // structure it is, and the length is checked before the structure is read. `read_unaligned`
    // makes no assumption about where it lies.
    unsafe {
        match address.lpSockaddr.cast::<ADDRESS_FAMILY>().read_unaligned() {
            AF_INET if length >= size_of::<SOCKADDR_IN>() => Some(from_v4(
                &address.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned(),
            )),
            AF_INET6 if length >= size_of::<SOCKADDR_IN6>() => Some(from_v6(
                &address.lpSockaddr.cast::<SOCKADDR_IN6>().read_unaligned(),
            )),
            _ => None,
        }
    }
}

/// Lists addresses, gateways and name servers per adapter.
///
/// # Errors
///
/// Returns the error of `GetAdaptersAddresses`.
pub fn adapters() -> Result<Vec<Adapter>, io::Error> {
    const FLAGS: GET_ADAPTERS_ADDRESSES_FLAGS = GET_ADAPTERS_ADDRESSES_FLAGS(
        GAA_FLAG_INCLUDE_GATEWAYS.0 | GAA_FLAG_SKIP_ANYCAST.0 | GAA_FLAG_SKIP_MULTICAST.0,
    );
    // `u64` elements give the buffer the alignment that the structures need.
    const { assert!(align_of::<IP_ADAPTER_ADDRESSES_LH>() <= align_of::<u64>()) };
    let buffer = every_family(|family| {
        let mut buffer = vec![0_u64; 2048];
        let mut code = ERROR_BUFFER_OVERFLOW;
        // The list can grow between two calls, so try more than twice.
        for _ in 0..4 {
            let mut bytes = u32::try_from(buffer.len() * 8).unwrap_or(u32::MAX);
            // SAFETY: the buffer is writable for `bytes` bytes and suitably aligned.
            code = unsafe {
                WIN32_ERROR(GetAdaptersAddresses(
                    u32::from(family.0),
                    FLAGS,
                    None,
                    Some(buffer.as_mut_ptr().cast()),
                    &raw mut bytes,
                ))
            };
            match code {
                ERROR_SUCCESS => return Ok(Some(buffer)),
                ERROR_NO_DATA => return Ok(None),
                ERROR_BUFFER_OVERFLOW => buffer.resize((bytes as usize).div_ceil(8) + 256, 0),
                code => return Err(code),
            }
        }
        Err(code)
    })?;
    let Some(buffer) = buffer else {
        return Ok(Vec::new());
    };

    let mut adapters = Vec::new();
    let mut next = buffer.as_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
    // SAFETY: the call succeeded, so the buffer holds linked lists that end with a null pointer,
    // and every pointer in them leads into the buffer, which outlives this block.
    unsafe {
        while let Some(entry) = next.as_ref() {
            let mut adapter = Adapter {
                luid: entry.Luid.Value,
                up: entry.OperStatus == IfOperStatusUp,
                interface_type: entry.IfType,
                metric_v4: entry.Ipv4Metric,
                metric_v6: entry.Ipv6Metric,
                addresses: Vec::new(),
                gateways: Vec::new(),
                dns_servers: Vec::new(),
            };
            let mut unicast = entry.FirstUnicastAddress.cast_const();
            while let Some(item) = unicast.as_ref() {
                adapter.addresses.extend(
                    from_socket_address(&item.Address)
                        .map(|address| (address.ip(), item.OnLinkPrefixLength)),
                );
                unicast = item.Next;
            }
            let mut gateway = entry.FirstGatewayAddress.cast_const();
            while let Some(item) = gateway.as_ref() {
                adapter
                    .gateways
                    .extend(from_socket_address(&item.Address).map(|address| address.ip()));
                gateway = item.Next;
            }
            let mut dns = entry.FirstDnsServerAddress.cast_const();
            while let Some(item) = dns.as_ref() {
                adapter
                    .dns_servers
                    .extend(from_socket_address(&item.Address));
                dns = item.Next;
            }
            adapters.push(adapter);
            next = entry.Next;
        }
    }
    Ok(adapters)
}

/// Reads a table that starts with a row count, growing the buffer until it fits.
///
/// # Safety
///
/// `call` must fill the buffer with a row count and that many valid `Row` values when it returns
/// `ERROR_SUCCESS`, and must write no more bytes than it was given.
unsafe fn owner_table<Row: Copy>(
    call: impl Fn(*mut c_void, *mut u32) -> WIN32_ERROR,
) -> Result<Vec<Row>, io::Error> {
    const { assert!(align_of::<Row>() <= align_of::<u32>()) };
    let mut buffer = vec![0_u32; 4096];
    let mut code = ERROR_INSUFFICIENT_BUFFER;
    // The table can grow between two calls, so leave room and try more than twice.
    for _ in 0..5 {
        let mut bytes = u32::try_from(buffer.len() * 4).unwrap_or(u32::MAX);
        code = call(buffer.as_mut_ptr().cast(), &raw mut bytes);
        match code {
            ERROR_SUCCESS => {
                let available = (buffer.len() - 1) * 4 / size_of::<Row>();
                let count = (buffer[0] as usize).min(available);
                // SAFETY: the caller promises that rows follow the count, `available` keeps them
                // inside the buffer, and the alignment is checked above.
                let rows =
                    unsafe { slice::from_raw_parts(buffer.as_ptr().add(1).cast::<Row>(), count) };
                return Ok(rows.to_vec());
            }
            ERROR_INSUFFICIENT_BUFFER => buffer.resize((bytes as usize).div_ceil(4) + 1024, 0),
            code => return Err(failure(code)),
        }
    }
    Err(failure(code))
}

fn tcp_table<Row: Copy>(family: ADDRESS_FAMILY) -> Result<Vec<Row>, io::Error> {
    // SAFETY: `owner_table` passes a writable buffer and its size, and the function fills it with
    // a count and rows. The two callers below name the row type that belongs to their family.
    unsafe {
        owner_table(|table, size| {
            WIN32_ERROR(GetExtendedTcpTable(
                Some(table),
                size,
                false,
                u32::from(family.0),
                TCP_TABLE_OWNER_PID_ALL,
                0,
            ))
        })
    }
}

fn udp_table<Row: Copy>(family: ADDRESS_FAMILY) -> Result<Vec<Row>, io::Error> {
    // SAFETY: as in `tcp_table`.
    unsafe {
        owner_table(|table, size| {
            WIN32_ERROR(GetExtendedUdpTable(
                Some(table),
                size,
                false,
                u32::from(family.0),
                UDP_TABLE_OWNER_PID,
                0,
            ))
        })
    }
}

fn port(value: u32) -> u16 {
    // The low 16 bits hold the port in network order. The rest is undefined.
    u16::from_be(value as u16)
}

fn v4(address: u32, port_value: u32) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::from(address.to_ne_bytes()), port(port_value)))
}

fn v6(address: [u8; 16], scope: u32, port_value: u32) -> SocketAddr {
    SocketAddrV6::new(
        Ipv6Addr::from(address),
        port(port_value),
        0,
        u32::from_be(scope),
    )
    .into()
}

/// Lists the TCP sockets of every process.
///
/// # Errors
///
/// Returns the error of `GetExtendedTcpTable` for IPv4. A computer can have IPv6 removed, so a
/// failure for IPv6 only leaves out those sockets.
pub fn tcp_sockets() -> Result<Vec<TcpSocket>, io::Error> {
    let mut sockets: Vec<_> = tcp_table::<MIB_TCPROW_OWNER_PID>(AF_INET)?
        .iter()
        .map(|row| TcpSocket {
            pid: row.dwOwningPid,
            local: v4(row.dwLocalAddr, row.dwLocalPort),
            remote: v4(row.dwRemoteAddr, row.dwRemotePort),
            state: row.dwState,
        })
        .collect();
    let rows = tcp_table::<MIB_TCP6ROW_OWNER_PID>(AF_INET6).unwrap_or_default();
    sockets.extend(rows.iter().map(|row| TcpSocket {
        pid: row.dwOwningPid,
        local: v6(row.ucLocalAddr, row.dwLocalScopeId, row.dwLocalPort),
        remote: v6(row.ucRemoteAddr, row.dwRemoteScopeId, row.dwRemotePort),
        state: row.dwState,
    }));
    Ok(sockets)
}

/// Lists the UDP sockets of every process.
///
/// # Errors
///
/// As for [`tcp_sockets`].
pub fn udp_sockets() -> Result<Vec<UdpSocket>, io::Error> {
    let mut sockets: Vec<_> = udp_table::<MIB_UDPROW_OWNER_PID>(AF_INET)?
        .iter()
        .map(|row| UdpSocket {
            pid: row.dwOwningPid,
            local: v4(row.dwLocalAddr, row.dwLocalPort),
        })
        .collect();
    let rows = udp_table::<MIB_UDP6ROW_OWNER_PID>(AF_INET6).unwrap_or_default();
    sockets.extend(rows.iter().map(|row| UdpSocket {
        pid: row.dwOwningPid,
        local: v6(row.ucLocalAddr, row.dwLocalScopeId, row.dwLocalPort),
    }));
    Ok(sockets)
}

struct IcmpHandle(HANDLE);

impl Drop for IcmpHandle {
    fn drop(&mut self) {
        // SAFETY: the handle is valid and closed only here.
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}

/// Sends one ping with up to 32 bytes and waits for the answer.
///
/// Returns whether the address answered, or `None` if Windows offers no ping.
#[must_use]
pub fn echo(address: SocketAddr, payload: &[u8; 32], timeout: Duration) -> Option<bool> {
    // Room for the reply structure, the payload, an ICMP error (8 bytes) and an IO_STATUS_BLOCK,
    // as documented. `u64` elements give the alignment that the structures need.
    const WORDS: usize = 64;
    const { assert!(align_of::<ICMP_ECHO_REPLY>() <= align_of::<u64>()) };
    const { assert!(size_of::<ICMP_ECHO_REPLY>() + 32 + 8 + 16 <= WORDS * 8) };
    const { assert!(size_of::<ICMPV6_ECHO_REPLY_LH>() + 32 + 8 + 16 <= WORDS * 8) };
    let mut reply = [0_u64; WORDS];
    let size = (WORDS * 8) as u32;
    let length = payload.len() as u16;
    let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);

    match address {
        SocketAddr::V4(address) => {
            // SAFETY: no arguments.
            let handle = IcmpHandle(unsafe { IcmpCreateFile() }.ok()?);
            // SAFETY: the handle is open, `payload` is readable for `length` bytes, and `reply` is
            // writable for `size` bytes until this blocking call returns.
            let count = unsafe {
                IcmpSendEcho(
                    handle.0,
                    u32::from_ne_bytes(address.ip().octets()),
                    payload.as_ptr().cast(),
                    length,
                    None,
                    reply.as_mut_ptr().cast(),
                    size,
                    millis,
                )
            };
            // SAFETY: the buffer is large enough and aligned for the structure, and it is
            // initialized even without a reply. A null data pointer is valid.
            let first = unsafe { reply.as_ptr().cast::<ICMP_ECHO_REPLY>().read() };
            Some(count > 0 && first.Status == IP_SUCCESS)
        }
        SocketAddr::V6(address) => {
            // SAFETY: no arguments.
            let handle = IcmpHandle(unsafe { Icmp6CreateFile() }.ok()?);
            let source = SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                ..Default::default()
            };
            let mut destination = SOCKADDR_IN6 {
                sin6_family: AF_INET6,
                sin6_addr: IN6_ADDR {
                    u: IN6_ADDR_0 {
                        Byte: address.ip().octets(),
                    },
                },
                ..Default::default()
            };
            destination.Anonymous.sin6_scope_id = address.scope_id();
            // SAFETY: as above. Without an event or a callback the call blocks, so the addresses
            // and buffers outlive it.
            let count = unsafe {
                Icmp6SendEcho2(
                    handle.0,
                    None,
                    None,
                    None,
                    &raw const source,
                    &raw const destination,
                    payload.as_ptr().cast(),
                    length,
                    None,
                    reply.as_mut_ptr().cast(),
                    size,
                    millis,
                )
            };
            // SAFETY: as above. The structure has no pointers.
            let first = unsafe { reply.as_ptr().cast::<ICMPV6_ECHO_REPLY_LH>().read() };
            Some(count > 0 && first.Status == IP_SUCCESS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_describe_this_computer() {
        let interfaces = interfaces().expect("lists interfaces");
        let adapters = adapters().expect("lists adapters");
        assert!(!interfaces.is_empty());
        assert!(
            adapters
                .iter()
                .any(|adapter| adapter.addresses.iter().any(|(ip, _)| ip.is_loopback()))
        );
        for adapter in &adapters {
            assert!(
                interfaces
                    .iter()
                    .any(|interface| interface.luid == adapter.luid),
                "the identifiers join the two lists"
            );
        }
        default_routes().expect("lists routes");
    }

    #[test]
    fn sockets_show_their_owner_and_port() {
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").expect("listens");
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").expect("binds");
        let own = std::process::id();
        let address = tcp.local_addr().expect("has an address");
        assert!(
            tcp_sockets()
                .expect("lists sockets")
                .iter()
                .any(|socket| socket.pid == own && socket.local == address && socket.state == 2)
        );
        let address = udp.local_addr().expect("has an address");
        assert!(
            udp_sockets()
                .expect("lists sockets")
                .iter()
                .any(|socket| socket.pid == own && socket.local == address)
        );
    }

    #[test]
    fn a_ping_returns() {
        let timeout = Duration::from_secs(2);
        // Hosted machines may refuse it, so only the call itself is checked.
        let _ = echo((Ipv4Addr::LOCALHOST, 0).into(), &[7; 32], timeout);
        let _ = echo((Ipv6Addr::LOCALHOST, 0).into(), &[7; 32], timeout);
    }
}
