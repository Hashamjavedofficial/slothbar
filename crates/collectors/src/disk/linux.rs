use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use slothbar_core::sample::{DiskActivity, DiskActivitySample};
use slothbar_core::{
    Collector, CollectorError, CounterStep, CounterTracker, CounterWidth, Payload, Reading,
    SourceId, Timestamp, Topic,
};

use crate::WARM_UP;

const MAX_INTERVAL: Duration = Duration::from_secs(60);
/// The kernel counts in units of this size, whatever the disk uses.
const SECTOR: f64 = 512.0;

/// Measures disk throughput, operations and activity from the kernel's block statistics.
///
/// Only whole physical or virtual disks are listed. Partitions, RAID arrays and encrypted volumes
/// repeat the traffic of the disks below them.
pub struct DiskActivityCollector {
    proc: PathBuf,
    sys: PathBuf,
    disks: HashMap<String, Disk>,
    waiting: bool,
}

struct Disk {
    id: SourceId,
    name: String,
    /// Reads, sectors read, writes, sectors written and busy milliseconds.
    counters: [CounterTracker; 5],
}

impl Default for DiskActivityCollector {
    fn default() -> Self {
        Self::at(Path::new("/proc"), Path::new("/sys"))
    }
}

impl DiskActivityCollector {
    fn at(proc: &Path, sys: &Path) -> Self {
        Self {
            proc: proc.to_owned(),
            sys: sys.to_owned(),
            disks: HashMap::new(),
            waiting: false,
        }
    }
}

impl Collector for DiskActivityCollector {
    fn topic(&self) -> Topic {
        Topic::DiskActivity
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        let statistics = fs::read_to_string(self.proc.join("diskstats")).map_err(|error| {
            match error.kind() {
                io::ErrorKind::NotFound => {
                    CollectorError::Unsupported("Disk statistics".to_owned())
                }
                _ => CollectorError::Failed("Could not read disk statistics".to_owned()),
            }
        })?;
        self.waiting = false;
        let mut devices = Vec::new();
        let mut present = Vec::new();
        for line in statistics.lines() {
            let mut fields = line.split_whitespace().skip(2);
            let Some(device) = fields.next() else {
                continue;
            };
            let values: Vec<u64> = fields.map_while(|field| field.parse().ok()).collect();
            let &[
                reads,
                _,
                sectors_read,
                _,
                writes,
                _,
                sectors_written,
                _,
                _,
                busy,
                ..,
            ] = values.as_slice()
            else {
                continue;
            };
            if !self.disks.contains_key(device) {
                let Some((mut id, name)) = describe(&self.sys, device) else {
                    continue;
                };
                // Some makers give all their disks the same worldwide name.
                if self.disks.values().any(|disk| disk.id == id) {
                    id = SourceId::from_parts(
                        "disk-device",
                        &[id.as_str().as_bytes(), device.as_bytes()],
                    );
                }
                let counters =
                    [(); 5].map(|()| CounterTracker::new(CounterWidth::Bits64, MAX_INTERVAL));
                self.disks
                    .insert(device.to_owned(), Disk { id, name, counters });
            }
            let Some(disk) = self.disks.get_mut(device) else {
                continue;
            };
            present.push(device);
            let now_values = [reads, sectors_read, writes, sectors_written, busy];
            let mut index = 0;
            let [reads, read, writes, written, busy] = now_values.map(|value| {
                let step = disk.counters[index].observe(now, value);
                index += 1;
                match step {
                    CounterStep::Delta { amount, elapsed } => {
                        Reading::Available(amount as f64 / elapsed.as_secs_f64())
                    }
                    _ => Reading::pending(),
                }
            });
            self.waiting |= reads.value().is_none();
            devices.push(DiskActivity {
                id: disk.id.clone(),
                name: disk.name.clone(),
                read_rate: read.map(|sectors| sectors * SECTOR),
                write_rate: written.map(|sectors| sectors * SECTOR),
                read_ops: reads,
                write_ops: writes,
                // Milliseconds per second are tenths of a percent.
                busy_percent: busy.map(|millis| (millis / 10.0).clamp(0.0, 100.0) as f32),
            });
        }
        self.disks
            .retain(|device, _| present.contains(&device.as_str()));
        Ok(DiskActivitySample { devices }.into())
    }

