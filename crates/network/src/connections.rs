use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;

use slothbar_core::sample::{
    Connection, ConnectionTable, ProcessKey, ProcessNetwork, ProcessNetworkTable, TcpState,
    TransportProtocol,
};
use slothbar_core::{
    Collector, CollectorError, Payload, Reading, Timestamp, Topic, Unavailable, UnavailableKind,
};

use crate::app_traffic::{Accounting, AppTraffic};
use crate::system::{self, Owners};

/// A socket as the operating system lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Socket {
    /// The owner, if the system tells.
    pub pid: Option<u32>,
    pub protocol: TransportProtocol,
    pub local: SocketAddr,
    pub remote: Option<SocketAddr>,
    pub state: Option<TcpState>,
}

/// Lists open sockets with their endpoints.
///
/// Endpoints are personal data. They are read only while a view shows them and are never stored.
#[derive(Default)]
pub struct ConnectionCollector {
    owners: Owners,
}

impl Collector for ConnectionCollector {
    fn topic(&self) -> Topic {
        Topic::Connections
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        let sockets = system::read_sockets()?;
        let owners = self.owners.look_up(&socket_owners(&sockets));
        Ok(ConnectionTable {
            connections: sockets
                .into_iter()
                .map(|socket| Connection {
                    process: socket.pid.and_then(|pid| owners.get(&pid).copied()),
                    protocol: socket.protocol,
                    local: socket.local,
                    remote: socket.remote,
                    state: socket.state,
                })
                .collect(),
        }
        .into())
    }

    fn suspend(&mut self) {
        self.owners = Owners::default();
    }
}

fn socket_owners(sockets: &[Socket]) -> HashSet<u32> {
    sockets.iter().filter_map(|socket| socket.pid).collect()
}

/// Counts open connections per process, and shows speeds while the traffic helper runs.
///
/// No system gives an ordinary program the bytes of each process, so rates and totals are
/// otherwise unavailable with a reason. They are never estimated from connection counts.
#[derive(Default)]
pub struct ProcessNetworkCollector {
    owners: Owners,
    traffic: AppTraffic,
    accounting: Accounting,
}

impl ProcessNetworkCollector {
    /// Creates a collector that uses the helper while `traffic` has a view.
    #[must_use]
    pub fn new(traffic: AppTraffic) -> Self {
        Self {
            traffic,
            ..Self::default()
        }
    }
}

impl Collector for ProcessNetworkCollector {
    fn topic(&self) -> Topic {
        Topic::ProcessNetwork
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        let report = self.traffic.take();
        let sockets = system::read_sockets()?;
        let mut wanted = socket_owners(&sockets);
        if let Ok(report) = &report {
            wanted.extend(self.accounting.wanted(report.as_ref()));
        }
        let owners = self.owners.look_up(&wanted);
        let (measured, dropped_events) = match report {
            Ok(report) => {
                let lost = report.as_ref().map_or(0, |report| report.lost_events);
                self.accounting.update(report, &owners);
                (Ok(&self.accounting), lost)
            }
            Err(reason) => {
                self.accounting = Accounting::default();
                (Err(reason), 0)
            }
        };
        Ok(ProcessNetworkTable {
            dropped_events,
            ..table(&sockets, &owners, &measured)
        }
        .into())
    }

    fn suspend(&mut self) {
        self.owners = Owners::default();
    }
}

