//! Just enough of the DNS protocol to time a name server.

use std::hash::{BuildHasher, RandomState};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const HEADER: usize = 12;

/// Asks `server` for the address of `name` and returns the time until it answered.
///
/// An answer that the name does not exist still proves that the server works.
pub(super) fn query(server: SocketAddr, name: &str, timeout: Duration) -> io::Result<Duration> {
    // Randomly seeded for each call, so that nobody can guess the number and forge an answer.
    let id = RandomState::new().hash_one(name) as u16;
    let request = request(id, name)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a valid name"))?;
    let any: SocketAddr = if server.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let socket = UdpSocket::bind(any)?;
    // A connected socket receives only from this server.
    socket.connect(server)?;
    let started = Instant::now();
    socket.send(&request)?;
    let mut answer = [0; 1500];
    loop {
        let left = timeout
            .checked_sub(started.elapsed())
            .filter(|left| !left.is_zero())
            .ok_or(io::ErrorKind::TimedOut)?;
        socket.set_read_timeout(Some(left))?;
        let length = socket.recv(&mut answer)?;
        match read_answer(id, &answer[..length]) {
            Some(true) => return Ok(started.elapsed()),
            Some(false) => return Err(io::Error::other("the server could not answer")),
            // Not an answer to this question.
            None => {}
        }
    }
}

fn request(id: u16, name: &str) -> Option<Vec<u8>> {
    let mut packet = Vec::with_capacity(HEADER + name.len() + 6);
    packet.extend(id.to_be_bytes());
    // Recursion desired, one question.
    packet.extend([0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.trim_end_matches('.').split('.') {
        let length = u8::try_from(label.len())
            .ok()
            .filter(|length| (1..=63).contains(length))?;
        if !label.is_ascii() {
            return None;
        }
        packet.push(length);
        packet.extend(label.as_bytes());
    }
    if packet.len() > HEADER + 254 {
        return None;
    }
    // End of the name, type A, class IN.
    packet.extend([0, 0, 1, 0, 1]);
    Some(packet)
}

/// Whether the server resolved the question, or `None` if this is not its answer.
fn read_answer(id: u16, packet: &[u8]) -> Option<bool> {
    if packet.len() < HEADER || packet[..2] != id.to_be_bytes() || packet[2] & 0x80 == 0 {
        return None;
    }
    // 0 is success and 3 means that the name does not exist.
    Some(matches!(packet[3] & 0x0f, 0 | 3))
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    /// Answers each packet with the given response codes in turn.
    fn server(replies: Vec<Vec<u8>>) -> SocketAddr {
        let socket = UdpSocket::bind("127.0.0.1:0").expect("binds");
        let address = socket.local_addr().expect("has an address");
        thread::spawn(move || {
            let mut packet = [0; 512];
            let (length, client) = socket.recv_from(&mut packet).expect("receives");
            assert_eq!(&packet[12..length], b"\x07example\x03com\0\0\x01\0\x01");
            for reply in replies {
                let mut answer = packet[..length].to_vec();
                answer[2..2 + reply.len()].copy_from_slice(&reply);
                socket.send_to(&answer, client).expect("answers");
            }
        });
        address
    }

    #[test]
    fn an_answer_is_timed_even_if_the_name_does_not_exist() {
        for code in [0x80, 0x83] {
            query(
                server(vec![vec![0x81, code]]),
                "example.com",
                Duration::from_secs(5),
            )
            .expect("answers");
        }
    }

    #[test]
    fn a_failing_server_is_not_a_working_one() {
        let server = server(vec![vec![0x81, 0x82]]);
        assert!(query(server, "example.com", Duration::from_secs(5)).is_err());
    }

    #[test]
    fn unrelated_packets_are_skipped() {
        // The first reply is a question and not an answer.
        let server = server(vec![vec![0x01, 0x00], vec![0x81, 0x80]]);
        query(server, "example.com", Duration::from_secs(5)).expect("answers");
    }

    #[test]
    fn silence_ends_after_the_timeout() {
        let socket = UdpSocket::bind("127.0.0.1:0").expect("binds");
        let address = socket.local_addr().expect("has an address");
        let started = Instant::now();
        assert!(query(address, "example.com", Duration::from_millis(100)).is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn invalid_names_are_refused() {
        for name in ["", "a..b", &"a".repeat(64), "ü.example"] {
            assert!(request(1, name).is_none(), "{name}");
        }
    }
}
