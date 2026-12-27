use slothbar_core::sample::{Battery, BatterySample};
use slothbar_core::{Collector, CollectorError, Payload, Reading, SourceId, Timestamp, Topic};
use starship_battery::units::electric_potential::volt;
use starship_battery::units::energy::watt_hour;
use starship_battery::units::power::watt;
use starship_battery::units::ratio::percent;
use starship_battery::units::time::second;
use starship_battery::{Manager, State};

/// Reads the computer's own batteries.
#[derive(Default)]
pub struct BatteryCollector;

/// The figures of one battery in plain units, before they are judged.
#[derive(Clone, Copy, Debug)]
struct Figures {
    state: State,
    charge: f32,
    /// Always positive. The state says in which direction it flows.
    watts: f32,
    full: f32,
    design: f32,
    cycles: Option<u32>,
    to_full: Option<f32>,
    to_empty: Option<f32>,
}

impl Collector for BatteryCollector {
    fn topic(&self) -> Topic {
        Topic::Battery
    }

    fn collect(&mut self, _: Timestamp) -> Result<Payload, CollectorError> {
        let failed = |_| CollectorError::Failed("Could not read the battery".to_owned());
        // Looking again each time finds a battery that was just inserted. It is cheap enough for
        // one reading every ten seconds.
        let found = Manager::new()
            .and_then(|manager| manager.batteries())
            .map_err(failed)?;
        let mut batteries = Vec::new();
        for (index, battery) in found.enumerate() {
            // One battery that is being removed must not hide another.
            let Ok(battery) = battery else { continue };
            let part = |text: Option<&str>| text.unwrap_or_default().trim().to_owned();
            let (vendor, model, serial) = (
                part(battery.vendor()),
                part(battery.model()),
                part(battery.serial_number()),
            );
            let place = if serial.is_empty() { index as u8 } else { 0 };
            let id = SourceId::from_parts(
                "battery",
                &[
                    vendor.as_bytes(),
                    model.as_bytes(),
                    serial.as_bytes(),
                    &[place],
                ],
            );
            // Without voltage, energy converted from ampere-hours would be zero.
            let has_voltage = battery.voltage().get::<volt>() > 0.0;
            let energy = |value: f32| if has_voltage { value } else { f32::NAN };
            let name = if model.is_empty() {
                format!("Battery {}", index + 1)
            } else {
                model
            };
            batteries.push(judge(
                id,
                name,
                &Figures {
                    state: battery.state(),
                    charge: battery.state_of_charge().get::<percent>(),
                    watts: energy(battery.energy_rate().get::<watt>()),
                    full: energy(battery.energy_full().get::<watt_hour>()),
                    design: energy(battery.energy_full_design().get::<watt_hour>()),
                    cycles: battery.cycle_count(),
                    to_full: battery.time_to_full().map(|time| time.get::<second>()),
                    to_empty: battery.time_to_empty().map(|time| time.get::<second>()),
                },
            ));
        }
        if batteries.is_empty() {
            return Err(CollectorError::Unsupported(
                "This computer has no battery".to_owned(),
            ));
        }
        Ok(BatterySample { batteries }.into())
    }
}

/// Keeps what is plausible. Firmware often reports zero for what it does not know.
fn judge(id: SourceId, name: String, figures: &Figures) -> Battery {
    let positive = |value: f32| (value.is_finite() && value > 0.0).then_some(value);
    let charging = match figures.state {
        State::Charging => Some(true),
        State::Discharging | State::Empty | State::Full | State::Paused => Some(false),
        State::Unknown => None,
    };
    let (full, design) = (positive(figures.full), positive(figures.design));
    let remaining = match figures.state {
        State::Charging => figures.to_full,
        State::Discharging => figures.to_empty,
        _ => None,
    };
    Battery {
        id,
        name,
        charge_percent: Reading::from_option(
            figures
                .charge
                .is_finite()
                .then(|| figures.charge.clamp(0.0, 100.0)),
        ),
        charging: Reading::from_option(charging),
        power_watts: Reading::from_option(match figures.state {
            State::Charging => positive(figures.watts),
            State::Discharging => positive(figures.watts).map(|watts| -watts),
            State::Full | State::Paused => Some(0.0),
            State::Empty | State::Unknown => None,
        }),
        // More than four days is a guess from a rate near zero.
        remaining_seconds: Reading::from_option(
            remaining
                .and_then(positive)
                .filter(|seconds| *seconds < 4.0 * 86_400.0)
                .map(|seconds| seconds as u64),
        ),
        // New batteries can hold a little more than their design says.
        health_percent: Reading::from_option(
            full.zip(design)
                .map(|(full, design)| (full / design * 100.0).min(100.0)),
        ),
        cycles: Reading::from_option(figures.cycles.filter(|cycles| *cycles > 0)),
        full_capacity_wh: Reading::from_option(full),
        design_capacity_wh: Reading::from_option(design),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIGURES: Figures = Figures {
        state: State::Discharging,
        charge: 80.0,
        watts: 12.5,
        full: 45.0,
        design: 50.0,
        cycles: Some(120),
        to_full: None,
        to_empty: Some(7200.0),
    };

    fn judged(figures: &Figures) -> Battery {
        judge(SourceId::new("battery:1"), "Test".to_owned(), figures)
    }

    #[test]
    fn power_is_negative_while_discharging() {
        let battery = judged(&FIGURES);
        assert_eq!(battery.power_watts, Reading::Available(-12.5));
        assert_eq!(battery.charging, Reading::Available(false));
        assert_eq!(battery.remaining_seconds, Reading::Available(7200));
        assert_eq!(battery.health_percent, Reading::Available(90.0));
        assert_eq!(battery.cycles, Reading::Available(120));

        let charging = judged(&Figures {
            state: State::Charging,
            to_full: Some(600.0),
            to_empty: None,
            ..FIGURES
        });
        assert_eq!(charging.power_watts, Reading::Available(12.5));
        assert_eq!(charging.remaining_seconds, Reading::Available(600));
    }

    #[test]
    fn unknown_figures_are_missing_and_not_zero() {
        let battery = judged(&Figures {
            state: State::Unknown,
            charge: f32::NAN,
            watts: 0.0,
            full: 0.0,
            design: f32::NAN,
            cycles: Some(0),
            to_full: None,
            to_empty: None,
        });
        assert_eq!(battery.charge_percent, Reading::unsupported());
        assert_eq!(battery.charging, Reading::unsupported());
        assert_eq!(battery.power_watts, Reading::unsupported());
        assert_eq!(battery.health_percent, Reading::unsupported());
        assert_eq!(battery.cycles, Reading::unsupported());
        assert_eq!(battery.full_capacity_wh, Reading::unsupported());
        assert_eq!(battery.remaining_seconds, Reading::unsupported());
    }

    #[test]
    fn a_new_battery_is_not_healthier_than_new() {
        let battery = judged(&Figures {
            full: 53.0,
            to_empty: Some(9e9),
            ..FIGURES
        });
        assert_eq!(battery.health_percent, Reading::Available(100.0));
        assert_eq!(battery.remaining_seconds, Reading::unsupported());
    }
}
