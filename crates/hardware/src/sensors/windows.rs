use std::io;

use slothbar_core::sample::{Sensor, SensorKind};
use slothbar_core::{CollectorError, Reading, SourceId};
use slothbar_native::counters::{Counter, Query};

/// Reads the thermal zones of the firmware and the energy meters of the processor.
///
/// A thermal zone is a place the maker chose. It is often near the processor, but it is not the
/// processor's own temperature, and some computers report a fixed number.
pub(super) struct Source {
    zones: Option<(Query, Counter)>,
    meters: Option<(Query, Counter)>,
}

fn open(path: &str) -> io::Result<(Query, Counter)> {
    let mut query = Query::open()?;
    let counter = query.add(path)?;
    Ok((query, counter))
}

impl Source {
    pub(super) fn open() -> Result<Self, CollectorError> {
        Ok(Self {
            zones: open(r"\Thermal Zone Information(*)\High Precision Temperature").ok(),
            meters: open(r"\Energy Meter(*)\Power").ok(),
        })
    }

    pub(super) fn read(&mut self) -> Result<Vec<Sensor>, CollectorError> {
        let mut sensors = Vec::new();
        let failed = |_| CollectorError::Failed("Could not read the sensors".to_owned());
        if let Some((query, counter)) = &mut self.zones {
            query.collect().map_err(failed)?;
            query
                .read(*counter, |name, value| {
                    if name != "_Total" {
                        sensors.push(sensor(
                            name,
                            format!("Thermal zone {}", zone_name(name)),
                            SensorKind::Temperature,
                            celsius(value),
                        ));
                    }
                })
                .map_err(failed)?;
        }
        if let Some((query, counter)) = &mut self.meters {
            query.collect().map_err(failed)?;
            query
                .read(*counter, |name, milliwatts| {
                    if name != "_Total" {
                        sensors.push(sensor(
                            name,
                            name.replace('_', " "),
                            SensorKind::Power,
                            Some((milliwatts / 1000.0) as f32),
                        ));
                    }
                })
                .map_err(failed)?;
        }
        Ok(sensors)
    }
}

fn sensor(name: &str, label: String, kind: SensorKind, value: Option<f32>) -> Sensor {
    Sensor {
        id: SourceId::from_parts("sensor", &[name.as_bytes(), &[kind as u8]]),
        label,
        kind,
        value: Reading::from_option(value),
    }
}

/// Shortens a firmware path such as `\_TZ.THRM` to `THRM`.
fn zone_name(name: &str) -> &str {
    name.rsplit(['.', '\\']).next().unwrap_or(name)
}

/// The counter is in tenths of a kelvin. Zones without a sensor report zero kelvin or exactly
/// freezing.
fn celsius(tenths_of_kelvin: f64) -> Option<f32> {
    let celsius = tenths_of_kelvin / 10.0 - 273.15;
    (celsius > 0.1 && celsius < 200.0).then_some(celsius as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_zones_and_rejects_placeholders() {
        assert!(celsius(3231.5).is_some_and(|value| (value - 50.0).abs() < 0.01));
        assert_eq!(celsius(0.0), None);
        assert_eq!(celsius(2732.0), None);
        assert_eq!(zone_name(r"\_TZ.THRM"), "THRM");
        assert_eq!(zone_name("CPUZ"), "CPUZ");
    }
}
