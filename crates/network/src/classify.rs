use slothbar_core::sample::InterfaceKind;

/// Classifies an interface by its name.
///
/// Names are a convention and not a guarantee. Native collectors should use the interface type
/// that the operating system reports and fall back to this.
#[must_use]
pub fn classify(name: &str) -> InterfaceKind {
    let name = name.to_ascii_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| name.starts_with(prefix));
    let contains = |parts: &[&str]| parts.iter().any(|part| name.contains(part));

    // Order matters: "vEthernet" and "OpenVPN Wi-Fi" must not match a physical kind.
    if name == "lo" || name == "lo0" || name.contains("loopback") {
        InterfaceKind::Loopback
    } else if starts(&[
        "tun",
        "tap",
        "wg",
        "ppp",
        "utun",
        "ipsec",
        "tailscale",
        "zt",
    ]) || contains(&["vpn", "wireguard", "wintun"])
    {
        InterfaceKind::Vpn
    } else if starts(&[
        "veth",
        "docker",
        "br-",
        "virbr",
        "vmnet",
        "vboxnet",
        "bridge",
        "awdl",
        "llw",
        "anpi",
        "ap1",
        "dummy",
        "local area connection*",
    ]) || contains(&["virtual", "hyper-v", "vmware"])
    {
        InterfaceKind::Virtual
    } else if starts(&["wl", "wi-fi", "wifi"]) || contains(&["wireless"]) {
        InterfaceKind::WiFi
    } else if starts(&["ww", "rmnet", "pdp_ip", "cellular", "mobile"]) {
        InterfaceKind::Mobile
    } else if starts(&["eth", "en", "local area connection"]) {
        InterfaceKind::Ethernet
    } else {
        InterfaceKind::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_common_names_on_each_system() {
        for (name, kind) in [
            ("Ethernet 2", InterfaceKind::Ethernet),
            ("Wi-Fi", InterfaceKind::WiFi),
            ("vEthernet (WSL)", InterfaceKind::Virtual),
            ("Local Area Connection* 9", InterfaceKind::Virtual),
            ("Loopback Pseudo-Interface 1", InterfaceKind::Loopback),
            ("Cellular", InterfaceKind::Mobile),
            ("enp3s0", InterfaceKind::Ethernet),
            ("wlan0", InterfaceKind::WiFi),
            ("docker0", InterfaceKind::Virtual),
            ("utun3", InterfaceKind::Vpn),
            ("ProtonVPN", InterfaceKind::Vpn),
            ("mystery", InterfaceKind::Unknown),
        ] {
            assert_eq!(classify(name), kind, "{name}");
        }
    }
}
