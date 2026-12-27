//! What the helper and SlothBar say to each other, and how network events are read.
//!
//! The helper is the only part of SlothBar that runs with administrator rights. It takes no
//! instructions: it gets the name of a pipe when it starts, writes byte counts to it once a second,
//! and ends when the other side closes it. Addresses are used only to leave out traffic that stays
//! inside the computer, and are never sent.

use std::io::{self, Read};
use std::time::Duration;

/// The helper's file name. It is in the same folder as SlothBar.
pub const FILE_NAME: &str = "slothbar-traffic-helper.exe";
/// How often the helper reports, also when nothing was transferred.
pub const INTERVAL: Duration = Duration::from_secs(1);

const TRAFFIC: u8 = 1;
const FAILED: u8 = 2;
/// More processes than Windows runs at a time, so that a damaged length cannot use up the memory.
const MAX_PROCESSES: u32 = 65_536;

/// Bytes that a process transferred, without the headers of the network protocols.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bytes {
    /// Bytes received.
    pub received: u64,
    /// Bytes sent.
    pub sent: u64,
}

impl Bytes {
    /// Adds another amount.
    pub const fn add(&mut self, other: Self) {
        self.received = self.received.saturating_add(other.received);
        self.sent = self.sent.saturating_add(other.sent);
    }
}

/// What happened since the previous report.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Traffic {
    /// The time that the report covers.
    pub elapsed: Duration,
    /// Events that Windows dropped, so the byte counts are too low.
    pub lost_events: u64,
    /// Process ids that transferred something.
    pub processes: Vec<(u32, Bytes)>,
}

/// One report of the helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// Bytes per process.
    Traffic(Traffic),
    /// Measuring is not possible, with the Windows error code. The helper ends after it.
    Failed(u32),
}

