//! sysfs inventory plus reports cached by an already-running UDisks2.
//! Never ask for SmartUpdate, poll hwmon, or address an activatable bus name.
use super::super::activity;
use super::{CollectorError, DiskHealth, Reading, SourceId, missing};
use futures_lite::future::block_on;
use slothbar_core::disk::{DiskAttribute, DiskInterface, DiskKind, DiskWarning};
use std::{collections::HashMap, fs, path::Path, time::Duration};
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Variant};

type Properties = HashMap<String, OwnedVariant>;
type Objects = HashMap<OwnedObjectPath, HashMap<String, Properties>>;
type Attribute = (u8, String, u16, i32, i32, i32, i64, i32, Properties);
const ATA: &str = "org.freedesktop.UDisks2.Drive.Ata";
const NVME: &str = "org.freedesktop.UDisks2.NVMe.Controller";

fn get<T: TryFrom<OwnedVariant>>(p: &Properties, k: &str) -> Option<T> {
    T::try_from(p.get(k)?.try_clone().ok()?).ok()
}

struct Bus {
    connection: Connection,
    owner: String,
    objects: Objects,
}

impl Bus {
    async fn open() -> zbus::Result<Self> {
        let connection = zbus::connection::Builder::system()
            .method_timeout(Duration::from_secs(2))
            .build()
            .await?;
        let owner = connection
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "GetNameOwner",
                &"org.freedesktop.UDisks2",
            )
            .await?
            .body()
            .deserialize::<String>()?;
        // A unique name cannot activate a service, even if it exits between these calls.
        let objects = connection
            .call_method(
                Some(owner.as_str()),
                "/org/freedesktop/UDisks2",
                Some("org.freedesktop.DBus.ObjectManager"),
                "GetManagedObjects",
                &(),
            )
            .await?
            .body()
            .deserialize()?;
        Ok(Self {
            connection,
            owner,
            objects,
        })
    }

    async fn enrich(&self, device: &str, disk: &mut DiskHealth) -> Option<()> {
        let path =
            OwnedObjectPath::try_from(format!("/org/freedesktop/UDisks2/block_devices/{device}"))
                .ok()?;
        let block = self
            .objects
            .get(&path)?
            .get("org.freedesktop.UDisks2.Block")?;
        let drive = get::<OwnedObjectPath>(block, "Drive")?;
        let interfaces = self.objects.get(&drive)?;
        if let Some(info) = interfaces.get("org.freedesktop.UDisks2.Drive") {
            if let Some(s) = get::<String>(info, "Serial").filter(|s| !s.is_empty()) {
                disk.serial = Reading::Available(s);
            }
            if let Some(s) = get::<String>(info, "Revision").filter(|s| !s.is_empty()) {
                disk.firmware = Reading::Available(s);
            }
            if get::<String>(info, "ConnectionBus").as_deref() == Some("usb") {
                disk.interface = Reading::Available(DiskInterface::Usb);
            }
            if let Some(rpm) = get::<i32>(info, "RotationRate").filter(|n| *n > 0) {
                disk.rotation_rpm = Reading::Available(rpm.cast_unsigned());
                disk.kind = DiskKind::HardDisk;
            }
        }
        let (iface, p) = [NVME, ATA]
            .into_iter()
            .find_map(|i| Some((i, interfaces.get(i)?)))?;
        let updated = get::<u64>(p, "SmartUpdated").filter(|t| *t > 0)?;
        disk.reported_at = Some(i64::try_from(updated).ok()?.checked_mul(1000)?);
        let options = HashMap::from([("auth.no_user_interaction", Variant::from(true))]);
        let attributes = self
            .connection
            .call_method(
                Some(self.owner.as_str()),
                drive.as_str(),
                Some(iface),
                "SmartGetAttributes",
                &options,
            )
            .await
            .ok();
        if iface == NVME {
            disk.interface = Reading::Available(DiskInterface::Nvme);
            disk.power_on_hours = Reading::from_option(get(p, "SmartPowerOnHours"));
            disk.temperature_celsius =
                Reading::from_option(get::<u16>(p, "SmartTemperature").and_then(temperature));
            disk.warnings =
                Reading::from_option(get::<Vec<String>>(p, "SmartCriticalWarning").map(|v| {
                    v.iter()
                        .map(|w| match w.as_str() {
                            "spare" => DiskWarning::SpareLow,
                            "temperature" => DiskWarning::Temperature,
                            "degraded" => DiskWarning::Unreliable,
                            "readonly" => DiskWarning::ReadOnly,
                            "volatile_mem" => DiskWarning::BackupFailed,
                            _ => DiskWarning::Other,
                        })
                        .collect()
                }));
            let attrs = attributes?.body().deserialize::<Properties>().ok()?;
            nvme(disk, &attrs);
        } else {
            if disk.interface.value().is_none() {
                disk.interface = Reading::Available(DiskInterface::Sata);
            }
            disk.failure_predicted = Reading::from_option(get(p, "SmartFailing"));
            disk.power_on_hours = Reading::from_option(
                get::<u64>(p, "SmartPowerOnSeconds")
                    .filter(|n| *n > 0)
                    .map(|s| s / 3600),
            );
            disk.temperature_celsius = Reading::from_option(
                get::<f64>(p, "SmartTemperature")
                    .filter(|t| (200.0..500.0).contains(t))
                    .map(|t| (t - 273.15) as f32),
            );
            let attrs = attributes?.body().deserialize::<Vec<Attribute>>().ok()?;
            ata(disk, attrs);
        }
        Some(())
    }
}

