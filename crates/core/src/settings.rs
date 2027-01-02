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
use crate::shortcut::Shortcuts;
use crate::source::SourceId;
use crate::speed::InternetPlan;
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
    /// Whether to show the name of the Wi-Fi network. Off by default, because it can reveal where
    /// the computer is.
    pub wifi_name: bool,
    /// Internet quality checks.
    pub quality: QualitySettings,
    /// Speed tests.
    pub speed_test: SpeedTestSettings,
    /// The speeds that the user pays for.
    pub internet_plan: InternetPlan,
    /// Lookup of the public address.
    pub public_address: PublicAddressSettings,
    /// The taskbar strip.
    pub layout: Layout,
    /// Keyboard shortcuts that work everywhere. There are none until the user chooses some.
    pub shortcuts: Shortcuts,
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
        self.speed_test.normalize();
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
    /// describe this computer and mean nothing on another one. So are the servers for speed tests
    /// and the public address, which every user has to choose. There are no secrets to remove:
    /// they are never settings.
    #[must_use]
    pub fn portable(&self) -> Self {
        let mut copy = Self {
            onboarded: false,
            network: match self.network {
                InterfaceSelection::Physical => InterfaceSelection::Physical,
                _ => InterfaceSelection::Automatic,
            },
            wifi_name: false,
            speed_test: SpeedTestSettings::default(),
            public_address: PublicAddressSettings::default(),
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
            wifi_name: current.wifi_name,
            speed_test: current.speed_test,
            public_address: current.public_address,
            // A file must not change what the user's fingers know, but it can move shortcuts to a
            // new computer.
            shortcuts: if current.shortcuts.is_empty() {
                imported.shortcuts
            } else {
                current.shortcuts
            },
            privacy_mode: current.privacy_mode || imported.privacy_mode,
            application_history: current.application_history && imported.application_history,
            quality: QualitySettings {
                enabled: current.quality.enabled && imported.quality.enabled,
                ..current.quality
            },
            usage: UsageSettings {
                retention: current.usage.retention,
                reports: current.usage.reports,
                record_metrics: current.usage.record_metrics,
                record_disk_use: current.usage.record_disk_use && imported.usage.record_disk_use,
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
            wifi_name: false,
            quality: QualitySettings::default(),
            speed_test: SpeedTestSettings::default(),
            internet_plan: InternetPlan::default(),
            public_address: PublicAddressSettings::default(),
            layout: Layout::default(),
            shortcuts: Shortcuts::default(),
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

/// Speed tests. No test runs until the user chooses a server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedTestSettings {
    /// Who takes part in the test. Explain [`SpeedTestServer::MLab`] before the user chooses it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<SpeedTestServer>,
    /// Automatic tests per day, at random times. Zero means that only the user starts tests.
    pub per_day: u8,
    /// The most data one test may transfer, in both directions together, in megabytes.
    pub limit_megabytes: u32,
}

impl SpeedTestSettings {
    /// The most automatic tests per day, which is what Measurement Lab asks of applications.
    pub const MAX_PER_DAY: u8 = 4;
    /// The smallest and the largest data limit in megabytes.
    pub const LIMIT_RANGE: std::ops::RangeInclusive<u32> = 10..=10_000;

    /// Brings values from a file into their allowed ranges.
    pub fn normalize(&mut self) {
        self.per_day = self.per_day.min(Self::MAX_PER_DAY);
        self.limit_megabytes = self
            .limit_megabytes
            .clamp(*Self::LIMIT_RANGE.start(), *Self::LIMIT_RANGE.end());
    }

    /// The most data that automatic tests may transfer in 30 days, in megabytes.
    #[must_use]
    pub fn most_monthly_megabytes(&self) -> u64 {
        u64::from(self.per_day) * 30 * u64::from(self.limit_megabytes)
    }
}

impl Default for SpeedTestSettings {
    fn default() -> Self {
        Self {
            server: None,
            per_day: 0,
            limit_megabytes: 500,
        }
    }
}

/// The other end of a speed test.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedTestServer {
    /// The nearest server of Measurement Lab, a public research project. It is free, and it
    /// publishes every result with the public address of the user. The user must agree to that.
    #[serde(rename = "mlab")]
    MLab,
    /// The address of a LibreSpeed server, such as `https://speed.example.com/`.
    LibreSpeed(String),
}

/// Lookup of the public address. It contacts a service, so it is off until the user turns it on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicAddressSettings {
    /// Whether to ask at all.
    pub enabled: bool,
    /// The service that answers with the IPv4 address as plain text.
    pub v4_url: String,
    /// The service that answers with the IPv6 address as plain text. Empty to skip IPv6.
    pub v6_url: String,
}