impl Message {
    /// The bytes that are written to the pipe.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        match self {
            Self::Traffic(traffic) => {
                bytes.push(TRAFFIC);
                let elapsed = u64::try_from(traffic.elapsed.as_micros()).unwrap_or(u64::MAX);
                bytes.extend(elapsed.to_le_bytes());
                bytes.extend(traffic.lost_events.to_le_bytes());
                let count = traffic.processes.len().min(MAX_PROCESSES as usize);
                bytes.extend((count as u32).to_le_bytes());
                for (pid, amount) in &traffic.processes[..count] {
                    bytes.extend(pid.to_le_bytes());
                    bytes.extend(amount.received.to_le_bytes());
                    bytes.extend(amount.sent.to_le_bytes());
                }
            }
            Self::Failed(code) => {
                bytes.push(FAILED);
                bytes.extend(code.to_le_bytes());
            }
        }
        bytes
    }

    /// Reads one report.
    ///
    /// # Errors
    ///
    /// Returns an error if the pipe ends or contains something else.
    pub fn read_from(source: &mut impl Read) -> io::Result<Self> {
        let [kind] = read(source)?;
        match kind {
            TRAFFIC => {
                let elapsed = Duration::from_micros(u64::from_le_bytes(read(source)?));
                let lost_events = u64::from_le_bytes(read(source)?);
                let count = u32::from_le_bytes(read(source)?);
                if count > MAX_PROCESSES {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                let processes = (0..count)
                    .map(|_| {
                        Ok((
                            u32::from_le_bytes(read(source)?),
                            Bytes {
                                received: u64::from_le_bytes(read(source)?),
                                sent: u64::from_le_bytes(read(source)?),
                            },
                        ))
                    })
                    .collect::<io::Result<_>>()?;
                Ok(Self::Traffic(Traffic {
                    elapsed,
                    lost_events,
                    processes,
                }))
            }
            FAILED => Ok(Self::Failed(u32::from_le_bytes(read(source)?))),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

fn read<const N: usize>(source: &mut impl Read) -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    source.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Reads an event of the `Microsoft-Windows-Kernel-Network` provider: the process that owns the
/// connection and what it transferred. `None` for other events and for traffic inside the computer.
///
/// The process in the event's header is not used, because Windows logs some events on the thread
/// of another process.
///
/// The layout is the one in Microsoft's own reader:
/// <https://github.com/microsoft/Tx/blob/master/Generated/Microsoft_Windows_Kernel_Network.cs>.
#[must_use]
pub fn transfer(event: u16, data: &[u8]) -> Option<(u32, Bytes)> {
    // TCP over IPv4 and IPv6, then UDP over IPv4 and IPv6.
    let (sent, address_length) = match event {
        10 | 42 => (true, 4),
        11 | 43 => (false, 4),
        26 | 58 => (true, 16),
        27 | 59 => (false, 16),
        _ => return None,
    };
    let number = |offset: usize| {
        let bytes = data.get(offset..offset + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    let pid = number(0)?;
    let size = u64::from(number(4)?);
    let destination = data.get(8..8 + address_length)?;
    let source = data.get(8 + address_length..8 + 2 * address_length)?;
    // A connection to an own address never leaves the computer.
    if destination == source || is_loopback(destination) || is_loopback(source) {
        return None;
    }
    Some((
        pid,
        if sent {
            Bytes {
                received: 0,
                sent: size,
            }
        } else {
            Bytes {
                received: size,
                sent: 0,
            }
        },
    ))
}

fn is_loopback(address: &[u8]) -> bool {
    match address {
        [first, _, _, _] => *first == 127,
        [zeros @ .., last] => *last == 1 && zeros.iter().all(|byte| *byte == 0),
        [] => false,
    }
}

/// The pipe with this identifier, or `None` if the identifier is not one that SlothBar makes.
///
/// The helper gets the identifier from a program without administrator rights, so it accepts
/// nothing that could lead to another file or computer.
#[must_use]
pub fn pipe_path(identifier: &str) -> Option<String> {
    (identifier.len() == 32
        && identifier
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
    .then(|| format!(r"\\.\pipe\slothbar-traffic-{identifier}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(pid: u32, size: u32, destination: &[u8], source: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend(pid.to_le_bytes());
        data.extend(size.to_le_bytes());
        data.extend(destination);
        data.extend(source);
        // Ports, sequence number and connection.
        data.extend([0; 12]);
        data
    }

    #[test]
    fn reports_survive_the_pipe() {
        for message in [
            Message::Failed(5),
            Message::Traffic(Traffic::default()),
            Message::Traffic(Traffic {
                elapsed: Duration::from_millis(1003),
                lost_events: 7,
                processes: vec![(
                    4,
                    Bytes {
                        received: u64::MAX,
                        sent: 1,
                    },
                )],
            }),
        ] {
            let bytes = message.encode();
            assert_eq!(
                Message::read_from(&mut bytes.as_slice()).expect("reads"),
                message
            );
            assert!(Message::read_from(&mut &bytes[..bytes.len() - 1]).is_err());
        }
    }

    #[test]
    fn a_damaged_report_is_refused() {
        assert!(Message::read_from(&mut [9_u8; 40].as_slice()).is_err());
        let mut bytes = Message::Traffic(Traffic::default()).encode();
        bytes[17..21].fill(0xff);
        assert!(Message::read_from(&mut bytes.as_slice()).is_err());
    }

    #[test]
    fn transfers_go_to_the_owner_in_the_right_direction() {
        let v4 = event(77, 1460, &[93, 184, 215, 14], &[192, 168, 1, 5]);
        let mut remote = [0; 16];
        remote[0] = 0x20;
        let v6 = event(78, 500, &remote, &[0xfe; 16]);
        for (id, data, pid, received, sent) in [
            (10, &v4, 77, 0, 1460),
            (11, &v4, 77, 1460, 0),
            (42, &v4, 77, 0, 1460),
            (43, &v4, 77, 1460, 0),
            (26, &v6, 78, 0, 500),
            (27, &v6, 78, 500, 0),
            (58, &v6, 78, 0, 500),
            (59, &v6, 78, 500, 0),
        ] {
            assert_eq!(
                transfer(id, data),
                Some((pid, Bytes { received, sent })),
                "event {id}"
            );
        }
        // Connecting, retransmitting and copying inside Windows are not transfers of their own.
        for id in [12, 13, 14, 15, 18] {
            assert_eq!(transfer(id, &v4), None);
        }
        assert_eq!(transfer(10, &v4[..15]), None);
        assert_eq!(transfer(26, &v4), None);
    }

    #[test]
    fn traffic_inside_the_computer_does_not_count() {
        let own = [192, 168, 1, 5];
        let mut v6 = [0; 16];
        v6[15] = 1;
        assert_eq!(
            transfer(10, &event(1, 9, &[127, 0, 0, 1], &[127, 0, 0, 1])),
            None
        );
        assert_eq!(transfer(10, &event(1, 9, &own, &own)), None);
        assert_eq!(transfer(27, &event(1, 9, &v6, &v6)), None);
        // Ends in the same number, but is another computer.
        assert!(transfer(10, &event(1, 9, &[1, 0, 0, 127], &own)).is_some());
    }

    #[test]
    fn only_own_pipes_are_opened() {
        let good = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            pipe_path(good).as_deref(),
            Some(r"\\.\pipe\slothbar-traffic-0123456789abcdef0123456789abcdef")
        );
        for bad in [
            "",
            "..",
            &good[1..],
            r"..\..\..\..\..\Windows\file.0000",
            &good.to_uppercase(),
        ] {
            assert_eq!(pipe_path(bad), None);
        }
    }
}
