//! Collectors for processor, memory, disk and process measurements.
//!
//! `sysinfo` gives the common part on every system. Modules named after a system add what it leaves
//! out, or replace it. Each collector owns its handles and reuses them.

mod catalog;
mod cpu;
mod disk;
mod memory;
mod process;

use std::time::Duration;

use slothbar_core::{Collector, CollectorError};

pub use catalog::SystemAppCatalog;
pub use cpu::CpuCollector;
pub use disk::{DiskActivityCollector, DiskHealthCollector, StorageCapacityCollector};
pub use memory::MemoryCollector;
pub use process::ProcessCollector;

/// How soon to follow up a first measurement that only set a baseline. Long enough for processor
/// times to be meaningful, and short enough for a view that just opened.
const WARM_UP: Duration = Duration::from_millis(500);

/// Every collector in this crate.
#[must_use]
pub fn all() -> Vec<Box<dyn Collector>> {
    let (activity, health) = disk::pair();
    vec![
        Box::new(CpuCollector::default()),
        Box::new(MemoryCollector::default()),
        Box::new(activity),
        Box::new(StorageCapacityCollector::default()),
        Box::new(health),
        Box::new(ProcessCollector::default()),
    ]
}

/// Classifies a `sysinfo` error without exposing its text, which can contain local paths.
fn classify(what: &str, error: &sysinfo::Error) -> CollectorError {
    match error {
        sysinfo::Error::Unsupported => CollectorError::Unsupported(what.to_owned()),
        sysinfo::Error::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => {
            CollectorError::PermissionDenied(what.to_owned())
        }
        _ => CollectorError::Failed(format!("Could not read {what}")),
    }
}

#[cfg(test)]
mod tests;
