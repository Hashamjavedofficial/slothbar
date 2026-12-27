//! User settings.
//!
//! Every field has a default, so a file from an older version still loads. Secrets never belong
//! here: they go in the operating system's credential store.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::layout::Layout;
use crate::overlay::OverlaySettings;
use crate::sampling::SamplingPolicy;
use crate::source::SourceId;
use crate::units::UnitFormat;
use crate::usage::{DataPlan, PlanScope, UsageSettings};

/// The settings format written by this version.
pub const SETTINGS_VERSION: u32 = 1;

/// Everything the user can change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Format version, for migrations.
    pub version: u32,
    /// Whether first launch was completed.
    pub onboarded: bool,
    /// Color theme.
    pub theme: ThemeChoice,
    /// Height of rows and controls.
    pub density: DensityChoice,
    /// Whether to turn off transitions.
    pub reduced_motion: bool,
    /// Whether to hide addresses and other identifying connection details in every view.
    pub privacy_mode: bool,
    /// Whether to keep measuring applications while no view needs them and to save the busiest
    /// ones, so that an earlier moment can be explained. Off by default, because it costs
    /// processor time and is a record of what the user ran.
    pub application_history: bool,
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
    /// How each overlay was left.
    pub overlays: OverlaySettings,
    /// Usage history, data plans and reports.
    pub usage: UsageSettings,
    /// Saved profiles, by unique name.
    pub profiles: Vec<Profile>,
}

impl Settings {
    /// Brings settings from a file or an import into their allowed ranges.
    pub fn normalize(&mut self) {
        self.units.precision = self.units.precision.min(3);
        self.layout.normalize();
        self.overlays.normalize();
        self.quality
            .targets
            .retain(|target| target.parse::<ProbeTarget>().is_ok());
        self.quality.targets.truncate(QualitySettings::MAX_TARGETS);
        let mut names: Vec<String> = Vec::new();
        self.profiles.retain_mut(|profile| {
            profile.name = profile.name.trim().to_owned();
            profile.units.precision = profile.units.precision.min(3);
            profile.layout.normalize();
            let keep = !profile.name.is_empty() && !names.contains(&profile.name);
            names.push(profile.name.clone());
            keep
        });
    }

    /// A copy to share or move to another computer.
    ///
    /// Identities of adapters and displays and the folder for reports are left out, because they
    /// describe this computer and mean nothing on another one. There are no secrets to remove: they are never settings.
    #[must_use]
    pub fn portable(&self) -> Self {
        let mut copy = Self {
            onboarded: false,
            network: match self.network {
                InterfaceSelection::Physical => InterfaceSelection::Physical,
                _ => InterfaceSelection::Automatic,
            },
            ..self.clone()
        };
        copy.usage.reports.folder = None;
        for plan in &mut copy.usage.plans {
            plan.scope = PlanScope::Automatic;
        }
        copy.layout.forget_displays();
        for profile in &mut copy.profiles {
            profile.layout.forget_displays();
        }
        copy
    }

    /// Replaces these settings with `imported` ones, except for what [`Settings::portable`] leaves
    /// out and the choices that record more about the user, contact other computers, write reports
    /// or decide how long history is kept. Importing a file must never turn those on or delete
    /// history.
    pub fn import(&mut self, imported: Self) {
        let current = std::mem::take(self);
        *self = Self {
            version: SETTINGS_VERSION,
            onboarded: current.onboarded,
            network: current.network,
            privacy_mode: current.privacy_mode || imported.privacy_mode,
            application_history: current.application_history && imported.application_history,
            quality: QualitySettings {
                enabled: current.quality.enabled && imported.quality.enabled,
                ..imported.quality
            },
            usage: UsageSettings {
                retention: current.usage.retention,
                reports: current.usage.reports,
                record_metrics: current.usage.record_metrics,
                ..imported.usage
            },
            ..imported
        };
        for plan in &mut self.usage.plans {
            let same = |known: &&DataPlan| known.id == plan.id;
            let known = current.usage.plans.iter().find(same);
            plan.scope = known.map_or(PlanScope::Automatic, |known| known.scope.clone());
        }
        self.layout.secondary_monitor = current.layout.secondary_monitor;
        self.layout.floating.position = current.layout.floating.position;
        self.normalize();
    }

    /// Everything a profile covers, as it is now.
    #[must_use]
    pub fn to_profile(&self, name: impl Into<String>) -> Profile {
        Profile {
            name: name.into(),
            theme: self.theme,
            density: self.density,
            units: self.units,
            sampling: self.sampling.clone(),
            layout: self.layout.clone(),
        }
    }

