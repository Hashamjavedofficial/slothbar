use std::io;
use std::time::Duration;

use slothbar_core::sample::{DiskActivity, DiskActivitySample};
use slothbar_core::{Collector, CollectorError, Payload, Reading, SourceId, Timestamp, Topic};
use slothbar_native::counters::{Counter, Query};

use super::health::windows::{Inventory, number};
use crate::WARM_UP;

/// Measures disk throughput, operations and activity per physical disk.
#[derive(Default)]
pub struct DiskActivityCollector {
    pub(super) inventory: Inventory,
    counters: Option<Counters>,
    waiting: bool,
}

struct Counters {
    query: Query,
    /// Has a value from the first sample on, so it tells which disks there are.
    queue: Counter,
    read_bytes: Counter,
    written_bytes: Counter,
    reads: Counter,
    writes: Counter,
    idle: Counter,
}

impl Counters {
    fn open() -> io::Result<Self> {
        let mut query = Query::open()?;
        let mut add = |name: &str| query.add(&format!(r"\PhysicalDisk(*)\{name}"));
        let (queue, read_bytes, written_bytes, reads, writes, idle) = (
            add("Current Disk Queue Length")?,
            add("Disk Read Bytes/sec")?,
            add("Disk Write Bytes/sec")?,
            add("Disk Reads/sec")?,
            add("Disk Writes/sec")?,
            add("% Idle Time")?,
        );
        Ok(Self {
            query,
            queue,
            read_bytes,
            written_bytes,
            reads,
            writes,
            idle,
        })
    }

    fn read(&mut self, inventory: &Inventory) -> io::Result<Vec<DiskActivity>> {
        self.query.collect()?;
        let mut disks: Vec<(String, DiskActivity)> = Vec::new();
        self.query.read(self.queue, |instance, _| {
            if instance != "_Total" {
                disks.push((
                    instance.to_owned(),
                    DiskActivity {
                        id: SourceId::from_parts("disk-device", &[instance.as_bytes()]),
                        name: display_name(instance),
                        read_rate: Reading::pending(),
                        write_rate: Reading::pending(),
                        read_ops: Reading::pending(),
                        write_ops: Reading::pending(),
                        busy_percent: Reading::pending(),
                    },
                ));
            }
        })?;
        let numbers: Vec<_> = disks.iter().filter_map(|(name, _)| number(name)).collect();
        let ids = inventory.activity(&numbers);
        for (name, disk) in &mut disks {
            if let Some(id) = number(name).and_then(|n| ids.get(&n)) {
                disk.id = id.clone();
            }
        }
        let mut fill = |counter, set: fn(&mut DiskActivity, f64)| {
            self.query.read(counter, |instance, value| {
                if let Some((_, disk)) = disks.iter_mut().find(|(name, _)| name == instance) {
                    set(disk, value.max(0.0));
                }
            })
        };
        fill(self.read_bytes, |disk, value| {
            disk.read_rate = Reading::Available(value);
        })?;
        fill(self.written_bytes, |disk, value| {
            disk.write_rate = Reading::Available(value);
        })?;
        fill(self.reads, |disk, value| {
            disk.read_ops = Reading::Available(value);
        })?;
        fill(self.writes, |disk, value| {
            disk.write_ops = Reading::Available(value);
        })?;
        // "% Disk Time" counts overlapping requests more than once. Idle time does not.
        fill(self.idle, |disk, value| {
            disk.busy_percent = Reading::Available((100.0 - value).clamp(0.0, 100.0) as f32);
        })?;
        Ok(disks.into_iter().map(|(_, disk)| disk).collect())
    }
}

/// Turns the counter's "0 C: D:" into "Disk 0 (C: D:)".
fn display_name(instance: &str) -> String {
    match instance.split_once(' ') {
        Some((number, letters)) => format!("Disk {number} ({letters})"),
        None => format!("Disk {instance}"),
    }
}

impl Collector for DiskActivityCollector {
    fn topic(&self) -> Topic {
        Topic::DiskActivity
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        let counters = match &mut self.counters {
            Some(counters) => counters,
            None => self.counters.insert(Counters::open().map_err(|_| {
                CollectorError::Unsupported("Windows has no disk counters".to_owned())
            })?),
        };
        let devices = counters
            .read(&self.inventory)
            .map_err(|_| CollectorError::Failed("Could not read the disk counters".to_owned()))?;
        self.waiting = devices.iter().any(|disk| disk.read_rate.value().is_none());
        Ok(DiskActivitySample { devices }.into())
    }

    fn warm_up(&self) -> Option<Duration> {
        self.waiting.then_some(WARM_UP)
    }

    /// Closes the counters, which also forgets the baseline.
    fn suspend(&mut self) {
        self.counters = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_disks_by_number_and_drive_letters() {
        assert_eq!(display_name("0 C: D:"), "Disk 0 (C: D:)");
        assert_eq!(display_name("1"), "Disk 1");
    }
}
