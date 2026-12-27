use slothbar_core::sample::{InterfaceKind, InterfaceSample, ResolvedSelection};
use slothbar_core::settings::InterfaceSelection;

/// Decides which interfaces make up the headline rate, and says why.
#[must_use]
pub fn resolve(choice: &InterfaceSelection, interfaces: &[InterfaceSample]) -> ResolvedSelection {
    let pick = |accept: &dyn Fn(&InterfaceSample) -> bool| -> Vec<&InterfaceSample> {
        interfaces
            .iter()
            .filter(|interface| interface.connected.value() != Some(&false) && accept(interface))
            .collect()
    };
    let automatic = |allowed: &dyn Fn(&InterfaceSample) -> bool| {
        let physical = pick(&|i| i.kind.is_physical() && allowed(i));
        if !physical.is_empty() {
            return ("Connected physical adapters", physical);
        }
        let unknown = pick(&|i| i.kind == InterfaceKind::Unknown && allowed(i));
        if !unknown.is_empty() {
            return ("No physical adapter was recognized", unknown);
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
