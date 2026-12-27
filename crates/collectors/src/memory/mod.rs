use slothbar_core::sample::{MemoryPressure, MemorySample};
use slothbar_core::{Collector, CollectorError, Payload, Reading, Timestamp, Topic};
use sysinfo::System;

use crate::classify;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod detail;
#[cfg(windows)]
#[path = "windows.rs"]
mod detail;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "other.rs"]
mod detail;

/// Measures physical memory and swap.
#[derive(Default)]
pub struct MemoryCollector {
    state: Option<(System, detail::Detail)>,
}

/// What `sysinfo` does not give.
struct Extra {
    installed: Reading<u64>,
    cached: Reading<u64>,
    compressed: Reading<u64>,
    pressure: Reading<MemoryPressure>,
}

impl Collector for MemoryCollector {
    fn topic(&self) -> Topic {
        Topic::Memory
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        let (system, detail) = match &mut self.state {
            Some(state) => state,
            None => {
                let system = System::new().map_err(|error| classify("memory usage", &error))?;
                self.state.insert((system, detail::Detail::new()))
            }
        };
        system.refresh_memory();
        let total = system.total_memory();
        if total == 0 {
            return Err(CollectorError::Failed(
                "Total memory was not reported".to_owned(),
            ));
        }
        let available = system.available_memory().min(total);
        let extra = detail.read(now);
        Ok(MemorySample {
            // Firmware tables can be wrong in virtual machines. Less than the system uses is
            // certainly wrong.
            installed: match extra.installed {
                Reading::Available(installed) if installed < total => Reading::unsupported(),
                installed => installed,
            },
            total,
            used: total - available,
            available,
            cached: extra.cached,
            compressed: extra.compressed,
            swap_total: system.total_swap(),
            swap_used: system.used_swap(),
            pressure: extra.pressure,
        }
        .into())
    }
}
