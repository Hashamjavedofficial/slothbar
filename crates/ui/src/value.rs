//! Values as numbers and text, the same way on every surface.

use jiff::Timestamp as Instant;
use jiff::tz::TimeZone;
use slothbar_core::layout::Metric;
use slothbar_core::settings::Settings;
use slothbar_core::units::{RateUnit, TemperatureUnit, UnitFormat};
use slothbar_core::{Reading, Snapshot, Timestamp, Topic, Unavailable, UnavailableKind};

/// A number and its unit, kept apart because the unit is drawn smaller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figure {
    /// The number, such as `32.4`.
    pub number: String,
    /// The unit, such as `Mbps`.
    pub unit: String,
}

impl Figure {
    fn split(text: &str) -> Self {
        let (number, unit) = text.split_once(' ').unwrap_or((text, ""));
        Self {
            number: number.to_owned(),
            unit: unit.to_owned(),
        }
    }

    /// The number with its unit. A percent sign follows directly, as the design system asks.
    #[must_use]
    pub fn text(&self) -> String {
        match self.unit.as_str() {
            "" => self.number.clone(),
            "%" => format!("{}%", self.number),
            unit => format!("{} {unit}", self.number),
        }
    }
}

/// The topic that measures `metric`. Unlike the general mapping, temperature follows the
/// processor, whose package sensor is the one that is shown.
#[must_use]
pub const fn topic(metric: Metric) -> Option<Topic> {
    match metric {
        Metric::Temperature => Some(Topic::Cpu),
        other => slothbar_widgets::topic(other),
    }
}

/// The latest value of `metric`, in the units of the engine's metric history.
#[must_use]
pub fn current(
    metric: Metric,
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
) -> Reading<f64> {
    let age = |topic| settings.sampling.max_age(topic);
    match metric {
        Metric::Cpu => and_then(snapshot.cpu.fresh(now, age(Topic::Cpu)), |cpu| {
            cpu.utilization.clone().map(f64::from)
        }),
        Metric::Temperature => and_then(snapshot.cpu.fresh(now, age(Topic::Cpu)), |cpu| {
            cpu.temperature_celsius.clone().map(f64::from)
        }),
        Metric::Memory => and_then(snapshot.memory.fresh(now, age(Topic::Memory)), |memory| {
            memory.used_percent().map(f64::from)
        }),
        Metric::Gpu => and_then(snapshot.gpu.fresh(now, age(Topic::Gpu)), |gpu| {
            let busiest = gpu
                .devices
                .iter()
                .filter_map(|device| device.utilization.value().copied())
                .reduce(f32::max);
            match (busiest, gpu.devices.first()) {
                (Some(value), _) => Reading::Available(f64::from(value)),
                (None, Some(device)) => device.utilization.clone().map(f64::from),
                (None, None) => Unavailable::new(UnavailableKind::Unsupported)
                    .with_detail("No graphics processor was found")
                    .into(),
            }
        }),
        Metric::Download | Metric::Upload => and_then(
            snapshot.network.fresh(now, age(Topic::Network)),
            |network| {
                network.selected_rate().map(|rate| {
                    if metric == Metric::Download {
                        rate.received
                    } else {
                        rate.transmitted
                    }
                })
            },
        ),
        Metric::Disk => and_then(
            snapshot.disk_activity.fresh(now, age(Topic::DiskActivity)),
            |disks| disks.total_rate().map(|rate| rate.read + rate.written),
        ),
        Metric::Battery => {
            and_then(
                snapshot.battery.fresh(now, age(Topic::Battery)),
                |sample| match sample.batteries.as_slice() {
                    [battery] => battery.charge_percent.clone().map(f64::from),
                    [] => Unavailable::new(UnavailableKind::Unsupported)
                        .with_detail("This computer has no battery")
                        .into(),
                    _ => Unavailable::new(UnavailableKind::Unsupported)
                        .with_detail("Several batteries have no single charge level")
                        .into(),
                },
            )
        }
        Metric::Latency => and_then(
            snapshot.quality.fresh(now, age(Topic::Quality)),
            |quality| quality.latency_millis.clone(),
        ),
        Metric::Quota | Metric::Clock => Reading::unsupported(),
    }
}

fn and_then<T, U>(reading: Reading<T>, next: impl FnOnce(T) -> Reading<U>) -> Reading<U> {
    match reading {
        Reading::Available(value) => next(value),
        Reading::Unavailable(reason) => reason.into(),
    }
}

