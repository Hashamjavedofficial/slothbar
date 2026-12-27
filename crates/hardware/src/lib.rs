//! Graphics processors, sensors and batteries. Everything here only reads.

mod battery;
mod gpu;
mod power_source;
mod sensors;

use std::time::Duration;

use slothbar_core::Collector;

pub use battery::BatteryCollector;
#[cfg(windows)]
pub use gpu::ProcessGpuCollector;
pub use gpu::{GpuCollector, GpuProvider};
pub use power_source::on_battery;
pub use sensors::SensorCollector;

/// How soon to follow up a first measurement that only set a baseline.
#[cfg_attr(not(windows), allow(dead_code))]
const WARM_UP: Duration = Duration::from_millis(500);

/// Every collector in this crate.
#[must_use]
pub fn all() -> Vec<Box<dyn Collector>> {
    vec![
        Box::new(GpuCollector::for_this_system()),
        #[cfg(windows)]
        Box::<ProcessGpuCollector>::default(),
        Box::<SensorCollector>::default(),
        Box::<BatteryCollector>::default(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Creates files with their directories, as a stand-in for `/sys`.
    #[cfg(target_os = "linux")]
    pub(crate) fn write_files(root: &std::path::Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().expect("has a directory")).expect("creates it");
            std::fs::write(path, text).expect("writes the file");
        }
    }

    #[test]
    fn every_collector_answers_on_a_computer_without_its_hardware() {
        let clock = slothbar_core::SystemClock::new();
        for mut collector in all() {
            let topic = collector.topic();
            for _ in 0..2 {
                let update = slothbar_core::engine::collect_once(&mut *collector, &clock);
                // A panic becomes this text.
                let crashed = update
                    .result
                    .err()
                    .is_some_and(|reason| reason.detail.as_deref() == Some("The collector failed"));
                assert!(!crashed, "{topic:?}");
            }
            collector.suspend();
        }
    }
}
