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

/// What Windows says about an interface.
#[cfg(any(windows, test))]
pub(crate) struct WindowsFacts<'a> {
    /// The interface type assigned by IANA.
    pub interface_type: u32,
    /// An `NDIS_PHYSICAL_MEDIUM` value.
    pub physical_medium: i32,
    /// Whether the driver says it is hardware.
    pub hardware: bool,
    /// The name, which the user can change and Windows translates.
    pub name: &'a str,
    /// The driver's description, which is not translated.
    pub description: &'a str,
}

#[cfg(any(windows, test))]
pub(crate) const IF_TYPE_LOOPBACK: u32 = 24;

/// Classifies an interface by its type, and uses names only to tell software adapters apart.
#[cfg(any(windows, test))]
pub(crate) fn classify_windows(facts: &WindowsFacts<'_>) -> InterfaceKind {
    const ETHERNET: u32 = 6;
    const PPP: u32 = 23;
    const WIFI: u32 = 71;
    const TUNNEL: u32 = 131;
    const MOBILE: [u32; 2] = [243, 244];
    const BLUETOOTH_MEDIUM: i32 = 10;

    let description = facts.description.to_ascii_lowercase();
    let described_as = |parts: &[&str]| parts.iter().any(|part| description.contains(part));
    match facts.interface_type {
        IF_TYPE_LOOPBACK => InterfaceKind::Loopback,
        kind if MOBILE.contains(&kind) => InterfaceKind::Mobile,
        PPP | TUNNEL => InterfaceKind::Vpn,
        // VPN drivers often present themselves as Ethernet, and some even as hardware.
        _ if described_as(&[
            "vpn",
            "wireguard",
            "wintun",
            "tap-windows",
            "tailscale",
            "zerotier",
            "tunnel",
            "anyconnect",
            "fortinet",
            "pangp",
        ]) =>
        {
            InterfaceKind::Vpn
        }
        // Wi-Fi Direct and hosted networks share the radio of the real adapter.
        _ if !facts.hardware || described_as(&["virtual", "vmware", "loopback"]) => {
            match classify(facts.name) {
                InterfaceKind::Vpn => InterfaceKind::Vpn,
                _ => InterfaceKind::Virtual,
            }
        }
        // A phone or headset. It carries internet traffic only when nothing better is connected.
        _ if facts.physical_medium == BLUETOOTH_MEDIUM => InterfaceKind::Unknown,
        WIFI => InterfaceKind::WiFi,
        ETHERNET => InterfaceKind::Ethernet,
        _ => InterfaceKind::Unknown,
    }
}

/// What Linux says about an interface in `/sys/class/net`.
#[cfg(any(target_os = "linux", test))]
pub(crate) struct LinuxFacts<'a> {
    pub name: &'a str,
    /// The hardware type, an `ARPHRD` value.
    pub hardware_type: Option<u32>,
    /// `DEVTYPE` in `uevent`.
    pub device_type: Option<&'a str>,
    /// Whether it has a radio.
    pub wireless: bool,
    /// Whether it belongs to a device on a bus.
    pub has_device: bool,
    /// For devices that a program created: whether it carries Ethernet frames, as virtual
    /// machines need, and not only IP packets, as VPNs do.
    pub tap: Option<bool>,
}

