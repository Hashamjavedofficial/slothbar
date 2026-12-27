use slothbar_core::sample::{CpuSample, LogicalCpu};
use slothbar_core::{Collector, CollectorError, Payload, Reading, Timestamp, Topic};
use sysinfo::{CpuRefreshKind, System};

use crate::classify;

/// Measures processor utilization and frequency.
#[derive(Default)]
pub struct CpuCollector {
    state: Option<State>,
}

struct State {
    system: System,
    physical_cores: Reading<usize>,
    measured_at: Option<Timestamp>,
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
                measured_at: None,
            }),
        };
        state
            .system
            .refresh_cpu_specifics(CpuRefreshKind::nothing().with_usage().with_frequency());

        // Utilization is a difference, so the first refresh and any too-short interval have none.
        let measurable = state
            .measured_at
            .is_some_and(|then| now.elapsed_since(then) >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        state.measured_at = Some(now);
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
        Ok(CpuSample {
            model: match cpus[0].brand().trim() {
                "" => Reading::unsupported(),
                brand => Reading::Available(brand.to_owned()),
            },
            physical_cores: state.physical_cores.clone(),
            utilization: percent(state.system.global_cpu_usage()),
            logical: cpus
                .iter()
                .map(|cpu| LogicalCpu {
                    utilization: percent(cpu.usage()),
                    // Zero means the system did not report a frequency.
                    frequency_mhz: Reading::from_option(
                        Some(cpu.frequency()).filter(|mhz| *mhz > 0),
                    ),
                    kind: Reading::unsupported(),
                })
                .collect(),
            temperature_celsius: Reading::unsupported(),
            power_watts: Reading::unsupported(),
            load_average: load_average(),
            uptime_seconds: System::uptime().map_err(|error| classify("uptime", &error))?,
        }
        .into())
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
