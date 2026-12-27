use slothbar_core::sample::{Sensor, SensorKind, SensorSample};
use slothbar_core::{Collector, CollectorError, Payload, Reading, SourceId, Timestamp, Topic};
use sysinfo::Components;

/// Reads temperatures that the operating system exposes without extra permissions.
#[derive(Default)]
pub struct SensorCollector {
    components: Option<Components>,
}

impl Collector for SensorCollector {
    fn topic(&self) -> Topic {
        Topic::Sensors
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        let components = match &mut self.components {
            Some(components) => components,
            None => self.components.insert(
                Components::new()
                    .map_err(|_| CollectorError::Unsupported("Temperature sensors".to_owned()))?,
            ),
        };
        components.refresh(true);
        let sensors: Vec<_> = components
            .iter()
            .enumerate()
            .map(|(index, component)| {
                let label = component.label().to_owned();
                let id = match component.id() {
                    Some(id) => SourceId::from_parts("sensor", &[id.as_bytes()]),
                    None => SourceId::from_parts("sensor", &[label.as_bytes(), &[index as u8]]),
                };
                let value = component
                    .temperature()
                    .filter(|celsius| celsius.is_finite());
                Sensor {
                    id,
                    label,
                    kind: SensorKind::Temperature,
                    value: Reading::from_option(value),
                }
            })
            .collect();
        if sensors.is_empty() {
            return Err(CollectorError::Unsupported(
                "No readable sensors were found".to_owned(),
            ));
        }
        Ok(SensorSample { sensors }.into())
    }
}