fn temperature(k: u16) -> Option<f32> {
    (200..500).contains(&k).then(|| f32::from(k) - 273.0)
}

fn nvme(disk: &mut DiskHealth, attrs: &Properties) {
    let percent = |key| Reading::from_option(get::<u8>(attrs, key).filter(|n| *n <= 100));
    disk.spare_percent = percent("avail_spare");
    disk.spare_threshold_percent = percent("spare_thresh");
    disk.life_left_percent = Reading::from_option(
        get::<u8>(attrs, "percent_used").map(|used| 100u8.saturating_sub(used)),
    );
    disk.read_bytes =
        Reading::from_option(get::<u64>(attrs, "total_data_read").filter(|n| *n != 0));
    disk.written_bytes =
        Reading::from_option(get::<u64>(attrs, "total_data_written").filter(|n| *n != 0));
    disk.power_cycles = Reading::from_option(get(attrs, "power_cycles"));
    disk.media_errors = Reading::from_option(get(attrs, "media_errors"));
    disk.unsafe_shutdowns = Reading::from_option(get(attrs, "unsafe_shutdowns"));
    disk.temperature_limit_celsius = Reading::from_option(
        ["wctemp", "cctemp"]
            .into_iter()
            .find_map(|k| temperature(get(attrs, k)?)),
    );
    let mut add = |name, raw| {
        disk.attributes.push(DiskAttribute {
            id: None,
            name,
            raw: Some(raw),
            value: None,
            worst: None,
            threshold: None,
        })
    };
    for (k, v) in attrs {
        if let Some(n) = u64::try_from(v)
            .ok()
            .or_else(|| u32::try_from(v).ok().map(u64::from))
            .or_else(|| u16::try_from(v).ok().map(u64::from))
            .or_else(|| u8::try_from(v).ok().map(u64::from))
        {
            add(k.replace('_', " "), n);
        }
    }
    if let Some(sensors) = get::<Vec<u16>>(attrs, "temp_sensors") {
        for (i, t) in sensors.into_iter().enumerate().filter(|(_, t)| *t > 0) {
            add(format!("Temperature sensor {} (K)", i + 1), u64::from(t));
        }
    }
    disk.attributes.sort_by(|a, b| a.name.cmp(&b.name));
}