/// Formats a value in the units of the engine's metric history. `decimals` replaces the default
/// number of digits.
#[must_use]
pub fn figure(metric: Metric, value: f64, units: UnitFormat, decimals: Option<u8>) -> Figure {
    let units = UnitFormat {
        precision: decimals.unwrap_or(units.precision),
        ..units
    };
    let plain = |value: f64, digits: u8, unit: &str| Figure {
        number: format!("{value:.*}", usize::from(digits.min(3))),
        unit: unit.to_owned(),
    };
    match metric {
        Metric::Cpu | Metric::Gpu | Metric::Memory | Metric::Battery | Metric::Quota => {
            plain(value, decimals.unwrap_or(0), "%")
        }
        Metric::Download | Metric::Upload => Figure::split(&units.rate(value)),
        // Disks are compared with file sizes, so they are always in bytes.
        Metric::Disk => Figure::split(&disk_rate(value, units)),
        Metric::Temperature => match units.temperature {
            TemperatureUnit::Celsius => plain(value, decimals.unwrap_or(0), "°C"),
            TemperatureUnit::Fahrenheit => plain(value * 1.8 + 32.0, decimals.unwrap_or(0), "°F"),
        },
        Metric::Latency => plain(value, decimals.unwrap_or(0), "ms"),
        Metric::Clock => plain(value, 0, ""),
    }
}

/// Formats a disk rate, which is always in bytes.
#[must_use]
pub fn disk_rate(bytes_per_second: f64, units: UnitFormat) -> String {
    UnitFormat {
        rate: RateUnit::Bytes,
        ..units
    }
    .rate(bytes_per_second)
}

/// The latest value of `metric` as text, including the clock.
#[must_use]
pub fn latest(
    metric: Metric,
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
    decimals: Option<u8>,
    zone: &TimeZone,
) -> Reading<Figure> {
    if metric == Metric::Clock {
        return Reading::Available(Figure {
            number: time_of_day(now.unix_millis, zone, false),
            unit: String::new(),
        });
    }
    current(metric, snapshot, now, settings)
        .map(|value| figure(metric, value, settings.units, decimals))
}

/// Local time such as `14:32`, or `14:32:08` with seconds.
#[must_use]
pub fn time_of_day(unix_millis: i64, zone: &TimeZone, seconds: bool) -> String {
    let Ok(instant) = Instant::from_millisecond(unix_millis) else {
        return "–".to_owned();
    };
    let format = if seconds { "%H:%M:%S" } else { "%H:%M" };
    instant
        .to_zoned_datetime(zone.clone())
        .strftime(format)
        .to_string()
}

/// How far local time is ahead of UTC at a moment, in milliseconds.
#[must_use]
pub fn offset_millis(unix_millis: i64, zone: &TimeZone) -> i64 {
    Instant::from_millisecond(unix_millis)
        .map_or(0, |at| i64::from(zone.to_offset(at).seconds()) * 1000)
}

/// A length of time in its two largest units, such as `6 h 12 min`.
#[must_use]
pub fn duration(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{seconds} s"),
        (0, 0, _) => format!("{minutes} min"),
        (0, _, _) => format!("{hours} h {minutes} min"),
        (1, _, _) => format!("1 day {hours} h"),
        _ => format!("{days} days {hours} h"),
    }
}

/// The full name of a metric.
#[must_use]
pub const fn name(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "CPU",
        Metric::Gpu => "GPU",
        Metric::Memory => "RAM",
        Metric::Download => "Download",
        Metric::Upload => "Upload",
        Metric::Disk => "Disk",
        Metric::Temperature => "CPU temperature",
        Metric::Battery => "Battery",
        Metric::Latency => "Internet latency",
        Metric::Quota => "Data quota",
        Metric::Clock => "Clock",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disks_stay_in_bytes_and_networks_follow_the_setting() {
        let units = UnitFormat::default();
        let text = |metric| figure(metric, 1_000_000.0, units, None).text();
        assert_eq!(text(Metric::Disk), "1.0 MB/s");
        assert_eq!(text(Metric::Download), "8.0 Mbps");
        let two = figure(Metric::Download, 1_000_000.0, units, Some(2));
        assert_eq!((two.number.as_str(), two.unit.as_str()), ("8.00", "Mbps"));
        assert_eq!(figure(Metric::Cpu, 24.4, units, None).text(), "24%");
    }

    #[test]
    fn local_time_follows_daylight_saving() {
        let zone = TimeZone::get("Europe/Berlin").expect("is known");
        // One second before and after clocks move from 02:00 to 03:00 on 28 March 2027.
        assert_eq!(time_of_day(1_806_195_599_000, &zone, true), "01:59:59");
        assert_eq!(time_of_day(1_806_195_601_000, &zone, true), "03:00:01");
    }

    #[test]
    fn durations_use_two_units() {
        assert_eq!(duration(42), "42 s");
        assert_eq!(duration(6 * 3600 + 12 * 60 + 5), "6 h 12 min");
        assert_eq!(duration(3 * 86_400 + 3600), "3 days 1 h");
    }
}
