use std::net::SocketAddr;

use slothbar_core::{Collector, CollectorError, Payload, Timestamp, Topic};

use crate::system;

/// Reads addresses, gateways, name servers, link speed and Wi-Fi signal of every adapter.
///
/// These are personal data. They are read only while a view shows them and are never stored.
#[derive(Debug, Default)]
pub struct AdapterDetailsCollector(());

impl Collector for AdapterDetailsCollector {
    fn topic(&self) -> Topic {
        Topic::AdapterDetails
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        system::read_details().map(Payload::from)
    }
}

/// What the system knows about the way to the internet, without sending anything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct LinkState {
    /// Whether any adapter is connected, or `None` if unknown.
    pub connected: Option<bool>,
    /// Whether there is a default route, or `None` if unknown.
    pub default_route: Option<bool>,
    /// The preferred gateway.
    pub gateway: Option<SocketAddr>,
    /// The system's name servers, most preferred first.
    pub dns_servers: Vec<SocketAddr>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InterfaceSource, SystemInterfaces};

    #[test]
    fn details_and_counters_agree_on_identity_and_kind() {
        let details = system::read_details().expect("lists adapters");
        let counters = SystemInterfaces::default().read().expect("lists adapters");
        assert!(!counters.is_empty(), "every system has a loopback adapter");
        for interface in counters {
            let details = details
                .adapters
                .iter()
                .find(|adapter| adapter.id == interface.id)
                .expect("same identity");
            assert_eq!(details.name, interface.name);
            assert_eq!(details.kind, interface.kind);
        }
    }

    #[test]
    fn link_state_can_be_read() {
        system::link_state().expect("reads the routes");
    }
}
