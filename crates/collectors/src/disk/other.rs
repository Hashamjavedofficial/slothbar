use std::collections::HashMap;
use std::time::Duration;

use slothbar_core::sample::{DiskActivity, DiskActivitySample};
use slothbar_core::units::bytes_per_second;
use slothbar_core::{
    Collector, CollectorError, CounterStep, CounterTracker, CounterWidth, Payload, Reading,
    SourceId, Timestamp, Topic,
};
use sysinfo::{DiskRefreshKind, Disks};

use super::refresh;

const MAX_INTERVAL: Duration = Duration::from_secs(60);

/// Measures disk throughput with `sysinfo`.
#[derive(Default)]
pub struct DiskActivityCollector {
    disks: Option<Disks>,
    trackers: HashMap<SourceId, [CounterTracker; 2]>,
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