    fn warm_up(&self) -> Option<Duration> {
        self.waiting.then_some(WARM_UP)
    }

    /// Forgets the baseline, so that reopening a view does not show an average over the time it
    /// was closed.
    fn suspend(&mut self) {
        self.disks.clear();
    }
}

/// Identity and name of a disk, or `None` for anything that is not one.
pub(super) fn describe(sys: &Path, device: &str) -> Option<(SourceId, String)> {
    let root = sys.join("block").join(device);
    // Partitions are not listed here. Devices without hardware behind them, such as loop, RAM,
    // compressed memory, mapped and RAID devices, have no "device" entry.
    if !root.join("device").exists() {
        return None;
    }
    let text = |name: &str| {
        fs::read_to_string(root.join(name))
            .ok()
            .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|text| !text.is_empty())
    };
    // Empty card readers and drives without a disc.
    if text("size").as_deref() == Some("0") {
        return None;
    }
    let model = text("device/model");
    let worldwide = ["wwid", "device/wwid"].into_iter().find_map(text);
    // Serial numbers repeat: virtual machines, cheap adapters and the namespaces of one drive use
    // the same one for several disks. Only a worldwide name does without the device name.
    let place = if worldwide.is_some() { "" } else { device };
    let serial = worldwide
        .or_else(|| ["device/serial", "serial"].into_iter().find_map(text))
        .unwrap_or_default();
    let id = SourceId::from_parts(
        "disk-device",
        &[
            model.as_deref().unwrap_or_default().as_bytes(),
            serial.as_bytes(),
            place.as_bytes(),
        ],
    );
    Some((id, model.unwrap_or_else(|| device.to_owned())))
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, ManualClock};

    use super::*;
    use crate::tests::write_files;

    fn sample(collector: &mut DiskActivityCollector, clock: &ManualClock) -> Vec<DiskActivity> {
        match collector.collect(clock.now()).expect("collects") {
            Payload::DiskActivity(sample) => sample.devices.clone(),
            other => panic!("unexpected payload {other:?}"),
        }
    }

    #[test]
    fn measures_each_disk_once() {
        let root = tempfile::tempdir().expect("creates a directory");
        write_files(
            root.path(),
            &[
                ("sys/block/nvme0n1/size", "1000"),
                ("sys/block/nvme0n1/device/model", "Fast  Disk 1TB   \n"),
                ("sys/block/nvme0n1/wwid", "eui.01\n"),
                ("sys/block/dm-0/size", "1000"),
                ("sys/block/sr0/size", "0"),
                ("sys/block/sr0/device/model", "DVD"),
                (
                    "proc/diskstats",
                    " 259 0 nvme0n1 100 0 2000 5 200 0 4000 5 0 1000 10 0 0 0 0 0 0\n \
                     259 1 nvme0n1p1 100 0 2000 5 200 0 4000 5 0 1000 10\n \
                     253 0 dm-0 100 0 2000 5 200 0 4000 5 0 1000 10\n  \
                     11 0 sr0 0 0 0 0 0 0 0 0 0 0 0\n",
                ),
            ],
        );
        let clock = ManualClock::new(0);
        let mut collector =
            DiskActivityCollector::at(&root.path().join("proc"), &root.path().join("sys"));
        let first = sample(&mut collector, &clock);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].name, "Fast Disk 1TB");
        assert_eq!(first[0].read_rate, Reading::pending());
        assert!(collector.warm_up().is_some());

        clock.advance(Duration::from_secs(2));
        write_files(
            root.path(),
            &[(
                "proc/diskstats",
                " 259 0 nvme0n1 120 0 2400 5 210 0 4000 5 0 1500 10 0 0 0 0 0 0\n",
            )],
        );
        let second = sample(&mut collector, &clock);
        assert_eq!(second[0].read_rate, Reading::Available(200.0 * 512.0));
        assert_eq!(second[0].write_rate, Reading::Available(0.0));
        assert_eq!(second[0].read_ops, Reading::Available(10.0));
        assert_eq!(second[0].write_ops, Reading::Available(5.0));
        assert_eq!(second[0].busy_percent, Reading::Available(25.0));
        assert!(collector.warm_up().is_none());

        // Unplugged, then replaced by a different disk under the same device name.
        clock.advance(Duration::from_secs(2));
        write_files(root.path(), &[("proc/diskstats", "")]);
        assert!(sample(&mut collector, &clock).is_empty());
        clock.advance(Duration::from_secs(2));
        write_files(
            root.path(),
            &[
                ("sys/block/nvme0n1/wwid", "eui.02\n"),
                (
                    "proc/diskstats",
                    " 259 0 nvme0n1 1 0 2 5 2 0 4 5 0 1 1 0 0 0 0 0 0\n",
                ),
            ],
        );
        let replaced = sample(&mut collector, &clock);
        assert_ne!(replaced[0].id, first[0].id);
        assert_eq!(replaced[0].read_rate, Reading::pending());
    }

    #[test]
    fn disks_with_the_same_serial_number_stay_apart() {
        let root = tempfile::tempdir().expect("creates a directory");
        write_files(
            root.path(),
            &[
                ("sys/block/vda/size", "1000"),
                ("sys/block/vda/device/vendor", "0x1af4"),
                ("sys/block/vda/serial", "overlayblk"),
                ("sys/block/vdb/size", "1000"),
                ("sys/block/vdb/device/vendor", "0x1af4"),
                ("sys/block/vdb/serial", "overlayblk"),
                ("sys/block/sda/size", "1000"),
                ("sys/block/sda/device/wwid", "t10.Generic"),
                ("sys/block/sdb/size", "1000"),
                ("sys/block/sdb/device/wwid", "t10.Generic"),
                (
                    "proc/diskstats",
                    " 254 0 vda 1 0 2 5 2 0 4 5 0 1 1\n 254 16 vdb 1 0 2 5 2 0 4 5 0 1 1\n \
                     8 0 sda 1 0 2 5 2 0 4 5 0 1 1\n 8 16 sdb 1 0 2 5 2 0 4 5 0 1 1\n",
                ),
            ],
        );
        let clock = ManualClock::new(0);
        let mut collector =
            DiskActivityCollector::at(&root.path().join("proc"), &root.path().join("sys"));
        let ids = |disks: Vec<DiskActivity>| -> Vec<_> {
            disks.into_iter().map(|disk| disk.id).collect()
        };
        let first = ids(sample(&mut collector, &clock));
        let distinct: std::collections::HashSet<_> = first.iter().collect();
        assert_eq!(distinct.len(), 4);
        clock.advance(Duration::from_secs(1));
        assert_eq!(ids(sample(&mut collector, &clock)), first);
    }

    #[test]
    fn a_reopened_view_does_not_show_an_average_over_the_time_it_was_closed() {
        let root = tempfile::tempdir().expect("creates a directory");
        let statistics = |sectors: u64| {
            write_files(
                root.path(),
                &[(
                    "proc/diskstats",
                    &format!(" 259 0 nvme0n1 1 0 {sectors} 5 2 0 4 5 0 1 1 0 0 0 0 0 0\n"),
                )],
            );
        };
        write_files(
            root.path(),
            &[
                ("sys/block/nvme0n1/size", "1000"),
                ("sys/block/nvme0n1/device/model", "Disk"),
            ],
        );
        statistics(0);
        let clock = ManualClock::new(0);
        let mut collector =
            DiskActivityCollector::at(&root.path().join("proc"), &root.path().join("sys"));
        sample(&mut collector, &clock);
        clock.advance(Duration::from_secs(2));
        sample(&mut collector, &clock);

        // The view closes, a large copy runs and ends, and the view opens again.
        collector.suspend();
        clock.advance(Duration::from_secs(50));
        statistics(10_000_000);
        let reopened = sample(&mut collector, &clock);
        assert_eq!(reopened[0].read_rate, Reading::pending());
        assert!(collector.warm_up().is_some());
    }
}