fn table(
    sockets: &[Socket],
    owners: &HashMap<u32, ProcessKey>,
    measured: &Result<&Accounting, Unavailable>,
) -> ProcessNetworkTable {
    let mut counts: BTreeMap<ProcessKey, u32> = BTreeMap::new();
    let mut unattributed_connections = 0;
    for socket in sockets {
        let open = u32::from(socket.state.is_some_and(TcpState::is_open));
        match socket.pid.and_then(|pid| owners.get(&pid)) {
            // A process that only listens or uses UDP is listed with zero connections.
            Some(key) => *counts.entry(*key).or_default() += open,
            None => unattributed_connections += open,
        }
    }
    if let Ok(accounting) = measured {
        for process in accounting.processes() {
            counts.entry(process).or_default();
        }
    }
    // Nothing is known before the first report, which is not the same as no traffic.
    let missing = || match measured {
        Ok(_) => Unavailable::new(UnavailableKind::Pending),
        Err(reason) => reason.clone(),
    };
    let accounting = measured.as_ref().ok();
    ProcessNetworkTable {
        entries: counts
            .into_iter()
            .map(|(process, connections)| {
                let amounts = accounting.and_then(|accounting| accounting.of(process));
                let (rate, received, transmitted) = match amounts {
                    Some((rate, total)) => (
                        Reading::Available(rate),
                        Reading::Available(total.received),
                        Reading::Available(total.sent),
                    ),
                    None => (missing().into(), missing().into(), missing().into()),
                };
                ProcessNetwork {
                    process,
                    rate,
                    received,
                    transmitted,
                    connections: Reading::Available(connections),
                }
            })
            .collect(),
        unattributed: accounting
            .and_then(|accounting| accounting.unattributed())
            .map_or_else(|| missing().into(), Reading::Available),
        unattributed_connections,
        dropped_events: 0,
    }
}

#[cfg(test)]
mod tests {
    #[cfg(any(windows, target_os = "linux"))]
    use std::net::{TcpListener, TcpStream};

    use super::*;

    fn tcp(pid: Option<u32>, state: TcpState) -> Socket {
        Socket {
            pid,
            protocol: TransportProtocol::Tcp,
            local: ([127, 0, 0, 1], 1).into(),
            remote: None,
            state: Some(state),
        }
    }

    #[test]
    fn only_open_connections_count_and_unknown_owners_stay_visible() {
        let key = ProcessKey {
            pid: 7,
            started_at: 100,
        };
        let table = table(
            &[
                tcp(Some(7), TcpState::Listening),
                tcp(Some(7), TcpState::Established),
                tcp(Some(7), TcpState::Closing),
                tcp(None, TcpState::TimeWait),
                tcp(None, TcpState::Established),
                // The process ended before its start time could be read.
                tcp(Some(8), TcpState::Established),
            ],
            &HashMap::from([(7, key)]),
            &AppTraffic::default().take().map(|_| unreachable!()),
        );
        assert_eq!(table.entries.len(), 1);
        assert_eq!(table.entries[0].process, key);
        assert_eq!(table.entries[0].connections, Reading::Available(2));
        assert_eq!(table.unattributed_connections, 2);
    }

    #[test]
    fn missing_traffic_is_never_shown_as_zero() {
        let table = table(
            &[tcp(Some(7), TcpState::Established)],
            &HashMap::from([(
                7,
                ProcessKey {
                    pid: 7,
                    started_at: 1,
                },
            )]),
            &AppTraffic::default().take().map(|_| unreachable!()),
        );
        let entry = &table.entries[0];
        for reason in [
            entry.rate.reason(),
            entry.received.reason(),
            entry.transmitted.reason(),
            table.unattributed.reason(),
        ] {
            assert!(reason.expect("is unavailable").detail.is_some());
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn finds_this_process_as_the_owner_of_a_real_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("listens");
        let server = listener.local_addr().expect("has an address");
        let client = TcpStream::connect(server).expect("connects");
        let client = client.local_addr().expect("has an address");

        let clock = slothbar_core::SystemClock::new();
        let now = slothbar_core::Clock::now(&clock);
        let Payload::Connections(table) = ConnectionCollector::default()
            .collect(now)
            .expect("lists sockets")
        else {
            panic!("wrong topic");
        };
        let find = |local, state| {
            table
                .connections
                .iter()
                .find(|c| c.local == local && c.state == Some(state))
                .expect("is listed")
        };
        let own = std::process::id();
        let listening = find(server, TcpState::Listening);
        assert_eq!(listening.process.map(|key| key.pid), Some(own));
        assert_eq!(listening.remote, None);
        let established = find(client, TcpState::Established);
        assert_eq!(established.process.map(|key| key.pid), Some(own));
        assert_eq!(established.remote, Some(server));

        let Payload::ProcessNetwork(table) = ProcessNetworkCollector::default()
            .collect(now)
            .expect("counts connections")
        else {
            panic!("wrong topic");
        };
        let entry = table
            .entries
            .iter()
            .find(|entry| entry.process.pid == own)
            .expect("is listed");
        assert!(*entry.connections.value().expect("is counted") >= 1);
    }
}