// UDisks returns interpreted values. A "pretty" value without a unit is not a raw ATA number.
fn ata(disk: &mut DiskHealth, attrs: Vec<Attribute>) {
    for (id, name, _, value, worst, threshold, pretty, unit, _) in attrs {
        let label = match unit {
            1 => "",
            2 => " (ms)",
            3 => " (sectors)",
            4 => " (mK)",
            _ => " (unknown unit)",
        };
        let raw = u64::try_from(pretty)
            .ok()
            .filter(|_| (1..=4).contains(&unit));
        if let Some(n) = raw {
            match (id, unit) {
                (5, 3) => disk.reallocated_sectors = Reading::Available(n),
                (197, 3) => disk.pending_sectors = Reading::Available(n),
                (198, 3) => disk.uncorrectable_sectors = Reading::Available(n),
                (12, 1) => disk.power_cycles = Reading::Available(n),
                (9, 2) => disk.power_on_hours = Reading::Available(n / 3_600_000),
                _ => {}
            }
        }
        disk.attributes.push(DiskAttribute {
            id: Some(id),
            name: format!("{name}{label}"),
            value: u8::try_from(value).ok(),
            worst: u8::try_from(worst).ok(),
            threshold: u8::try_from(threshold).ok(),
            raw,
        });
    }
}

pub(super) fn read() -> Result<Vec<DiskHealth>, CollectorError> {
    let bus = block_on(Bus::open()).ok();
    let mut disks = Vec::<DiskHealth>::new();
    let stats = fs::read_to_string("/proc/diskstats")
        .map_err(|_| CollectorError::Unsupported("Linux did not provide disk statistics".into()))?;
    for dev in stats
        .lines()
        .filter_map(|line| line.split_whitespace().nth(2))
    {
        let Some((mut id, name)) = activity::describe(Path::new("/sys"), dev) else {
            continue;
        };
        if disks.iter().any(|d| d.id == id) {
            id = SourceId::from_parts("disk-device", &[id.as_str().as_bytes(), dev.as_bytes()]);
        }
        let root = Path::new("/sys/block").join(dev);
        let text = |field: &str| {
            fs::read_to_string(root.join(field))
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let mut disk = missing(
            id,
            name,
            if bus.is_some() {
                "UDisks2 has no cached reading for this field"
            } else {
                "No running UDisks2 service is accessible"
            },
        );
        disk.capacity = Reading::from_option(
            text("size")
                .and_then(|s| s.parse::<u64>().ok())
                .and_then(|n| n.checked_mul(512)),
        );
        disk.firmware =
            Reading::from_option(text("device/firmware_rev").or_else(|| text("device/rev")));
        disk.serial = Reading::from_option(text("device/serial").or_else(|| text("serial")));
        disk.kind = match text("queue/rotational").as_deref() {
            Some("1") => DiskKind::HardDisk,
            Some("0") => DiskKind::Ssd,
            _ => DiskKind::Other,
        };
        if dev.starts_with("nvme") {
            disk.interface = Reading::Available(DiskInterface::Nvme);
        }
        disk.cached = matches!(
            text("device/power/runtime_status").as_deref(),
            Some("suspended" | "suspending")
        );
        if !disk.cached
            && let Some(bus) = &bus
        {
            block_on(bus.enrich(dev, &mut disk));
        }
        disks.push(disk);
    }
    Ok(disks)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interpreted_ata_numbers_require_units() {
        let mut d = DiskHealth::default();
        ata(
            &mut d,
            vec![
                (
                    241,
                    "writes".into(),
                    0,
                    100,
                    -1,
                    -1,
                    42,
                    0,
                    Properties::new(),
                ),
                (
                    9,
                    "hours".into(),
                    0,
                    100,
                    98,
                    1,
                    7_200_000,
                    2,
                    Properties::new(),
                ),
            ],
        );
        assert_eq!(d.attributes[0].raw, None);
        assert_eq!(d.attributes[0].threshold, None);
        assert_eq!(d.power_on_hours.value(), Some(&2));
        assert!(d.written_bytes.value().is_none());
    }
    #[test]
    fn the_service_already_converted_nvme_units_to_bytes() {
        let mut d = DiskHealth::default();
        nvme(
            &mut d,
            &Properties::from([
                ("total_data_written".into(), OwnedVariant::from(512_000u64)),
                ("percent_used".into(), OwnedVariant::from(7u8)),
            ]),
        );
        assert_eq!(d.written_bytes.value(), Some(&512_000));
        assert_eq!(d.life_left_percent.value(), Some(&93));
        assert!(d.verdict().status.value().is_none());
    }
}
