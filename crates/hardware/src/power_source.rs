/// Whether the computer runs on its battery. `false` when it has none or the answer is unknown.
///
/// Pass this to `EngineBuilder::on_battery`.
#[must_use]
pub fn on_battery() -> bool {
    #[cfg(windows)]
    {
        slothbar_native::power::on_battery()
    }
    #[cfg(target_os = "linux")]
    {
        linux::on_battery(std::path::Path::new("/sys/class/power_supply"))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        false
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;
    use std::path::Path;

    /// On battery means that a battery discharges and no charger is online. Batteries in wireless
    /// mice and keyboards have the scope `Device` and do not count.
    pub(super) fn on_battery(root: &Path) -> bool {
        let mut discharging = false;
        for entry in fs::read_dir(root).into_iter().flatten().flatten() {
            let read = |name: &str| {
                fs::read_to_string(entry.path().join(name))
                    .map(|text| text.trim().to_owned())
                    .unwrap_or_default()
            };
            if read("scope") == "Device" {
                continue;
            }
            match read("type").as_str() {
                "Mains" | "USB" if read("online") == "1" => return false,
                "Battery" => discharging |= read("status") == "Discharging",
                _ => {}
            }
        }
        discharging
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::tests::write_files;

        #[test]
        fn a_wireless_mouse_does_not_put_the_computer_on_battery() {
            let root = tempfile::tempdir().expect("creates a directory");
            assert!(!on_battery(root.path()));
            write_files(
                root.path(),
                &[
                    ("hidpp_battery_0/type", "Battery\n"),
                    ("hidpp_battery_0/scope", "Device\n"),
                    ("hidpp_battery_0/status", "Discharging\n"),
                ],
            );
            assert!(!on_battery(root.path()));
            write_files(
                root.path(),
                &[("BAT0/type", "Battery\n"), ("BAT0/status", "Discharging\n")],
            );
            assert!(on_battery(root.path()));
            write_files(root.path(), &[("AC/type", "Mains\n"), ("AC/online", "1\n")]);
            assert!(!on_battery(root.path()));
        }
    }
}
