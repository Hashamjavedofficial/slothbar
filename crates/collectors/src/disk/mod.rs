use slothbar_core::sample::{StorageCapacitySample, Volume};
use slothbar_core::{Collector, CollectorError, Payload, SourceId, Timestamp, Topic};
use sysinfo::{Disk, DiskRefreshKind, Disks};

use crate::classify;

mod health;
pub use health::DiskHealthCollector;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod activity;
#[cfg(windows)]
#[path = "windows.rs"]
mod activity;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "other.rs"]
mod activity;

pub use activity::DiskActivityCollector;

pub(super) fn pair() -> (DiskActivityCollector, DiskHealthCollector) {
    let activity = DiskActivityCollector::default();
    #[cfg(not(windows))]
    let health = DiskHealthCollector::default();
    #[cfg(windows)]
    let health = DiskHealthCollector {
        inventory: activity.inventory.clone(),
        ..Default::default()
    };
    (activity, health)
}

/// Measures free space per volume.
#[derive(Default)]
pub struct StorageCapacityCollector {
    disks: Option<Disks>,
}

/// Identifies a volume by where it is mounted and what is mounted there.
fn identity(disk: &Disk) -> SourceId {
    SourceId::from_parts(
        "disk",
        &[
            disk.name().as_encoded_bytes(),
            disk.mount_point().as_os_str().as_encoded_bytes(),
        ],
    )
}

fn refresh(disks: &mut Option<Disks>, kind: DiskRefreshKind) -> Result<&Disks, CollectorError> {
    let disks = match disks {
        Some(disks) => disks,
        None => disks.insert(Disks::new().map_err(|error| classify("disks", &error))?),
    };
    disks.refresh_specifics(true, kind);
    Ok(disks)
}

impl Collector for StorageCapacityCollector {
    fn topic(&self) -> Topic {
        Topic::StorageCapacity
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        let disks = refresh(&mut self.disks, DiskRefreshKind::nothing().with_storage())?;
        let volumes = disks
            .iter()
            .map(|disk| Volume {
                id: identity(disk),
                mount: disk.mount_point().to_string_lossy().into_owned(),
                total: disk.total_space(),
                available: disk.available_space(),
            })
            .collect();
        Ok(StorageCapacitySample { volumes }.into())
    }
}
