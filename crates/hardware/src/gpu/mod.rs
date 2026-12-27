use std::time::Duration;

use slothbar_core::sample::{GpuDevice, GpuSample};
use slothbar_core::{Collector, CollectorError, Payload, Timestamp, Topic};

#[cfg(any(windows, test))]
mod counters;
#[cfg(any(windows, target_os = "linux"))]
mod idle;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(windows, target_os = "linux"))]
mod nvidia;
#[cfg(not(any(windows, target_os = "linux")))]
mod other;
#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use self::windows::ProcessGpuCollector;

/// Reads the graphics processors that one driver interface can see.
///
/// Implement this once per interface (for example a vendor library or an operating system
/// counter set) and register it in [`GpuCollector::new`]. Providers must be read-only.
pub trait GpuProvider: Send {
    /// A short name for diagnostics.
    fn name(&self) -> &'static str;

    /// Reads every device this provider can see.
    ///
    /// # Errors
    ///
    /// Returns an error when the interface is missing or fails.
    fn read(&mut self, now: Timestamp) -> Result<Vec<GpuDevice>, CollectorError>;

    /// How soon to read again after a reading that only set a baseline.
    fn warm_up(&self) -> Option<Duration> {
        None
    }

    /// Releases handles while nobody looks. Baselines may be dropped.
    fn suspend(&mut self) {}
}

/// Combines graphics providers.
#[derive(Default)]
pub struct GpuCollector {
    providers: Vec<Box<dyn GpuProvider>>,
}

impl GpuCollector {
    /// Creates a collector from providers in order of preference. When two report the same
    /// device identity, the earlier one wins.
    #[must_use]
    pub fn new(providers: Vec<Box<dyn GpuProvider>>) -> Self {
        Self { providers }
    }

    /// Creates a collector with every provider for this system.
    #[must_use]
    pub fn for_this_system() -> Self {
        #[cfg(windows)]
        let providers: Vec<Box<dyn GpuProvider>> = vec![Box::<windows::WindowsGpus>::default()];
        #[cfg(target_os = "linux")]
        let providers: Vec<Box<dyn GpuProvider>> = vec![
            Box::<linux::NvidiaGpus>::default(),
            Box::<linux::DrmGpus>::default(),
        ];
        #[cfg(not(any(windows, target_os = "linux")))]
        let providers: Vec<Box<dyn GpuProvider>> = vec![Box::<other::SysinfoGpus>::default()];
        Self::new(providers)
    }
}

impl Collector for GpuCollector {
    fn topic(&self) -> Topic {
        Topic::Gpu
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        let mut devices: Vec<GpuDevice> = Vec::new();
        let mut first_error = None;
        for provider in &mut self.providers {
            match provider.read(now) {
                Ok(found) => {
                    for device in found {
                        if !devices.iter().any(|known| known.id == device.id) {
                            devices.push(device);
                        }
                    }
                }
                Err(error) => first_error = first_error.or(Some(error)),
            }
        }
        if devices.is_empty() {
            return Err(first_error.unwrap_or_else(|| {
                CollectorError::Unsupported("No supported graphics processor was found".to_owned())
            }));
        }
        Ok(GpuSample { devices }.into())
    }

    fn warm_up(&self) -> Option<Duration> {
        self.providers
            .iter()
            .filter_map(|provider| provider.warm_up())
            .min()
    }

    fn suspend(&mut self) {
        for provider in &mut self.providers {
            provider.suspend();
        }
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, ManualClock, Reading, SourceId};

    use super::*;

    struct Fake(&'static str, Result<&'static str, ()>);
    impl GpuProvider for Fake {
        fn name(&self) -> &'static str {
            self.0
        }
        fn read(&mut self, _: Timestamp) -> Result<Vec<GpuDevice>, CollectorError> {
            let id = self
                .1
                .map_err(|()| CollectorError::Failed("driver missing".to_owned()))?;
            Ok(vec![GpuDevice {
                id: SourceId::new(id),
                name: self.0.to_owned(),
                class: Reading::unsupported(),
                utilization: Reading::Available(0.0),
                engines: Vec::new(),
                dedicated_used: Reading::unsupported(),
                dedicated_total: Reading::unsupported(),
                shared_used: Reading::unsupported(),
                temperature_celsius: Reading::unsupported(),
                clock_mhz: Reading::unsupported(),
                power_watts: Reading::unsupported(),
                fan_rpm: Reading::unsupported(),
            }])
        }
    }

    fn collect(providers: Vec<Box<dyn GpuProvider>>) -> Result<Vec<String>, CollectorError> {
        match GpuCollector::new(providers).collect(ManualClock::new(0).now())? {
            Payload::Gpu(gpu) => Ok(gpu.devices.iter().map(|gpu| gpu.name.clone()).collect()),
            other => panic!("unexpected payload {other:?}"),
        }
    }

    #[test]
    fn a_missing_driver_does_not_hide_another_device() {
        let names = collect(vec![
            Box::new(Fake("vendor", Err(()))),
            Box::new(Fake("os", Ok("b"))),
        ]);
        assert_eq!(names.expect("collects"), ["os"]);
    }

    #[test]
    fn the_same_device_is_reported_once() {
        let names = collect(vec![
            Box::new(Fake("vendor", Ok("a"))),
            Box::new(Fake("os", Ok("a"))),
        ]);
        assert_eq!(names.expect("collects"), ["vendor"]);
    }

    #[test]
    fn no_provider_is_unsupported_and_not_zero() {
        assert!(matches!(
            collect(Vec::new()),
            Err(CollectorError::Unsupported(_))
        ));
    }
}
