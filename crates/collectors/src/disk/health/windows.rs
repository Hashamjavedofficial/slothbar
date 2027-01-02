//! Match performance counter numbers to read-only physical drive handles.
use super::{
    CollectorError, DiskHealth, Reading, SourceId, Unavailable, UnavailableKind, missing, report,
};
use slothbar_core::disk::{DiskInterface, DiskKind};
use slothbar_native::counters::Query;
use slothbar_native::disks::{Drive, DriveDescription};
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};

/// Both collectors use the same set so that duplicates are resolved the same way.
/// Only the health worker refreshes existing descriptions. The fast worker does
/// not have to reopen a disk on every frame.
#[derive(Clone, Default)]
pub(crate) struct Inventory(Arc<Mutex<BTreeMap<u32, DriveDescription>>>);

pub(crate) fn number(instance: &str) -> Option<u32> {
    instance.split_whitespace().next()?.parse().ok()
}

fn key(d: &DriveDescription) -> SourceId {
    SourceId::from_parts(
        "disk-device",
        &[
            d.vendor.as_bytes(),
            d.product.as_bytes(),
            d.serial.as_bytes(),
        ],
    )
}

fn ids(descriptions: &BTreeMap<u32, DriveDescription>) -> BTreeMap<u32, SourceId> {
    let keys: BTreeMap<_, _> = descriptions.iter().map(|(&n, d)| (n, key(d))).collect();
    keys.iter()
        .map(|(&n, id)| {
            let duplicate = keys.iter().any(|(other, k)| *other != n && k == id);
            let id = if duplicate || descriptions[&n] == DriveDescription::default() {
                SourceId::from_parts("disk-device", &[id.as_str().as_bytes(), &n.to_le_bytes()])
            } else {
                id.clone()
            };
            (n, id)
        })
        .collect()
}

impl Inventory {
    fn update(&self, numbers: &[u32], refresh: bool) -> BTreeMap<u32, DriveDescription> {
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        known.retain(|n, _| numbers.contains(n));
        for &n in numbers {
            if !refresh && known.contains_key(&n) {
                continue;
            }
            let entry = known.entry(n).or_default();
            if let Ok(drive) = Drive::open(n)
                && drive.is_awake()
                && let Ok(d) = drive.description()
            {
                *entry = d;
            }
        }
        known.clone()
    }

    pub(crate) fn activity(&self, numbers: &[u32]) -> BTreeMap<u32, SourceId> {
        ids(&self.update(numbers, false))
    }
}

fn instances() -> io::Result<Vec<String>> {
    let mut query = Query::open()?;
    let counter = query.add(r"\PhysicalDisk(*)\Current Disk Queue Length")?;
    query.collect()?;
    let mut names = Vec::new();
    query.read(counter, |name, _| {
        if number(name).is_some() {
            names.push(name.to_owned())
        }
    })?;
    Ok(names)
}

pub(super) fn read(inventory: &Inventory) -> Result<Vec<DiskHealth>, CollectorError> {
    let names = instances()
        .map_err(|_| CollectorError::Failed("Windows could not list physical disks".into()))?;
    let numbers: Vec<_> = names.iter().filter_map(|s| number(s)).collect();
    let devices = inventory.update(&numbers, true);
    let keys = ids(&devices);
    let mut disks = Vec::new();
    for (n, name) in numbers.into_iter().zip(names) {
        let d = &devices[&n];
        let model = if d.product.is_empty() {
            format!("Disk {n}")
        } else {
            d.product.clone()
        };
        let mut disk = missing(
            keys[&n].clone(),
            model,
            "The drive or its driver did not supply this field",
        );
        disk.volumes = name
            .split_whitespace()
            .skip(1)
            .filter(|v| v.ends_with(':'))
            .map(String::from)
            .collect();
        disk.firmware = Reading::from_option((!d.revision.is_empty()).then(|| d.revision.clone()));
        disk.serial = Reading::from_option((!d.serial.is_empty()).then(|| d.serial.clone()));
        disk.interface = Reading::from_option(match d.bus {
            17 => Some(DiskInterface::Nvme),
            2 | 3 | 11 => Some(DiskInterface::Sata),
            7 => Some(DiskInterface::Usb),
            1 | 10 => Some(DiskInterface::Scsi),
            8 => Some(DiskInterface::Raid),
            12 | 13 => Some(DiskInterface::Card),
            _ => None,
        });
        match Drive::open(n) {
            Ok(drive) if drive.is_awake() => read_awake(&drive, d.bus, &mut disk),
            Ok(_) => {
                disk.cached = true;
                disk.failure_predicted = Unavailable::new(UnavailableKind::Stale)
                    .with_detail(
                        "The disk is sleeping or Windows could not confirm its power state",
                    )
                    .into();
            }
            Err(e) => disk.failure_predicted = reason(&e).into(),
        }
        disks.push(disk);
    }
    Ok(disks)
}

