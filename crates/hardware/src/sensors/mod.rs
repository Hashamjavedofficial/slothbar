use slothbar_core::sample::SensorSample;
use slothbar_core::{Collector, CollectorError, Payload, Timestamp, Topic};

#[cfg(target_os = "linux")]
pub(crate) mod hwmon;
#[cfg(target_os = "linux")]
use hwmon as source;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "other.rs"]
mod source;
#[cfg(windows)]
#[path = "windows.rs"]
mod source;

/// Reads the sensors that the operating system shows to normal users.
#[derive(Default)]
pub struct SensorCollector {
    source: Option<source::Source>,
}

impl Collector for SensorCollector {
    fn topic(&self) -> Topic {
        Topic::Sensors
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        let source = match &mut self.source {
            Some(source) => source,
            None => self.source.insert(source::Source::open()?),
        };
        let sensors = source.read()?;
        if sensors.is_empty() {
            return Err(CollectorError::Unsupported(
                "No readable sensors were found".to_owned(),
            ));
        }
        Ok(SensorSample { sensors }.into())
    }

    fn suspend(&mut self) {
        self.source = None;
    }
}
