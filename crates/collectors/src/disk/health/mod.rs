//! One collector for the page, overlay, history and command line.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, test))]
mod report;
#[cfg(windows)]
pub(super) mod windows;

use slothbar_core::{Collector, CollectorError, Payload, Timestamp, Topic};
#[cfg(any(windows, target_os = "linux"))]
use slothbar_core::{
    Reading, SourceId, Unavailable, UnavailableKind,
    disk::{DiskHealth, DiskHealthSample},
};

/// Collects only device metadata and read-only health reports.
#[derive(Default)]
pub struct DiskHealthCollector {
    #[cfg(windows)]
    pub(super) inventory: windows::Inventory,
    #[cfg(any(windows, target_os = "linux"))]
    pub(super) previous: Vec<DiskHealth>,
}

impl Collector for DiskHealthCollector {
    fn topic(&self) -> Topic {
        Topic::DiskHealth
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        #[cfg(windows)]
        let disks = windows::read(&self.inventory)?;
        #[cfg(target_os = "linux")]
        let disks = linux::read()?;
        #[cfg(any(windows, target_os = "linux"))]
        {
            self.previous = retain_sleeping(disks, &self.previous);
            Ok(DiskHealthSample {
                disks: self.previous.clone(),
            }
            .into())
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        Err(CollectorError::Unsupported(
            if cfg!(target_os = "macos") {
                "Disk health is not available on macOS yet"
            } else {
                "Disk health is not available on this system yet"
            }
            .into(),
        ))
    }
}

#[cfg(any(windows, target_os = "linux"))]
fn retain_sleeping(mut disks: Vec<DiskHealth>, previous: &[DiskHealth]) -> Vec<DiskHealth> {
    for disk in &mut disks {
        if disk.cached
            && let Some(last) = previous.iter().find(|d| d.id == disk.id)
        {
            *disk = last.clone();
            disk.cached = true;
        }
    }
    disks
}

#[cfg(any(windows, target_os = "linux"))]
fn missing(id: SourceId, name: String, reason: &'static str) -> DiskHealth {
    let why = Unavailable::new(UnavailableKind::Unsupported).with_detail(reason);
    DiskHealth {
        id,
        name,
        cached: false,
        reported_at: None,
        kind: Default::default(),
        volumes: vec![],
        attributes: vec![],
        interface: Reading::unsupported(),
        firmware: Reading::unsupported(),
        serial: Reading::unsupported(),
        capacity: Reading::unsupported(),
        rotation_rpm: Reading::unsupported(),
        life_left_percent: why.clone().into(),
        written_bytes: why.clone().into(),
        read_bytes: why.clone().into(),
        temperature_celsius: why.clone().into(),
        temperature_limit_celsius: Reading::unsupported(),
        power_on_hours: why.clone().into(),
        power_cycles: why.clone().into(),
        unsafe_shutdowns: Reading::unsupported(),
        spare_percent: Reading::unsupported(),
        spare_threshold_percent: Reading::unsupported(),
        media_errors: Reading::unsupported(),
        reallocated_sectors: Reading::unsupported(),
        pending_sectors: Reading::unsupported(),
        uncorrectable_sectors: Reading::unsupported(),
        failure_predicted: why.clone().into(),
        warnings: why.into(),
    }
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_sleeping_disk_keeps_its_last_values() {
        let mut old = missing(SourceId::new("first"), "disk".into(), "no report");
        old.written_bytes = Reading::Available(123);
        let mut asleep = missing(old.id.clone(), "disk".into(), "asleep");
        asleep.cached = true;
        let mut other = asleep.clone();
        other.id = SourceId::new("other");
        let now = retain_sleeping(vec![asleep, other], &[old]);
        assert_eq!(now[0].written_bytes.value(), Some(&123));
        assert!(now[0].cached && now[1].written_bytes.value().is_none());
        assert!(retain_sleeping(vec![], &now).is_empty());
    }
}