    /// Switches to a profile. Settings that a profile does not cover stay as they are.
    pub fn apply_profile(&mut self, profile: &Profile) {
        self.theme = profile.theme;
        self.density = profile.density;
        self.units = profile.units;
        self.sampling = profile.sampling.clone();
        self.layout = profile.layout.clone();
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            onboarded: false,
            theme: ThemeChoice::default(),
            density: DensityChoice::default(),
            reduced_motion: false,
            privacy_mode: false,
            application_history: false,
            units: UnitFormat::default(),
            sampling: SamplingPolicy::default(),
            network: InterfaceSelection::default(),
            quality: QualitySettings::default(),
            layout: Layout::default(),
            overlays: OverlaySettings::default(),
            usage: UsageSettings::default(),
            profiles: Vec::new(),
        }
    }
}

/// A named set of appearance, sampling and layout choices.
///
/// Privacy, history and adapter choices are left out, so that switching profiles never changes
/// what is recorded or measured as the network total.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// The name shown to the user.
    pub name: String,
    /// Color theme.
    pub theme: ThemeChoice,
    /// Height of rows and controls.
    pub density: DensityChoice,
    /// Units.
    pub units: UnitFormat,
    /// Sampling intervals.
    pub sampling: SamplingPolicy,
    /// The taskbar strip and floating widget.
    pub layout: Layout,
}

/// Height of rows and controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DensityChoice {
    /// More rows on screen.
    #[default]
    Compact,
    /// Larger targets.
    Comfortable,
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
    use crate::layout::{Metric, MetricItem, Placement, Rgb};
    use crate::sampling::SamplingMode;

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

    #[test]
    fn a_profile_survives_a_round_trip_and_changes_only_what_it_covers() {
        let mut settings = Settings {
            privacy_mode: true,
            theme: ThemeChoice::Dark,
            ..Settings::default()
        };
        settings.sampling.mode = SamplingMode::RealTime;
        settings.layout.items = vec![MetricItem {
            color: Some(Rgb([1, 2, 3])),
            decimals: Some(2),
            ..MetricItem::new(Metric::Gpu, Placement::Floating)
        }];
        let profile = settings.to_profile("Work");
        settings.profiles.push(profile.clone());
        let text = toml::to_string_pretty(&settings).expect("serializes");
        assert_eq!(toml::from_str::<Settings>(&text).expect("parses"), settings);

        let mut other = Settings {
            application_history: true,
            ..Settings::default()
        };
        other.apply_profile(&profile);
        assert_eq!(other.layout, settings.layout);
        assert_eq!(other.sampling, settings.sampling);
        assert!(other.application_history && !other.privacy_mode);
    }

    #[test]
    fn normalizing_removes_unusable_profiles() {
        let profile = |name| Settings::default().to_profile(name);
        let mut settings = Settings {
            profiles: vec![profile(" Work "), profile("Work"), profile("  ")],
            ..Settings::default()
        };
        settings.normalize();
        assert_eq!(settings.profiles.len(), 1);
        assert_eq!(settings.profiles[0].name, "Work");
    }

    #[test]
    fn an_exported_file_names_no_devices_and_an_import_never_weakens_privacy() {
        let mut mine = Settings {
            network: InterfaceSelection::Only(vec![SourceId::new("net:secret")]),
            privacy_mode: true,
            onboarded: true,
            ..Settings::default()
        };
        mine.layout.secondary_monitor = Some("display-serial".to_owned());
        mine.usage.reports.folder = Some("/secret/reports".into());
        mine.usage.retention.minute_days = 90;
        let mut plan = DataPlan::new("home", "Home");
        plan.scope = PlanScope::Only(vec![SourceId::new("net:secret")]);
        mine.usage.plans.push(plan.clone());
        mine.profiles.push(mine.to_profile("Work"));
        let exported = toml::to_string(&mine.portable()).expect("serializes");
        assert!(!exported.contains("secret") && !exported.contains("serial"));

        let mut theirs = Settings {
            theme: ThemeChoice::Dark,
            application_history: true,
            ..Settings::default()
        };
        theirs.quality.enabled = true;
        theirs.usage.reports.enabled = true;
        theirs.usage.retention.minute_days = 2;
        theirs.usage.plans = vec![DataPlan::new("home", "At home")];
        theirs.quality.targets = vec!["[broken".to_owned(), "example.com".to_owned()];
        let network = mine.network.clone();
        mine.import(theirs);
        assert_eq!(mine.theme, ThemeChoice::Dark);
        assert_eq!(mine.network, network);
        assert_eq!(mine.quality.targets, ["example.com"]);
        assert!(mine.privacy_mode && mine.onboarded);
        assert!(!mine.application_history && !mine.quality.enabled);
        assert!(!mine.usage.reports.enabled && mine.usage.reports.folder.is_some());
        assert_eq!(mine.usage.retention.minute_days, 90);
        assert_eq!(mine.usage.plans[0].name, "At home");
        assert_eq!(mine.usage.plans[0].scope, plan.scope);
        assert_eq!(
            mine.layout.secondary_monitor.as_deref(),
            Some("display-serial")
        );
    }
}
