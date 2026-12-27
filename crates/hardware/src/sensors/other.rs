use slothbar_core::sample::{Sensor, SensorKind};
use slothbar_core::{CollectorError, Reading, SourceId};
use sysinfo::Components;

pub(super) struct Source {
    components: Components,
}

impl Source {
    pub(super) fn open() -> Result<Self, CollectorError> {
        let components = Components::new()
            .map_err(|_| CollectorError::Unsupported("Temperature sensors".to_owned()))?;
        Ok(Self { components })
    }

    pub(super) fn read(&mut self) -> Result<Vec<Sensor>, CollectorError> {
        self.components.refresh(true);
        Ok(self
            .components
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
            .collect())
    }
}