impl Default for PublicAddressSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            v4_url: "https://api.ipify.org".to_owned(),
            v6_url: "https://api6.ipify.org".to_owned(),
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
    use crate::shortcut::ShortcutAction;

    #[test]
    fn nothing_is_contacted_by_default() {
        let settings = Settings::default();
        assert!(!settings.quality.enabled);
        assert!(!settings.public_address.enabled);
        assert_eq!(settings.speed_test.server, None);
        assert_eq!(settings.speed_test.per_day, 0);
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
            speed_test: SpeedTestSettings {
                server: Some(SpeedTestServer::LibreSpeed("https://a.example/".to_owned())),
                ..SpeedTestSettings::default()
            },
            internet_plan: InternetPlan {
                download: Some(100_000_000),
                upload: None,
            },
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
    fn an_import_keeps_the_shortcuts_that_the_user_has() {
        let with = |text: &str| {
            let mut settings = Settings::default();
            let shortcut = text.parse().expect("valid");
            settings
                .shortcuts
                .set(ShortcutAction::OpenWindow, Some(shortcut));
            settings
        };
        let (mut mine, theirs) = (with("Ctrl+Alt+S"), with("Ctrl+Alt+T"));
        mine.import(theirs.portable());
        assert_eq!(mine.shortcuts, with("Ctrl+Alt+S").shortcuts);
        let mut new = Settings::default();
        new.import(theirs.portable());
        assert_eq!(new.shortcuts, theirs.shortcuts);
    }

    #[test]
    fn an_unknown_shortcut_costs_nothing_else() {
        let text = "onboarded = true\n[shortcuts]\nfocus_strip = \"Ctrl+Alt+S\"\n\
            open_cpu = \"Ctrl+Alt+S\"\nopen_gpu = \"Ctrl\"\nopen_moon = \"Ctrl+Alt+M\"\n";
        let settings: Settings = toml::from_str(text).expect("parses");
        assert!(settings.onboarded);
        let known: Vec<_> = settings.shortcuts.iter().collect();
        let shortcut = "Ctrl+Alt+S".parse().expect("valid");
        assert_eq!(known, [(ShortcutAction::FocusStrip, shortcut)]);
        let text = toml::to_string_pretty(&settings).expect("serializes");
        assert_eq!(toml::from_str::<Settings>(&text).expect("parses"), settings);
    }

    #[test]
    fn speed_test_settings_from_a_file_stay_in_range() {
        let mut settings: Settings =
            toml::from_str("[speed_test]\nserver = \"mlab\"\nper_day = 200\nlimit_megabytes = 0\n")
                .expect("parses");
        settings.normalize();
        assert_eq!(settings.speed_test.server, Some(SpeedTestServer::MLab));
        assert_eq!(settings.speed_test.per_day, 4);
        assert_eq!(settings.speed_test.limit_megabytes, 10);
        assert_eq!(settings.speed_test.most_monthly_megabytes(), 1200);
    }

    #[test]
    fn normalizing_removes_targets_that_cannot_be_probed() {
        let mut settings = Settings::default();
        settings.quality.targets = vec!["[broken".to_owned(), "example.com".to_owned()];
        settings.normalize();
        assert_eq!(settings.quality.targets, ["example.com"]);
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
        let server = SpeedTestServer::LibreSpeed("https://secret.example/".to_owned());
        mine.speed_test.server = Some(server.clone());
        mine.profiles.push(mine.to_profile("Work"));
        let exported = toml::to_string(&mine.portable()).expect("serializes");
        assert!(!exported.contains("secret") && !exported.contains("serial"));

        let mut theirs = Settings {
            theme: ThemeChoice::Dark,
            application_history: true,
            ..Settings::default()
        };
        theirs.quality.enabled = true;
        theirs.public_address.enabled = true;
        theirs.wifi_name = true;
        theirs.speed_test.server = Some(SpeedTestServer::MLab);
        theirs.speed_test.per_day = 4;
        theirs.usage.reports.enabled = true;
        theirs.usage.record_disk_use = true;
        theirs.usage.retention.minute_days = 2;
        theirs.usage.plans = vec![DataPlan::new("home", "At home")];
        theirs.quality.targets = vec!["example.net".to_owned()];
        theirs.quality.dns_name = "example.net".to_owned();
        let network = mine.network.clone();
        mine.import(theirs);
        assert_eq!(mine.theme, ThemeChoice::Dark);
        assert_eq!(mine.network, network);
        // Otherwise a file could decide who is contacted while the checks are on.
        assert_eq!(mine.quality, QualitySettings::default());
        assert!(mine.privacy_mode && mine.onboarded);
        assert!(!mine.application_history && !mine.quality.enabled);
        assert!(!mine.usage.record_disk_use);
        assert!(!mine.public_address.enabled && !mine.wifi_name);
        assert_eq!(mine.speed_test.server, Some(server));
        assert_eq!(mine.speed_test.per_day, 0);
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
