use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use slothbar_core::{CollectorError, Reading, Timestamp, Unavailable, UnavailableKind};

use super::Extra;

pub(super) const MEASURES_FREQUENCY: bool = false;
pub(super) const MEASURES_USE: bool = false;

/// Temperatures change slowly and can be slow to read.
const TEMPERATURE_INTERVAL: Duration = Duration::from_secs(3);
/// After a longer pause, an average no longer describes the present.
const MAX_POWER_INTERVAL: Duration = Duration::from_secs(60);

pub(super) struct Detail {
    sensor: Option<PathBuf>,
    temperature: Reading<f32>,
    temperature_at: Option<Timestamp>,
    packages: Vec<PathBuf>,
    energy: Option<(Timestamp, Vec<u64>)>,
}

impl Detail {
    pub(super) fn new() -> Self {
        Self::at(Path::new("/sys/class"))
    }

    fn at(class: &Path) -> Self {
        Self {
            sensor: package_sensor(&class.join("hwmon")),
            temperature: Reading::pending(),
            temperature_at: None,
            packages: packages(&class.join("powercap")),
            energy: None,
        }
    }

    pub(super) fn read(&mut self, now: Timestamp) -> Result<Extra, CollectorError> {
        let due = self
            .temperature_at
            .is_none_or(|then| now.elapsed_since(then) >= TEMPERATURE_INTERVAL);
        if due {
            self.temperature_at = Some(now);
            let millidegrees = self
                .sensor
                .as_ref()
                .and_then(|path| fs::read_to_string(path).ok()?.trim().parse::<f32>().ok());
            self.temperature = Reading::from_option(millidegrees.map(|value| value / 1000.0));
        }
        Ok(Extra {
            busy: None,
            frequencies: None,
            temperature: self.temperature.clone(),
            power: self.power(now),
        })
    }

    /// Average package power since the previous call, from energy counters in microjoules.
    fn power(&mut self, now: Timestamp) -> Reading<f32> {
        if self.packages.is_empty() {
            return Reading::unsupported();
        }
        let energy: io::Result<Vec<u64>> = self
            .packages
            .iter()
            .map(|package| {
                let text = fs::read_to_string(package.join("energy_uj"))?;
                text.trim().parse().map_err(io::Error::other)
            })
            .collect();
        let energy = match energy {
            Ok(energy) => energy,
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                return Unavailable::new(UnavailableKind::PermissionDenied)
                    .with_detail("Linux lets only administrators read processor power")
                    .into();
            }
            Err(_) => return Reading::unsupported(),
        };
        let Some((then, before)) = self.energy.replace((now, energy.clone())) else {
            return Reading::pending();
        };
        let elapsed = now.elapsed_since(then);
        // A counter that wrapped gives no value once.
        let used = energy
            .iter()
            .zip(&before)
            .map(|(now, then)| now.checked_sub(*then))
            .sum::<Option<u64>>();
        match used {
            Some(used) if !elapsed.is_zero() && elapsed <= MAX_POWER_INTERVAL => {
                Reading::Available((used as f64 / 1e6 / elapsed.as_secs_f64()) as f32)
            }
            _ => Reading::pending(),
        }
    }
}

/// Finds the sensor of the whole processor among the hardware monitors.
fn package_sensor(root: &Path) -> Option<PathBuf> {
    let text = |path: PathBuf| {
        fs::read_to_string(path)
            .map(|text| text.trim().to_owned())
            .unwrap_or_default()
    };
    for monitor in fs::read_dir(root).ok()?.flatten() {
        let monitor = monitor.path();
        let labels: &[&str] = match text(monitor.join("name")).as_str() {
            // Intel, then AMD. AMD's Tctl can include an offset on some models, so Tdie comes first.
            "coretemp" => &["Package id 0"],
            "k10temp" | "zenpower" => &["Tdie", "Tctl"],
            // Boards with one unlabeled sensor.
            "cpu_thermal" | "cpu-thermal" | "soc_thermal" => {
                return Some(monitor.join("temp1_input"));
            }
            _ => continue,
        };
        for wanted in labels {
            for index in 1..=8 {
                if text(monitor.join(format!("temp{index}_label"))) == *wanted {
                    return Some(monitor.join(format!("temp{index}_input")));
                }
            }
        }
    }
    None
}

/// Energy counters of whole packages, such as `intel-rapl:0`. AMD processors use the same name.
/// `intel-rapl:0:0` is a part of a package.
fn packages(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str()?.strip_prefix("intel-rapl:"))
                .is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit()))
                && fs::read_to_string(path.join("name"))
                    .is_ok_and(|name| name.starts_with("package"))
        })
        .collect();
    found.sort();
    found
}

/// Relative speed per processor on hybrid processors.
pub(super) fn speed_classes() -> Option<Vec<u32>> {
    speed_classes_at(Path::new("/sys/devices"))
}

