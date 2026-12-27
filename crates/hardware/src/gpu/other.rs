use slothbar_core::sample::GpuDevice;
use slothbar_core::{CollectorError, Reading, SourceId, Timestamp};
use sysinfo::Gpus;

use super::GpuProvider;

/// Reads total use through `sysinfo`. Apple graphics processors share the computer's memory, so
/// they have no memory of their own to report.
#[derive(Default)]
pub(super) struct SysinfoGpus {
    gpus: Option<Gpus>,
}

impl GpuProvider for SysinfoGpus {
    fn name(&self) -> &'static str {
        "sysinfo"
    }

    fn read(&mut self, _: Timestamp) -> Result<Vec<GpuDevice>, CollectorError> {
        let gpus = match &mut self.gpus {
            Some(gpus) => gpus,
            None => self.gpus.insert(
                Gpus::new()
                    .map_err(|_| CollectorError::Unsupported("Graphics processors".to_owned()))?,
            ),
        };
        gpus.refresh(true);
        Ok(gpus
            .iter()
            .map(|gpu| {
                let name = gpu
                    .model()
                    .or(gpu.vendor())
                    .unwrap_or("Graphics processor")
                    .to_owned();
                GpuDevice {
                    id: SourceId::from_parts(
                        "gpu",
                        &[name.as_bytes(), gpu.pci().to_string().as_bytes()],
                    ),
                    name,
                    class: Reading::unsupported(),
                    utilization: Reading::from_option(
                        gpu.usage().map(|percent| percent.clamp(0.0, 100.0)),
                    ),
                    engines: Vec::new(),
                    dedicated_used: Reading::from_option(gpu.used_memory()),
                    dedicated_total: Reading::from_option(gpu.total_memory()),
                    shared_used: Reading::unsupported(),
                    temperature_celsius: Reading::unsupported(),
                    clock_mhz: Reading::unsupported(),
                    power_watts: Reading::unsupported(),
                    fan_rpm: Reading::unsupported(),
                }
            })
            .collect())
    }

    fn suspend(&mut self) {
        self.gpus = None;
    }
}
