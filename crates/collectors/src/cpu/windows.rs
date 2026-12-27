use slothbar_core::{Reading, Timestamp, Unavailable, UnavailableKind};
use slothbar_native::counters::{Counter, Query};
use slothbar_native::processors;

use super::Extra;

pub(super) const MEASURES_FREQUENCY: bool = true;

pub(super) struct Detail {
    clock: Option<Clock>,
    power: Option<(Query, Counter)>,
}

/// Windows reports the rated speed and the current speed as a percentage of it, which is above 100
/// while the processor boosts.
struct Clock {
    query: Query,
    rated: Counter,
    performance: Counter,
}

impl Detail {
    pub(super) fn new() -> Self {
        Self {
            clock: Clock::open().ok(),
            power: open_power().ok(),
        }
    }

    pub(super) fn read(&mut self, _: Timestamp) -> Extra {
        Extra {
            frequencies: self.clock.as_mut().and_then(Clock::read),
            temperature: Unavailable::new(UnavailableKind::Unsupported)
                .with_detail("Windows gives the processor temperature only to drivers")
                .into(),
            power: match &mut self.power {
                Some((query, counter)) => package_power(query, *counter),
                None => no_power(),
            },
        }
    }
}

impl Clock {
    fn open() -> std::io::Result<Self> {
        let mut query = Query::open()?;
        let rated = query.add(r"\Processor Information(*)\Processor Frequency")?;
        let performance = query.add(r"\Processor Information(*)\% Processor Performance")?;
        Ok(Self {
            query,
            rated,
            performance,
        })
    }

    fn read(&mut self) -> Option<Vec<u64>> {
        self.query.collect().ok()?;
        let mut processors = Vec::new();
        self.query
            .read(self.rated, |name, megahertz| {
                if let Some(place) = place(name) {
                    processors.push((place, megahertz, None));
                }
            })
            .ok()?;
        self.query
            .read(self.performance, |name, percent| {
                let place = place(name);
                if let Some(processor) = processors.iter_mut().find(|p| Some(p.0) == place) {
                    processor.2 = Some(percent);
                }
            })
            .ok()?;
        processors.sort_unstable_by_key(|processor| processor.0);
        processors
            .into_iter()
            .map(|(_, megahertz, percent)| Some((megahertz * percent? / 100.0).round() as u64))
            .collect()
    }
}

/// Reads "group,number" and rejects totals such as "0,_Total".
fn place(name: &str) -> Option<(u32, u32)> {
    let (group, number) = name.split_once(',')?;
    Some((group.parse().ok()?, number.parse().ok()?))
}

fn open_power() -> std::io::Result<(Query, Counter)> {
    let mut query = Query::open()?;
    let counter = query.add(r"\Energy Meter(*)\Power")?;
    Ok((query, counter))
}

/// Adds up the processor packages, in watts. The counter is in milliwatts.
fn package_power(query: &mut Query, counter: Counter) -> Reading<f32> {
    let mut total = None;
    let read = query.collect().and_then(|()| {
        query.read(counter, |name, milliwatts| {
            // Such as "RAPL_Package0_PKG". Other channels are parts of a package.
            if name.ends_with("_PKG") {
                *total.get_or_insert(0.0) += milliwatts / 1000.0;
            }
        })
    });
    match total {
        Some(watts) if read.is_ok() && watts > 0.0 => Reading::Available(watts as f32),
        _ => no_power(),
    }
}

fn no_power() -> Reading<f32> {
    Unavailable::new(UnavailableKind::Unsupported)
        .with_detail("This computer has no energy meter that Windows can read")
        .into()
}

pub(super) fn speed_classes() -> Option<Vec<u32>> {
    let classes = processors::efficiency_classes().ok()?;
    Some(classes.into_iter().map(u32::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_are_not_processors() {
        assert_eq!(place("1,12"), Some((1, 12)));
        assert_eq!(place("0,_Total"), None);
        assert_eq!(place("_Total"), None);
    }
}
