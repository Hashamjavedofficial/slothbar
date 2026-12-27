use slothbar_core::{CollectorError, Reading, Timestamp, Unavailable, UnavailableKind};
use slothbar_native::counters::{Counter, Query};
use slothbar_native::processors::{self, ProcessorTimes};

use super::{Busy, Extra};

pub(super) const MEASURES_FREQUENCY: bool = true;
pub(super) const MEASURES_USE: bool = true;

pub(super) struct Detail {
    times: Vec<ProcessorTimes>,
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
            times: Vec::new(),
            clock: Clock::open().ok(),
            power: open_power().ok(),
        }
    }

    pub(super) fn read(&mut self, _: Timestamp) -> Result<Extra, CollectorError> {
        Ok(Extra {
            busy: Some(self.busy()?),
            frequencies: self.clock.as_mut().and_then(Clock::read),
            temperature: Unavailable::new(UnavailableKind::Unsupported)
                .with_detail("Windows gives the processor temperature only to drivers")
                .into(),
            power: match &mut self.power {
                Some((query, counter)) => package_power(query, *counter),
                None => no_power(),
            },
        })
    }
}

impl Detail {
    /// Processor use since the previous call.
    fn busy(&mut self) -> Result<Busy, CollectorError> {
        let times = processors::times()
            .map_err(|_| CollectorError::Failed("Could not read processor times".to_owned()))?;
        let before = std::mem::replace(&mut self.times, times);
        Ok(busy(&before, &self.times))
    }
}

fn busy(before: &[ProcessorTimes], after: &[ProcessorTimes]) -> Busy {
    // Processors can be added while the computer runs.
    if before.len() != after.len() {
        return Busy {
            total: f32::NAN,
            each: vec![f32::NAN; after.len()],
        };
    }
    let spent: Vec<_> = before
        .iter()
        .zip(after)
        .map(|(before, after)| {
            (
                after.idle.saturating_sub(before.idle),
                after.total.saturating_sub(before.total),
            )
        })
        .collect();
    // Without any time in between, this divides by zero and gives no number.
    let percent = |(idle, total): (u64, u64)| (100.0 - idle as f64 / total as f64 * 100.0) as f32;
    let whole = spent
        .iter()
        .fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
    Busy {
        total: percent(whole),
        each: spent.into_iter().map(percent).collect(),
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
    fn use_is_the_time_without_idling() {
        let times = |list: &[(u64, u64)]| -> Vec<_> {
            list.iter()
                .map(|&(idle, total)| ProcessorTimes { idle, total })
                .collect()
        };
        let before = times(&[(100, 200), (0, 50)]);
        let after = times(&[(110, 240), (40, 90)]);
        let measured = busy(&before, &after);
        assert_eq!(measured.each, [75.0, 0.0]);
        assert!((measured.total - 37.5).abs() < 0.001);

        assert!(busy(&after, &after).total.is_nan());
        let first = busy(&[], &after);
        assert!(first.total.is_nan() && first.each.len() == 2);
    }

    #[test]
    fn totals_are_not_processors() {
        assert_eq!(place("1,12"), Some((1, 12)));
        assert_eq!(place("0,_Total"), None);
        assert_eq!(place("_Total"), None);
    }
}
