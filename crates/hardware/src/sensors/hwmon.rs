//! Linux hardware monitors.

use std::fs;
use std::path::{Path, PathBuf};

use slothbar_core::sample::{Sensor, SensorKind};
use slothbar_core::{CollectorError, Reading, SourceId};

/// Most values are in thousandths of their unit.
pub(crate) const MILLI: f64 = 1e-3;
/// Power is in millionths of a watt.
pub(crate) const MICRO: f64 = 1e-6;

/// Every sensor found when the source was opened.
pub(super) struct Source {
    sensors: Vec<Found>,
}

struct Found {
    id: SourceId,
    label: String,
    kind: SensorKind,
    scale: f64,
    value: PathBuf,
    fault: PathBuf,
}

impl Source {
    pub(super) fn open() -> Result<Self, CollectorError> {
        Ok(Self::at(Path::new("/sys/class/hwmon")))
    }

    fn at(root: &Path) -> Self {
        let mut monitors: Vec<_> = fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        monitors.sort();
        Self {
            sensors: monitors.iter().flat_map(|path| find(path)).collect(),
        }
    }

    pub(super) fn read(&mut self) -> Result<Vec<Sensor>, CollectorError> {
        Ok(self
            .sensors
            .iter()
            .map(|sensor| {
                let faulty = text(&sensor.fault).as_deref() == Some("1");
                // An unplugged or sleeping device fails to answer.
                let value = text(&sensor.value)
                    .filter(|_| !faulty)
                    .and_then(|text| text.parse::<f64>().ok());
                Sensor {
                    id: sensor.id.clone(),
                    label: sensor.label.clone(),
                    kind: sensor.kind,
                    value: Reading::from_option(value.map(|value| (value * sensor.scale) as f32)),
                }
            })
            .collect())
    }
}

fn text(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|text| text.trim().to_owned())
}

fn find(monitor: &Path) -> Vec<Found> {
    let chip = text(&monitor.join("name")).unwrap_or_else(|| "sensor".to_owned());
    // Asking a hard disk for its temperature this often would keep it from spinning down.
    if chip == "drivetemp" {
        return Vec::new();
    }
    // The number in "hwmon3" changes between restarts. The device behind it does not.
    let device = monitor.join("device").canonicalize().unwrap_or_default();
    let mut names: Vec<_> = fs::read_dir(monitor)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|name| {
            let (sensor, kind, scale) = classify(&name)?;
            let label = text(&monitor.join(format!("{sensor}_label")))
                .filter(|label| !label.is_empty())
                .unwrap_or_else(|| sensor.to_owned());
            Some(Found {
                id: SourceId::from_parts(
                    "sensor",
                    &[
                        device.as_os_str().as_encoded_bytes(),
                        chip.as_bytes(),
                        name.as_bytes(),
                    ],
                ),
                label: format!("{chip} {label}"),
                kind,
                scale,
                value: monitor.join(&name),
                fault: monitor.join(format!("{sensor}_fault")),
            })
        })
        .collect()
}

/// Splits `temp1_input` into the sensor, what it measures and the factor to its unit.
fn classify(name: &str) -> Option<(&str, SensorKind, f64)> {
    let (sensor, quantity) = name.split_once('_')?;
    let kind = sensor.trim_end_matches(|character: char| character.is_ascii_digit());
    match (kind, quantity) {
        ("temp", "input") => Some((sensor, SensorKind::Temperature, MILLI)),
        ("fan", "input") => Some((sensor, SensorKind::FanSpeed, 1.0)),
        ("in", "input") => Some((sensor, SensorKind::Voltage, MILLI)),
        ("curr", "input") => Some((sensor, SensorKind::Current, MILLI)),
        ("power", "input" | "average") => Some((sensor, SensorKind::Power, MICRO)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::write_files;

    #[test]
    fn converts_every_kind_and_skips_disks_and_limits() {
        let root = tempfile::tempdir().expect("creates a directory");
        write_files(
            root.path(),
            &[
                ("hwmon0/name", "nct6798\n"),
                ("hwmon0/temp1_input", "38500\n"),
                ("hwmon0/temp1_label", "SYSTIN\n"),
                ("hwmon0/temp1_max", "80000\n"),
                ("hwmon0/temp2_input", "-62000\n"),
                ("hwmon0/temp2_fault", "1\n"),
                ("hwmon0/fan1_input", "1240\n"),
                ("hwmon0/in0_input", "1016\n"),
                ("hwmon0/curr1_input", "2500\n"),
                ("hwmon0/power1_average", "65000000\n"),
                ("hwmon1/name", "drivetemp\n"),
                ("hwmon1/temp1_input", "30000\n"),
            ],
        );
        let sensors = Source::at(root.path()).read().expect("reads");
        let shown: Vec<_> = sensors
            .iter()
            .map(|sensor| (&*sensor.label, sensor.kind, sensor.value.value().copied()))
            .collect();
        assert_eq!(
            shown,
            [
                ("nct6798 curr1", SensorKind::Current, Some(2.5)),
                ("nct6798 fan1", SensorKind::FanSpeed, Some(1240.0)),
                ("nct6798 in0", SensorKind::Voltage, Some(1.016)),
                ("nct6798 power1", SensorKind::Power, Some(65.0)),
                ("nct6798 SYSTIN", SensorKind::Temperature, Some(38.5)),
                // A sensor that reports a fault has no value, however plausible its number.
                ("nct6798 temp2", SensorKind::Temperature, None),
            ]
        );
    }

    #[test]
    fn an_unplugged_device_loses_its_value_and_not_its_identity() {
        let root = tempfile::tempdir().expect("creates a directory");
        write_files(
            root.path(),
            &[("hwmon0/name", "nvme\n"), ("hwmon0/temp1_input", "40000\n")],
        );
        let mut source = Source::at(root.path());
        let before = source.read().expect("reads");
        fs::remove_dir_all(root.path().join("hwmon0")).expect("unplugs");
        let after = source.read().expect("reads");
        assert_eq!(before[0].id, after[0].id);
        assert_eq!(after[0].value, Reading::unsupported());
    }
}
