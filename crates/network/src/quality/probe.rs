//! Sending one probe and waiting for its answer.

use std::io;
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use slothbar_core::{Unavailable, UnavailableKind};

/// The result of one probe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    /// An answer arrived after this time.
    Answered(Duration),
    /// No answer arrived in time.
    Lost,
    /// Nothing could be sent, so the result says nothing about the connection.
    Unusable(Unavailable),
}

/// Sends probes, or replays them in a test. Every call returns within its timeout.
pub(super) trait Prober: Send + Sync {
    /// Sends one ping. The port is ignored.
    fn echo(&self, address: SocketAddr, timeout: Duration) -> Outcome;
    /// Opens and closes one TCP connection.
    fn connect(&self, address: SocketAddr, timeout: Duration) -> Outcome;
    /// Sends one query to a name server.
    fn query(&self, server: SocketAddr, name: &str, timeout: Duration) -> Outcome;
    /// Looks a name up the way every other program does.
    fn look_up(&self, name: &str, timeout: Duration) -> Option<IpAddr>;
}

/// Probes the real network.
pub(super) struct SystemProber;

impl Prober for SystemProber {
    fn echo(&self, address: SocketAddr, timeout: Duration) -> Outcome {
        echo(address, timeout)
    }

    fn connect(&self, address: SocketAddr, timeout: Duration) -> Outcome {
        let started = Instant::now();
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(_) => Outcome::Answered(started.elapsed()),
            // The computer answered that nothing listens there, which takes one round trip too.
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                Outcome::Answered(started.elapsed())
            }
            Err(_) => Outcome::Lost,
        }
    }

    fn query(&self, server: SocketAddr, name: &str, timeout: Duration) -> Outcome {
        match super::dns::query(server, name, timeout) {
            Ok(time) => Outcome::Answered(time),
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => Outcome::Unusable(
                Unavailable::new(UnavailableKind::Error)
                    .with_detail("The name to look up is not valid"),
            ),
            Err(_) => Outcome::Lost,
        }
    }

    fn look_up(&self, name: &str, timeout: Duration) -> Option<IpAddr> {
        look_up(name, timeout)
    }
}

/// Lookups that may wait at the same time. The system cannot cancel one, and it can take half a
/// minute to fail, so without a limit they would pile up during an outage.
const MAX_LOOKUPS: usize = 4;
static LOOKUPS: AtomicUsize = AtomicUsize::new(0);

fn look_up(name: &str, timeout: Duration) -> Option<IpAddr> {
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            LOOKUPS.fetch_sub(1, Ordering::Relaxed);
        }
    }

    if LOOKUPS.fetch_add(1, Ordering::Relaxed) >= MAX_LOOKUPS {
        LOOKUPS.fetch_sub(1, Ordering::Relaxed);
        return None;
    }
    let running = Running;
    let (sender, receiver) = mpsc::channel();
    let name = name.to_owned();
    thread::Builder::new()
        .name("look-up".to_owned())
        .spawn(move || {
            let _running = running;
            let addresses: Vec<_> = (name.as_str(), 0)
                .to_socket_addrs()
                .map(|addresses| addresses.map(|address| address.ip()).collect())
                .unwrap_or_default();
            // IPv4 first, because a computer can have an IPv6 address without IPv6 internet.
            let address = addresses
                .iter()
                .find(|address| address.is_ipv4())
                .or(addresses.first())
                .copied();
            // The caller may have stopped waiting.
            let _ = sender.send(address);
        })
        .ok()?;
    receiver.recv_timeout(timeout).ok().flatten()
}

#[cfg(windows)]
fn echo(address: SocketAddr, timeout: Duration) -> Outcome {
    let started = Instant::now();
    // Windows reports whole milliseconds, which is too coarse for jitter on a local network.
    match slothbar_native::network::echo(address, &PAYLOAD, timeout) {
        Some(true) => Outcome::Answered(started.elapsed()),
        Some(false) => Outcome::Lost,
        None => Outcome::Unusable(
            Unavailable::new(UnavailableKind::Unsupported)
                .with_detail("This system offers no ping")
                .with_recovery("Add a port to the address, as in 1.1.1.1:443"),
        ),
    }
}

/// What a ping carries. It is the same everywhere and says nothing about this computer.
const PAYLOAD: [u8; 32] = *b"abcdefghijklmnopqrstuvwabcdefghi";

#[cfg(unix)]
fn echo(address: SocketAddr, timeout: Duration) -> Outcome {
    match unix_echo(address, timeout) {
        Ok(time) => Outcome::Answered(time),
        Err(error) => match error.kind() {
            io::ErrorKind::PermissionDenied => Outcome::Unusable(
                Unavailable::new(UnavailableKind::PermissionDenied)
                    .with_detail("This system does not let programs send pings")
                    .with_recovery("Add a port to the address, as in 1.1.1.1:443"),
            ),
            _ => Outcome::Lost,
        },
    }
}