/// Classifies an interface by its driver, and uses the name only for what the driver leaves open.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn classify_linux(facts: &LinuxFacts<'_>) -> InterfaceKind {
    const PPP: u32 = 512;
    const LOOPBACK: u32 = 772;
    const NONE: u32 = 65534;

    let by_name = classify(facts.name);
    match (facts.hardware_type, facts.device_type) {
        (Some(LOOPBACK), _) => InterfaceKind::Loopback,
        (_, Some("wwan")) => InterfaceKind::Mobile,
        (_, Some("wireguard")) => InterfaceKind::Vpn,
        (_, Some("wlan")) => InterfaceKind::WiFi,
        (_, Some("bluetooth")) => InterfaceKind::Unknown,
        (Some(PPP), _) if by_name != InterfaceKind::Mobile => InterfaceKind::Vpn,
        _ if facts.wireless => InterfaceKind::WiFi,
        _ if facts.tap == Some(false) => InterfaceKind::Vpn,
        _ if facts.has_device => match by_name {
            InterfaceKind::Mobile => InterfaceKind::Mobile,
            _ => InterfaceKind::Ethernet,
        },
        _ if by_name == InterfaceKind::Vpn => InterfaceKind::Vpn,
        (Some(NONE), _) => InterfaceKind::Vpn,
        _ => InterfaceKind::Virtual,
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

    #[test]
    fn windows_types_win_over_renamed_and_translated_adapters() {
        let facts = |interface_type, hardware, name, description| WindowsFacts {
            interface_type,
            physical_medium: 0,
            hardware,
            name,
            description,
        };
        for (facts, kind) in [
            (
                facts(6, true, "Office", "Realtek PCIe GbE Family Controller"),
                InterfaceKind::Ethernet,
            ),
            (
                facts(71, true, "WLAN", "Intel(R) Wi-Fi 6 AX201 160MHz"),
                InterfaceKind::WiFi,
            ),
            (
                facts(
                    71,
                    false,
                    "LAN-Verbindung* 2",
                    "Microsoft Wi-Fi Direct Virtual Adapter",
                ),
                InterfaceKind::Virtual,
            ),
            (
                facts(
                    6,
                    false,
                    "vEthernet (Default Switch)",
                    "Hyper-V Virtual Ethernet Adapter",
                ),
                InterfaceKind::Virtual,
            ),
            (
                facts(53, false, "work", "WireGuard Tunnel"),
                InterfaceKind::Vpn,
            ),
            (
                facts(
                    6,
                    true,
                    "Ethernet 3",
                    "PANGP Virtual Ethernet Adapter Secure",
                ),
                InterfaceKind::Vpn,
            ),
            (facts(23, false, "Company", "Company"), InterfaceKind::Vpn),
            (
                facts(243, true, "Mobilfunk", "Generic Mobile Broadband Adapter"),
                InterfaceKind::Mobile,
            ),
            (
                facts(24, false, "Loopback", "Software Loopback Interface 1"),
                InterfaceKind::Loopback,
            ),
            (
                facts(6, true, "Ethernet", "Microsoft Hyper-V Network Adapter"),
                InterfaceKind::Ethernet,
            ),
        ] {
            assert_eq!(classify_windows(&facts), kind, "{}", facts.description);
        }
        let bluetooth = WindowsFacts {
            physical_medium: 10,
            ..facts(
                6,
                true,
                "Bluetooth",
                "Bluetooth Device (Personal Area Network)",
            )
        };
        assert_eq!(classify_windows(&bluetooth), InterfaceKind::Unknown);
    }

    #[test]
    fn linux_drivers_win_over_names() {
        let facts = |name, hardware_type| LinuxFacts {
            name,
            hardware_type: Some(hardware_type),
            device_type: None,
            wireless: false,
            has_device: false,
            tap: None,
        };
        for (facts, kind) in [
            (
                LinuxFacts {
                    has_device: true,
                    ..facts("lan0", 1)
                },
                InterfaceKind::Ethernet,
            ),
            (
                LinuxFacts {
                    has_device: true,
                    wireless: true,
                    ..facts("eth1", 1)
                },
                InterfaceKind::WiFi,
            ),
            // A container's `eth0` is one end of a virtual cable.
            (facts("eth0", 1), InterfaceKind::Virtual),
            (
                LinuxFacts {
                    device_type: Some("wireguard"),
                    ..facts("office", 65534)
                },
                InterfaceKind::Vpn,
            ),
            (
                LinuxFacts {
                    tap: Some(false),
                    ..facts("corp", 65534)
                },
                InterfaceKind::Vpn,
            ),
            (
                LinuxFacts {
                    tap: Some(true),
                    ..facts("vnet0", 1)
                },
                InterfaceKind::Virtual,
            ),
            (
                LinuxFacts {
                    device_type: Some("bridge"),
                    ..facts("br0", 1)
                },
                InterfaceKind::Virtual,
            ),
            (facts("lo", 772), InterfaceKind::Loopback),
        ] {
            assert_eq!(classify_linux(&facts), kind, "{}", facts.name);
        }
    }
}
