use slothbar_core::SourceId;
use slothbar_core::sample::{InterfaceKind, InterfaceSample, ResolvedSelection};
use slothbar_core::settings::InterfaceSelection;

/// Decides which interfaces make up the headline rate, and says why.
///
/// `routed` lists the interfaces with a default route, and is empty if they are not known.
/// Automatic selection never adds up two interfaces that may carry the same bytes.
#[must_use]
pub fn resolve(
    choice: &InterfaceSelection,
    interfaces: &[InterfaceSample],
    routed: &[SourceId],
) -> ResolvedSelection {
    let pick = |accept: &dyn Fn(&InterfaceSample) -> bool| -> Vec<&InterfaceSample> {
        interfaces
            .iter()
            .filter(|interface| interface.connected.value() != Some(&false) && accept(interface))
            .collect()
    };
    let automatic = |allowed: &dyn Fn(&InterfaceSample) -> bool| {
        let has_route = |i: &InterfaceSample| routed.contains(&i.id);
        let physical = pick(&|i| i.kind.is_physical() && allowed(i));
        // A route through a virtual switch hides which physical adapter it uses.
        let switched = interfaces
            .iter()
            .any(|i| i.kind == InterfaceKind::Virtual && has_route(i));
        let online: Vec<_> = physical
            .iter()
            .copied()
            .filter(|i| has_route(i) && !switched)
            .collect();
        if !online.is_empty() {
            return ("Physical adapters that lead to the internet", online);
        }
        if !physical.is_empty() {
            return ("Connected physical adapters", physical);
        }
        let unknown = pick(&|i| i.kind == InterfaceKind::Unknown && allowed(i));
        if !unknown.is_empty() {
            return ("No physical adapter was recognized", unknown);
        }
        // Inside a container or virtual machine the only way out is a virtual adapter.
        let virtual_route =
            pick(&|i| i.kind == InterfaceKind::Virtual && has_route(i) && allowed(i));
        if !virtual_route.is_empty() {
            return ("No physical adapter was recognized", virtual_route);
        }
        (
            "Only a VPN is connected",
            pick(&|i| i.kind == InterfaceKind::Vpn && allowed(i)),
        )
    };
    let (why, chosen) = match choice {
        InterfaceSelection::Automatic => automatic(&|_| true),
        InterfaceSelection::Except(ids) => automatic(&|i| !ids.contains(&i.id)),
        InterfaceSelection::Physical => ("Physical adapters only", pick(&|i| i.kind.is_physical())),
        InterfaceSelection::Only(ids) => ("Chosen in Settings", pick(&|i| ids.contains(&i.id))),
    };
    if chosen.is_empty() {
        return ResolvedSelection {
            ids: Vec::new(),
            explanation: "No matching adapter is connected".to_owned(),
        };
    }
    let names: Vec<_> = chosen
        .iter()
        .map(|interface| interface.name.as_str())
        .collect();
    ResolvedSelection {
        explanation: format!("{why}: {}", names.join(", ")),
        ids: chosen
            .iter()
            .map(|interface| interface.id.clone())
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::{CounterStep, Reading};

    use super::*;

    fn interface(name: &str, kind: InterfaceKind) -> InterfaceSample {
        InterfaceSample {
            id: SourceId::new(name),
            name: name.to_owned(),
            kind,
            connected: Reading::Available(true),
            connected_since: Reading::pending(),
            received_total: 0,
            transmitted_total: 0,
            received: CounterStep::Baseline,
            transmitted: CounterStep::Baseline,
        }
    }

    fn chosen(choice: &InterfaceSelection, list: &[InterfaceSample], routed: &[&str]) -> String {
        let routed: Vec<_> = routed.iter().map(SourceId::new).collect();
        let ids = resolve(choice, list, &routed).ids;
        ids.iter()
            .map(SourceId::as_str)
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn automatic_selection_does_not_count_the_same_bytes_twice() {
        use InterfaceKind::{Ethernet, Loopback, Virtual, Vpn, WiFi};
        let auto = InterfaceSelection::Automatic;
        let list = [
            interface("eth", Ethernet),
            interface("lab", Ethernet),
            interface("wifi", WiFi),
            interface("vpn", Vpn),
            interface("docker", Virtual),
            interface("lo", Loopback),
        ];
        for (routed, expected, why) in [
            (
                &["eth"][..],
                "eth",
                "a second network without internet access",
            ),
            (&["eth", "wifi"], "eth wifi", "two ways to the internet"),
            (&["eth", "vpn"], "eth", "a VPN on top of the cable"),
            (&["vpn"], "eth lab wifi", "a VPN that replaced the route"),
            (
                &["docker"],
                "eth lab wifi",
                "a virtual switch on top of an adapter",
            ),
            (
                &["docker", "wifi"],
                "eth lab wifi",
                "a switch hides its adapter",
            ),
            (&[], "eth lab wifi", "offline or unknown routes"),
        ] {
            assert_eq!(chosen(&auto, &list, routed), expected, "{why}");
        }
        assert_eq!(chosen(&auto, &list[3..], &["docker"]), "docker");
        assert_eq!(chosen(&auto, &list[3..], &["vpn"]), "vpn");
    }

    #[test]
    fn explicit_choices_ignore_routes() {
        let list = [
            interface("eth", InterfaceKind::Ethernet),
            interface("lab", InterfaceKind::Ethernet),
        ];
        let except = InterfaceSelection::Except(vec![SourceId::new("eth")]);
        assert_eq!(chosen(&except, &list, &["eth"]), "lab");
        let only = InterfaceSelection::Only(vec![SourceId::new("lab")]);
        assert_eq!(chosen(&only, &list, &["eth"]), "lab");
        assert_eq!(
            chosen(&InterfaceSelection::Physical, &list, &["eth"]),
            "eth lab"
        );
    }
}
