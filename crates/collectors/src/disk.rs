use std::collections::HashMap;
use std::time::Duration;

use slothbar_core::sample::{DiskActivity, DiskActivitySample, StorageCapacitySample, Volume};
use slothbar_core::units::bytes_per_second;
use slothbar_core::{
    Collector, CollectorError, CounterStep, CounterTracker, CounterWidth, Payload, Reading,
    SourceId, Timestamp, Topic,
};
use sysinfo::{Disk, DiskRefreshKind, Disks};

use crate::classify;

const MAX_INTERVAL: Duration = Duration::from_secs(60);

/// Measures disk throughput.
#[derive(Default)]
pub struct DiskActivityCollector {
    disks: Option<Disks>,
    trackers: HashMap<SourceId, [CounterTracker; 2]>,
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

impl Collector for DiskActivityCollector {
    fn topic(&self) -> Topic {
        Topic::DiskActivity
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        let disks = refresh(&mut self.disks, DiskRefreshKind::nothing().with_io_usage())?;
        let mut devices: Vec<DiskActivity> = Vec::new();
        for disk in disks.iter() {
            // One device can be mounted several times. Its counters are per device, so report it
            // once.
            let id = SourceId::from_parts("disk-device", &[disk.name().as_encoded_bytes()]);
            if devices.iter().any(|device| device.id == id) {
                continue;
            }
            let usage = disk.usage();
            let trackers = self.trackers.entry(id.clone()).or_insert_with(|| {
                [(); 2].map(|()| CounterTracker::new(CounterWidth::Bits64, MAX_INTERVAL))
            });
            let mut rate = |index: usize, total| match trackers[index].observe(now, total) {
                CounterStep::Delta { amount, elapsed } => bytes_per_second(amount, elapsed)
                    .map_or_else(Reading::pending, Reading::Available),
                _ => Reading::pending(),
            };
            devices.push(DiskActivity {
                id,
                name: disk.name().to_string_lossy().into_owned(),
                read_rate: rate(0, usage.total_read_bytes),
                write_rate: rate(1, usage.total_written_bytes),
                read_ops: Reading::unsupported(),
                write_ops: Reading::unsupported(),
                busy_percent: Reading::unsupported(),
            });
        }
        self.trackers
            .retain(|id, _| devices.iter().any(|device| device.id == *id));
        Ok(DiskActivitySample { devices }.into())
    }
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
