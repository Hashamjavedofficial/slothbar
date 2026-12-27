//! Collectors for processor, memory, disk and process measurements, built on `sysinfo`.
//!
//! Each collector owns its handles and reuses them. Native collectors can replace any of these
//! by implementing [`Collector`] for the same topic.

mod cpu;
mod disk;
mod memory;
mod process;

use slothbar_core::{Collector, CollectorError};

pub use cpu::CpuCollector;
pub use disk::{DiskActivityCollector, StorageCapacityCollector};
pub use memory::MemoryCollector;
pub use process::ProcessCollector;

/// Every collector in this crate.
#[must_use]
pub fn all() -> Vec<Box<dyn Collector>> {
    vec![
        Box::new(CpuCollector::default()),
        Box::new(MemoryCollector::default()),
        Box::new(DiskActivityCollector::default()),
        Box::new(StorageCapacityCollector::default()),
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
