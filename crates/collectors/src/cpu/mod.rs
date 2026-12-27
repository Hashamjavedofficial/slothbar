use std::time::Duration;

use slothbar_core::sample::{CoreKind, CpuSample, LogicalCpu};
use slothbar_core::{Collector, CollectorError, Payload, Reading, Timestamp, Topic};
use sysinfo::{CpuRefreshKind, System};

use crate::{WARM_UP, classify};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod detail;
#[cfg(target_os = "linux")]
pub(crate) use detail::online;
#[cfg(windows)]
#[path = "windows.rs"]
mod detail;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "other.rs"]
mod detail;

/// Measures processor utilization, frequency, temperature and power.
///
/// Utilization is the share of time in which a processor was not idle. Task Manager shows
/// "utility" instead, which also weighs the clock speed, so it reads higher while a processor
/// boosts and lower while it saves power.
#[derive(Default)]
pub struct CpuCollector {
    state: Option<State>,
}

struct State {
    system: System,
    physical_cores: Reading<usize>,
    kinds: Vec<Reading<CoreKind>>,
    detail: detail::Detail,
    measured_at: Option<Timestamp>,
    measurable: bool,
}

/// Share of the time in which processors were not idle, in percent. A value that is not known is
/// not a number.
struct Busy {
    total: f32,
    each: Vec<f32>,
}

/// What `sysinfo` does not give.
struct Extra {
    /// Processor use, where `sysinfo` is not asked for it.
    busy: Option<Busy>,
    /// Current megahertz per logical processor, where it is better than what `sysinfo` reports.
    frequencies: Option<Vec<u64>>,
    temperature: Reading<f32>,
    power: Reading<f32>,
}

impl Collector for CpuCollector {
    fn topic(&self) -> Topic {
        Topic::Cpu
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        let state = match &mut self.state {
            Some(state) => state,
            None => self.state.insert(State {
                system: System::new().map_err(|error| classify("processor usage", &error))?,
                physical_cores: Reading::from_option(System::physical_core_count().ok()),
                kinds: Vec::new(),
                detail: detail::Detail::new(),
                measured_at: None,
                measurable: false,
            }),
        };
        let mut refresh = CpuRefreshKind::nothing();
        if !detail::MEASURES_USE {
            refresh = refresh.with_usage();
        }
        if !detail::MEASURES_FREQUENCY {
            refresh = refresh.with_frequency();
        }
        state.system.refresh_cpu_specifics(refresh);

        // Utilization is a difference, so the first refresh and any too-short interval have none.
        let measurable = state
            .measured_at
            .is_some_and(|then| now.elapsed_since(then) >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        state.measured_at = Some(now);
        state.measurable = measurable;
        let percent = |value: f32| {
            if measurable && value.is_finite() {
                Reading::Available(value.clamp(0.0, 100.0))
            } else {
                Reading::pending()
            }
        };

        let cpus = state.system.cpus();
        if cpus.is_empty() {
            return Err(CollectorError::Failed(
                "No processors were reported".to_owned(),
            ));
        }
        let extra = state.detail.read(now)?;
        let busy = extra.busy.unwrap_or_else(|| Busy {
            total: state.system.global_cpu_usage(),
            each: cpus.iter().map(sysinfo::Cpu::usage).collect(),
        });
        if state.kinds.len() != busy.each.len() {
            state.kinds = core_kinds(detail::speed_classes(), busy.each.len());
        }
        let frequencies = extra
            .frequencies
            .filter(|frequencies| frequencies.len() == busy.each.len());
        Ok(CpuSample {
            model: match cpus[0].brand().trim() {
                "" => Reading::unsupported(),
                brand => Reading::Available(brand.to_owned()),
            },
            physical_cores: state.physical_cores.clone(),
            utilization: percent(busy.total),
            logical: busy
                .each
                .iter()
                .enumerate()
                .map(|(index, busy)| {
                    let megahertz = match &frequencies {
                        Some(frequencies) => frequencies[index],
                        None => cpus.get(index).map_or(0, sysinfo::Cpu::frequency),
                    };
                    LogicalCpu {
                        utilization: percent(*busy),
                        // Zero means the system did not report a frequency.
                        frequency_mhz: if megahertz > 0 {
                            Reading::Available(megahertz)
                        } else if detail::MEASURES_FREQUENCY && !measurable {
                            Reading::pending()
                        } else {
                            Reading::unsupported()
                        },
                        kind: state.kinds[index].clone(),
                    }
                })
                .collect(),
            temperature_celsius: extra.temperature,
            power_watts: extra.power,
            load_average: load_average(),
            uptime_seconds: System::uptime().map_err(|error| classify("uptime", &error))?,
        }
        .into())
    }

    fn warm_up(&self) -> Option<Duration> {
        let waiting = self.state.as_ref().is_some_and(|state| !state.measurable);
        waiting.then_some(WARM_UP)
    }

    /// Forgets every baseline, so that reopening a view does not show an average over the time it
    /// was closed.
    fn suspend(&mut self) {
        self.state = None;
    }
}

/// Turns a relative speed per processor into core kinds. Processors with one speed have no kinds.
fn core_kinds(classes: Option<Vec<u32>>, count: usize) -> Vec<Reading<CoreKind>> {
    let classes = classes.filter(|classes| classes.len() == count);
    let fastest = classes.iter().flatten().max().copied();
    let slowest = classes.iter().flatten().min().copied();
    match classes {
        Some(classes) if fastest != slowest => classes
            .into_iter()
            .map(|class| {
                Reading::Available(if Some(class) == slowest {
                    CoreKind::Efficiency
                } else {
                    CoreKind::Performance
                })
            })
            .collect(),
        _ => vec![Reading::unsupported(); count],
    }
}

fn load_average() -> Reading<[f64; 3]> {
    if cfg!(windows) {
        return Reading::unsupported();
    }
    Reading::from_option(
        System::load_average()
            .ok()
            .map(|load| [load.one, load.five, load.fifteen]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_hybrid_processor_has_core_kinds() {
        use CoreKind::{Efficiency, Performance};
        let kinds = |classes: &[u32], count| {
            core_kinds(Some(classes.to_vec()), count)
                .into_iter()
                .map(|kind| kind.value().copied())
                .collect::<Vec<_>>()
        };
        assert_eq!(kinds(&[1, 0], 2), [Some(Performance), Some(Efficiency)]);
        // Three speeds, as in some phones and laptops: only the slowest are efficiency cores.
        assert_eq!(
            kinds(&[1024, 700, 300], 3),
            [Some(Performance), Some(Performance), Some(Efficiency)]
        );
        assert_eq!(kinds(&[0, 0], 2), [None, None]);
        assert_eq!(kinds(&[1, 0], 3), [None, None, None]);
        assert_eq!(core_kinds(None, 1), [Reading::unsupported()]);
    }
}
