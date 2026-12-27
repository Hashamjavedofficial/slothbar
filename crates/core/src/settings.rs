//! User settings.
//!
//! Every field has a default, so a file from an older version still loads. Secrets never belong
//! here: they go in the operating system's credential store.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::layout::Layout;
use crate::sampling::SamplingPolicy;
use crate::source::SourceId;
use crate::units::UnitFormat;

/// The settings format written by this version.
pub const SETTINGS_VERSION: u32 = 1;

/// Everything the user can change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Format version, for migrations.
    pub version: u32,
    /// Color theme.
    pub theme: ThemeChoice,
    /// Units for bytes and rates.
    pub units: UnitFormat,
    /// Sampling intervals.
    pub sampling: SamplingPolicy,
    /// Which network interfaces make up the headline rate.
    pub network: InterfaceSelection,
    /// Internet quality checks.
    pub quality: QualitySettings,
    /// The taskbar strip.
    pub layout: Layout,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: ThemeChoice::default(),
            units: UnitFormat::default(),
            sampling: SamplingPolicy::default(),
            network: InterfaceSelection::default(),
            quality: QualitySettings::default(),
            layout: Layout::default(),
        }
    }
}

/// Color theme.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    /// Follow the operating system.
    #[default]
    System,
    /// Light.
    Light,
    /// Dark.
    Dark,
    /// High contrast.
    HighContrast,
}

/// Which network interfaces make up the headline rate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "mode", content = "ids")]
pub enum InterfaceSelection {
    /// Connected physical interfaces, or the best alternative if there are none.
    #[default]
    Automatic,
    /// Physical interfaces only.
    Physical,
    /// Exactly these interfaces.
    Only(Vec<SourceId>),
    /// Automatic selection without these interfaces.
    Except(Vec<SourceId>),
}

/// Internet quality checks. They contact other computers, so they are off until the user turns
/// them on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct QualitySettings {
    /// Whether to send probes at all.
    pub enabled: bool,
    /// Whom to probe, as text that [`ProbeTarget`] parses. Use at least two independent targets,
    /// because one that fails alone does not prove an outage.
    pub targets: Vec<String>,
    /// The name to look up when measuring name servers.
    pub dns_name: String,
}

impl QualitySettings {
    /// The most targets that are probed. Further ones are ignored.
    pub const MAX_TARGETS: usize = 5;
}

impl Default for QualitySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            targets: ["1.1.1.1", "8.8.8.8", "9.9.9.9"].map(str::to_owned).into(),
            dns_name: "example.com".to_owned(),
        }
    }
}

/// A computer to probe, written as `host` for a ping or `host:port` for a TCP connection.
///
/// An IPv6 address with a port needs brackets, as in `[2001:db8::1]:443`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ProbeTarget {
    /// Host name or address.
    pub host: String,
    /// TCP port, or `None` for a ping.
    pub port: Option<u16>,
}

impl FromStr for ProbeTarget {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        let (host, port) = if text.parse::<std::net::Ipv6Addr>().is_ok() {
            (text, None)
        } else if let Some(rest) = text.strip_prefix('[') {
            let (host, port) = rest.split_once(']').ok_or("The bracket is not closed")?;
            if host.parse::<std::net::Ipv6Addr>().is_err() {
                return Err("Brackets need an IPv6 address");
            }
            match port {
                "" => (host, None),
                port => (host, Some(port.strip_prefix(':').ok_or("Expected a port")?)),
            }
        } else {
            match text.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (text, None),
            }
        };
        let valid = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_');
        if host.parse::<std::net::Ipv6Addr>().is_err()
            && (host.is_empty() || host.len() > 253 || !host.bytes().all(valid))
        {
            return Err("Enter a host name or an address, without a protocol or path");
        }
        let port = match port.map(str::parse::<u16>) {
            None => None,
            Some(Ok(port)) if port > 0 => Some(port),
            Some(_) => return Err("The port must be a number from 1 to 65535"),
        };
        Ok(Self {
            host: host.to_owned(),
            port,
        })
    }
}

impl fmt::Display for ProbeTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.port {
            None => formatter.write_str(&self.host),
            Some(port) if self.host.contains(':') => write!(formatter, "[{}]:{port}", self.host),
            Some(port) => write!(formatter, "{}:{port}", self.host),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probes_are_off_by_default() {
        assert!(!Settings::default().quality.enabled);
    }

    #[test]
    fn probe_targets_parse_and_print() {
        for (text, host, port) in [
            ("1.1.1.1", "1.1.1.1", None),
            ("example.com:443", "example.com", Some(443)),
            ("2001:db8::1", "2001:db8::1", None),
            ("[2001:db8::1]:53", "2001:db8::1", Some(53)),
        ] {
            let target: ProbeTarget = text.parse().expect(text);
            assert_eq!((target.host.as_str(), target.port), (host, port));
            assert_eq!(target.to_string(), text);
        }
        for bad in [
            "",
            "https://a.example/",
            "a.example:0",
            "a:b:c",
            "[::1",
            "a b",
            "host:70000",
        ] {
            assert!(bad.parse::<ProbeTarget>().is_err(), "{bad}");
        }
    }

    #[test]
    fn settings_survive_a_round_trip_and_missing_fields() {
        let settings = Settings {
            network: InterfaceSelection::Only(vec![SourceId::new("net:1")]),
            ..Settings::default()
        };
        let text = toml::to_string(&settings).expect("serializes");
        assert_eq!(toml::from_str::<Settings>(&text).expect("parses"), settings);
        assert_eq!(
            toml::from_str::<Settings>("").expect("parses"),
            Settings::default()
        );
    }
}
