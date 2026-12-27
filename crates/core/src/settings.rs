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
    /// Color theme.
    pub theme: ThemeChoice,
    /// Units for bytes and rates.
    pub units: UnitFormat,
    /// Sampling intervals.
    pub sampling: SamplingPolicy,
    /// Which network interfaces make up the headline rate.
    pub network: InterfaceSelection,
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

#[cfg(test)]
mod tests {
    use super::*;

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