/// Uses the unprivileged ping sockets of Linux and macOS.
#[cfg(unix)]
fn unix_echo(address: SocketAddr, timeout: Duration) -> io::Result<Duration> {
    use std::io::Read;
    use std::sync::atomic::AtomicU16;

    use socket2::{Domain, Protocol, Socket, Type};

    static SEQUENCE: AtomicU16 = AtomicU16::new(1);

    let (domain, protocol, request, reply) = if address.is_ipv4() {
        (Domain::IPV4, Protocol::ICMPV4, 8, 0)
    } else {
        (Domain::IPV6, Protocol::ICMPV6, 128, 129)
    };
    let mut socket = Socket::new(domain, Type::DGRAM, Some(protocol)).map_err(|error| {
        // Linux says "protocol not supported" on some systems where the user's group is missing.
        if error.kind() == io::ErrorKind::PermissionDenied {
            io::ErrorKind::PermissionDenied.into()
        } else {
            error
        }
    })?;
    // Connected, so only answers from this address arrive.
    let mut target = address;
    target.set_port(0);
    socket.connect(&target.into())?;

    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let packet = echo_request(request, sequence);
    let started = Instant::now();
    socket.send(&packet)?;
    let mut answer = [0; 256];
    loop {
        let left = timeout
            .checked_sub(started.elapsed())
            .filter(|left| !left.is_zero())
            .ok_or(io::ErrorKind::TimedOut)?;
        socket.set_read_timeout(Some(left))?;
        let length = socket.read(&mut answer)?;
        if is_reply(&answer[..length], reply, sequence) {
            return Ok(started.elapsed());
        }
    }
}

#[cfg(unix)]
fn echo_request(kind: u8, sequence: u16) -> [u8; 40] {
    let mut packet = [0; 40];
    packet[0] = kind;
    packet[6..8].copy_from_slice(&sequence.to_be_bytes());
    packet[8..].copy_from_slice(&PAYLOAD);
    // The system fills in the identifier and, for IPv6, the checksum.
    let checksum = checksum(&packet);
    packet[2..4].copy_from_slice(&checksum.to_be_bytes());
    packet
}

/// The internet checksum of RFC 1071.
#[cfg(unix)]
fn checksum(packet: &[u8]) -> u16 {
    let mut sum: u32 = packet
        .chunks(2)
        .map(|pair| u32::from(pair[0]) << 8 | u32::from(pair.get(1).copied().unwrap_or(0)))
        .sum();
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg(unix)]
fn is_reply(packet: &[u8], kind: u8, sequence: u16) -> bool {
    // macOS puts the IPv4 header in front. An ICMP reply never starts with the digit 4.
    let packet = match packet.first() {
        Some(first) if first >> 4 == 4 => packet
            .get(usize::from(first & 0x0f) * 4..)
            .unwrap_or_default(),
        _ => packet,
    };
    packet.len() >= 8 && packet[0] == kind && packet[6..8] == sequence.to_be_bytes()
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use super::*;

    const TIMEOUT: Duration = Duration::from_secs(5);

    #[test]
    fn a_refused_connection_is_an_answer() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("binds");
        let address = listener.local_addr().expect("has an address");
        let answered = |outcome| matches!(outcome, Outcome::Answered(_));
        assert!(answered(SystemProber.connect(address, TIMEOUT)));
        drop(listener);
        assert!(answered(SystemProber.connect(address, TIMEOUT)));
    }

    #[test]
    fn this_computer_answers_a_ping_where_pings_are_allowed() {
        match SystemProber.echo(([127, 0, 0, 1], 0).into(), TIMEOUT) {
            Outcome::Answered(time) => assert!(time < TIMEOUT),
            // Common in containers and on hosted build machines.
            Outcome::Unusable(reason) => assert!(reason.recovery.is_some()),
            Outcome::Lost => panic!("the loopback address did not answer"),
        }
    }

    #[test]
    fn names_are_looked_up_within_the_timeout() {
        let address = SystemProber
            .look_up("localhost", TIMEOUT)
            .expect("resolves");
        assert!(address.is_loopback());
    }

    #[cfg(unix)]
    #[test]
    fn replies_are_recognized_with_and_without_an_ip_header() {
        let mut packet = echo_request(0, 513).to_vec();
        assert_eq!(checksum(&packet), 0, "a correct packet sums to zero");
        assert!(is_reply(&packet, 0, 513));
        assert!(!is_reply(&packet, 0, 514));
        packet.splice(0..0, [0x45].into_iter().chain([0; 19]));
        assert!(is_reply(&packet, 0, 513));
        assert!(!is_reply(&[0x4f], 0, 513));
    }
}
