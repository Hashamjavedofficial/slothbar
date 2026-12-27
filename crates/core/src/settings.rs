//! User settings.
//!
//! Every field has a default, so a file from an older version still loads. Secrets never belong
//! here: they go in the operating system's credential store.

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
    /// Whether to keep measuring applications while no view needs them, so that an earlier moment
    /// can be explained. Off by default, because it costs processor time and is a record of what
    /// the user ran.
    pub application_history: bool,
    /// Units for bytes and rates.
    pub units: UnitFormat,
    /// Sampling intervals.
    pub sampling: SamplingPolicy,
    /// Which network interfaces make up the headline rate.
    pub network: InterfaceSelection,
    /// The taskbar strip.
    pub layout: Layout,
    /// Saved profiles, by unique name.
    pub profiles: Vec<Profile>,
}

impl Settings {
    /// Brings settings from a file or an import into their allowed ranges.
    pub fn normalize(&mut self) {
        self.units.precision = self.units.precision.min(3);
        self.layout.normalize();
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
            layout: Layout::default(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Metric, MetricItem, Placement, Rgb};
    use crate::sampling::SamplingMode;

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
}