fn speed_classes_at(devices: &Path) -> Option<Vec<u32>> {
    // Intel hybrid processors list each kind of core.
    let list = |kind: &str| {
        let text = fs::read_to_string(devices.join(kind).join("cpus")).ok()?;
        parse_list(text.trim())
    };
    if let (Some(fast), Some(slow)) = (list("cpu_core"), list("cpu_atom")) {
        let mut classes = vec![0; fast.iter().chain(&slow).max()? + 1];
        for index in fast {
            classes[index] = 1;
        }
        return Some(classes);
    }
    // ARM and recent AMD processors give each processor a capacity.
    let capacities: Vec<u32> = (0..)
        .map_while(|index| {
            let path = devices.join(format!("system/cpu/cpu{index}/cpu_capacity"));
            fs::read_to_string(path).ok()?.trim().parse().ok()
        })
        .collect();
    (!capacities.is_empty()).then_some(capacities)
}

/// How many processors the system uses. Unlike the standard library's answer, this does not shrink
/// when this program may run on only some of them.
pub(crate) fn online() -> Option<usize> {
    let text = fs::read_to_string("/sys/devices/system/cpu/online").ok()?;
    Some(parse_list(text.trim())?.len()).filter(|count| *count > 0)
}

/// Reads a list such as `0-3,8`.
fn parse_list(text: &str) -> Option<Vec<usize>> {
    let mut found = Vec::new();
    for part in text.split(',') {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let (first, last): (usize, usize) = (first.parse().ok()?, last.parse().ok()?);
        // The kernel supports fewer processors than this.
        if last > 65_536 {
            return None;
        }
        found.extend(first..=last);
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, ManualClock};

    use super::*;
    use crate::tests::write_files;

    #[test]
    fn reads_package_temperature_and_power() {
        let root = tempfile::tempdir().expect("creates a directory");
        write_files(
            root.path(),
            &[
                ("hwmon/hwmon0/name", "nvme"),
                ("hwmon/hwmon0/temp1_input", "30000"),
                ("hwmon/hwmon1/name", "coretemp"),
                ("hwmon/hwmon1/temp1_label", "Package id 0"),
                ("hwmon/hwmon1/temp1_input", "61500"),
                ("hwmon/hwmon1/temp2_label", "Core 0"),
                ("hwmon/hwmon1/temp2_input", "99000"),
                ("powercap/intel-rapl:0/name", "package-0"),
                ("powercap/intel-rapl:0/energy_uj", "1000000"),
                ("powercap/intel-rapl:0:0/name", "core"),
                ("powercap/intel-rapl:0:0/energy_uj", "1000000"),
            ],
        );
        let clock = ManualClock::new(0);
        let mut detail = Detail::at(root.path());
        let first = detail.read(clock.now()).expect("reads");
        assert_eq!(first.temperature, Reading::Available(61.5));
        assert_eq!(first.power, Reading::pending());

        clock.advance(Duration::from_secs(2));
        write_files(
            root.path(),
            &[("powercap/intel-rapl:0/energy_uj", "31000000")],
        );
        assert_eq!(
            detail.read(clock.now()).expect("reads").power,
            Reading::Available(15.0)
        );

        // The counter wrapped: no value once, and then normal values again.
        clock.advance(Duration::from_secs(1));
        write_files(
            root.path(),
            &[("powercap/intel-rapl:0/energy_uj", "500000")],
        );
        assert_eq!(
            detail.read(clock.now()).expect("reads").power,
            Reading::pending()
        );
        clock.advance(Duration::from_secs(1));
        write_files(
            root.path(),
            &[("powercap/intel-rapl:0/energy_uj", "2500000")],
        );
        assert_eq!(
            detail.read(clock.now()).expect("reads").power,
            Reading::Available(2.0)
        );
    }

    #[test]
    fn a_computer_without_sensors_has_no_values() {
        let root = tempfile::tempdir().expect("creates a directory");
        let extra = Detail::at(root.path())
            .read(ManualClock::new(0).now())
            .expect("reads");
        assert_eq!(extra.temperature, Reading::unsupported());
        assert_eq!(extra.power, Reading::unsupported());
        assert_eq!(speed_classes_at(root.path()), None);
    }

    #[test]
    fn finds_core_kinds_on_intel_and_arm() {
        let intel = tempfile::tempdir().expect("creates a directory");
        write_files(
            intel.path(),
            &[("cpu_core/cpus", "0-1,4\n"), ("cpu_atom/cpus", "2-3\n")],
        );
        assert_eq!(speed_classes_at(intel.path()), Some(vec![1, 1, 0, 0, 1]));

        let arm = tempfile::tempdir().expect("creates a directory");
        write_files(
            arm.path(),
            &[
                ("system/cpu/cpu0/cpu_capacity", "446\n"),
                ("system/cpu/cpu1/cpu_capacity", "1024\n"),
            ],
        );
        assert_eq!(speed_classes_at(arm.path()), Some(vec![446, 1024]));
    }
}
