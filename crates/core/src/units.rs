//! Unit conversion and display formatting for bytes and transfer rates.
//!
//! Measurements are stored as integer bytes and bytes per second. Conversion happens only here,
//! at the edge, so every surface agrees.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Average bytes per second over an interval, or `None` for an empty interval.
#[must_use]
pub fn bytes_per_second(bytes: u64, elapsed: Duration) -> Option<f64> {
    let seconds = elapsed.as_secs_f64();
    (seconds > 0.0).then(|| bytes as f64 / seconds)
}

/// Whether unit steps are powers of 1000 or 1024.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitBase {
    /// kB, MB, GB: steps of 1000.
    #[default]
    Decimal,
    /// KiB, MiB, GiB: steps of 1024.
    Binary,
}

/// Whether a transfer rate is shown in bits or bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateUnit {
    /// Bits per second, as network links are advertised.
    #[default]
    Bits,
    /// Bytes per second, as file transfers are shown.
    Bytes,
}

/// The scale for temperatures. Measurements are always in degrees Celsius.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemperatureUnit {
    /// Degrees Celsius.
    #[default]
    Celsius,
    /// Degrees Fahrenheit.
    Fahrenheit,
}

/// How to print bytes, rates and temperatures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UnitFormat {
    /// Bits or bytes for rates. Totals are always in bytes.
    pub rate: RateUnit,
    /// Decimal or binary steps.
    pub base: UnitBase,
    /// Digits after the decimal point, up to 3. Plain bytes and bits never have any.
    pub precision: u8,
    /// Celsius or Fahrenheit.
    pub temperature: TemperatureUnit,
}

impl Default for UnitFormat {
    fn default() -> Self {
        Self {
            rate: RateUnit::Bits,
            base: UnitBase::Decimal,
            precision: 1,
            temperature: TemperatureUnit::Celsius,
        }
    }
}

const DECIMAL_PREFIXES: [&str; 6] = ["", "k", "M", "G", "T", "P"];
const BINARY_PREFIXES: [&str; 6] = ["", "Ki", "Mi", "Gi", "Ti", "Pi"];

impl UnitFormat {
    /// Formats a byte count, such as `1.5 GB`.
    #[must_use]
    pub fn bytes(self, bytes: u64) -> String {
        self.scaled(bytes as f64, "B")
    }

    /// Formats an amount of memory, such as `1.5 GiB`. Memory is made and sold in powers of 1024,
    /// so it always uses binary steps: a computer with 16 GiB never shows as 17.2 GB.
    #[must_use]
    pub fn memory(self, bytes: u64) -> String {
        Self {
            base: UnitBase::Binary,
            ..self
        }
        .bytes(bytes)
    }

    /// Formats a transfer rate given in bytes per second, such as `32.0 Mbps`.
    #[must_use]
    pub fn rate(self, bytes_per_second: f64) -> String {
        match self.rate {
            RateUnit::Bits => self.scaled(bytes_per_second * 8.0, "bps"),
            RateUnit::Bytes => self.scaled(bytes_per_second, "B/s"),
        }
    }

    /// Formats a temperature given in degrees Celsius to the nearest degree, such as `61 °C`.
    #[must_use]
    pub fn temperature(self, celsius: f32) -> String {
        match self.temperature {
            TemperatureUnit::Celsius => format!("{celsius:.0} °C"),
            TemperatureUnit::Fahrenheit => format!("{:.0} °F", celsius * 1.8 + 32.0),
        }
    }

    fn scaled(self, value: f64, suffix: &str) -> String {
        let (step, prefixes) = match self.base {
            UnitBase::Decimal => (1000.0, DECIMAL_PREFIXES),
            UnitBase::Binary => (1024.0, BINARY_PREFIXES),
        };
        let precision = usize::from(self.precision.min(3));
        let rounding = 0.5 / 10_f64.powi(i32::from(self.precision.min(3)));
        let mut value = if value.is_finite() {
            value.max(0.0)
        } else {
            0.0
        };
        let mut index = 0;
        // Step up before rounding would print a full step, such as "1000.0 kB".
        while index + 1 < prefixes.len() && value + if index == 0 { 0.5 } else { rounding } >= step
        {
            value /= step;
            index += 1;
        }
        let precision = if index == 0 { 0 } else { precision };
        format!("{value:.precision$} {}{suffix}", prefixes[index])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_million_bytes_in_one_and_a_half_seconds_is_32_mbps() {
        let rate = bytes_per_second(6_000_000, Duration::from_millis(1500)).expect("has a rate");
        assert_eq!(UnitFormat::default().rate(rate), "32.0 Mbps");
    }

    #[test]
    fn an_empty_interval_has_no_rate() {
        assert_eq!(bytes_per_second(1, Duration::ZERO), None);
    }

    #[test]
    fn labels_match_the_selected_base() {
        let decimal = UnitFormat {
            rate: RateUnit::Bytes,
            ..UnitFormat::default()
        };
        let binary = UnitFormat {
            base: UnitBase::Binary,
            ..decimal
        };
        assert_eq!(decimal.bytes(1_500_000), "1.5 MB");
        assert_eq!(binary.bytes(1_572_864), "1.5 MiB");
        assert_eq!(decimal.rate(2_000.0), "2.0 kB/s");
        assert_eq!(decimal.bytes(0), "0 B");
        assert_eq!(decimal.memory(16 << 30), "16.0 GiB");
    }

    #[test]
    fn temperatures_use_the_selected_scale() {
        let fahrenheit = UnitFormat {
            temperature: TemperatureUnit::Fahrenheit,
            ..UnitFormat::default()
        };
        assert_eq!(UnitFormat::default().temperature(61.4), "61 °C");
        assert_eq!(fahrenheit.temperature(100.0), "212 °F");
    }

    #[test]
    fn rounding_never_prints_a_full_step() {
        assert_eq!(UnitFormat::default().bytes(999_999), "1.0 MB");
        assert_eq!(UnitFormat::default().bytes(999), "999 B");
    }
}
