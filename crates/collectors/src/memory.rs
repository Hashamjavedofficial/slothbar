use slothbar_core::sample::MemorySample;
use slothbar_core::{Collector, CollectorError, Payload, Reading, Timestamp, Topic};
use sysinfo::System;

use crate::classify;

/// Measures physical memory and swap.
#[derive(Default)]
pub struct MemoryCollector {
    system: Option<System>,
}

impl Collector for MemoryCollector {
    fn topic(&self) -> Topic {
        Topic::Memory
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        let system = match &mut self.system {
            Some(system) => system,
            None => self
                .system
                .insert(System::new().map_err(|error| classify("memory usage", &error))?),
        };
        system.refresh_memory();
        let total = system.total_memory();
        if total == 0 {
            return Err(CollectorError::Failed(
                "Total memory was not reported".to_owned(),
            ));
        }
        let available = system.available_memory().min(total);
        Ok(MemorySample {
            total,
            used: total - available,
            available,
            cached: Reading::unsupported(),
            compressed: Reading::unsupported(),
            swap_total: system.total_swap(),
            swap_used: system.used_swap(),
            installed: Reading::unsupported(),
            pressure: Reading::unsupported(),
        }
        .into())
    }
}