fn reason(error: &io::Error) -> Unavailable {
    if error.kind() == io::ErrorKind::PermissionDenied {
        Unavailable::new(UnavailableKind::PermissionDenied)
            .with_detail("Windows denied the health query")
    } else {
        Unavailable::new(UnavailableKind::Unsupported)
            .with_detail("The driver did not provide a health report")
    }
}

fn read_awake(drive: &Drive, bus: u32, disk: &mut DiskHealth) {
    disk.capacity = Reading::from_option(drive.capacity().filter(|n| *n > 0));
    disk.kind = match bus {
        14..=16 => DiskKind::Virtual,
        17 => DiskKind::Ssd,
        _ => match drive.spins() {
            Some(true) => DiskKind::HardDisk,
            Some(false) => DiskKind::Ssd,
            None => DiskKind::Other,
        },
    };
    if disk.kind == DiskKind::Virtual {
        return;
    }
    if bus == 17 {
        match drive.nvme_health() {
            Ok(log) => {
                report::nvme_health(disk, &log);
            }
            Err(e) => disk.failure_predicted = reason(&e).into(),
        }
        if let Ok(data) = drive.nvme_identify() {
            report::nvme_controller(disk, &data);
        }
    } else if matches!(bus, 2 | 3 | 11) {
        if let Ok(data) = drive.ata_identify() {
            if let Some(rpm) = report::ata_rotation(&data) {
                if rpm == 0 {
                    disk.kind = DiskKind::Ssd;
                } else {
                    disk.kind = DiskKind::HardDisk;
                    disk.rotation_rpm = Reading::Available(rpm);
                }
            }
            for page in report::STATISTICS {
                if let Ok(log) = drive.ata_log(4, page) {
                    report::ata_statistics(disk, page, &log, sector_size(&data).unwrap_or(0));
                }
            }
        }
        match drive.failure_prediction() {
            Ok((failed, bytes)) => {
                let attrs = report::ata_attributes(&bytes);
                if failed || !attrs.is_empty() {
                    disk.failure_predicted = Reading::Available(failed);
                }
                report::ata_conclusions(disk, attrs);
                for value in [&mut disk.read_bytes, &mut disk.written_bytes] {
                    if value.value().is_none() {
                        *value = Unavailable::new(UnavailableKind::Unsupported)
                            .with_detail("No byte total with a known unit for this model")
                            .into();
                    }
                }
            }
            Err(e) => disk.failure_predicted = reason(&e).into(),
        }
    }
    if disk.temperature_celsius.value().is_none()
        || disk.temperature_limit_celsius.value().is_none()
    {
        let temp = drive.temperature();
        if disk.temperature_celsius.value().is_none() {
            disk.temperature_celsius = Reading::from_option(temp.now.map(f32::from));
        }
        if disk.temperature_limit_celsius.value().is_none() {
            disk.temperature_limit_celsius = Reading::from_option(temp.warning.map(f32::from));
        }
    }
}

// ATA IDENTIFY DEVICE words 106 and 117–118 describe logical sector size in words.
fn sector_size(data: &[u8]) -> Option<u64> {
    let flags = u16::from_le_bytes(data.get(212..214)?.try_into().ok()?);
    if flags & 0xc000 != 0x4000 {
        return None;
    }
    if flags & 0x1000 == 0 {
        return Some(512);
    }
    let words = u32::from_le_bytes(data.get(234..238)?.try_into().ok()?);
    (words > 256).then_some(u64::from(words) * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_letters_are_not_identity_and_all_duplicates_get_numbers() {
        let drive = DriveDescription {
            product: "Model".into(),
            vendor: "Maker".into(),
            serial: "sensitive".into(),
            ..Default::default()
        };
        let one = ids(&BTreeMap::from([(0, drive.clone())]));
        assert_eq!(one[&0], ids(&BTreeMap::from([(3, drive.clone())]))[&3]);
        assert_eq!(number("0 C: D:"), number("0 E:"));
        let both = ids(&BTreeMap::from([(0, drive.clone()), (3, drive)]));
        assert_ne!(one[&0], both[&0]);
        assert_ne!(both[&0], both[&3]);
        assert!(!format!("{both:?}").contains("sensitive"));
    }
}
