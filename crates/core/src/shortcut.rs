//! Keyboard shortcuts that work while another program is in front.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::layout::Metric;

/// Keys that are held down together with another one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Modifiers {
    /// Ctrl, or Control on macOS.
    pub control: bool,
    /// Alt, or Option on macOS.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// The Windows key, Command on macOS, or Super on Linux.
    pub system: bool,
}

/// Finds one of the keys in [`Modifiers`].
type Held = fn(&mut Modifiers) -> &mut bool;

impl Modifiers {
    /// Every key with its name, in the usual order.
    const NAMES: [(&'static str, Held); 4] = [
        ("Ctrl", |held| &mut held.control),
        ("Alt", |held| &mut held.alt),
        ("Shift", |held| &mut held.shift),
        (Self::SYSTEM, |held| &mut held.system),
    ];
    const SYSTEM: &'static str = if cfg!(target_os = "windows") {
        "Win"
    } else if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Super"
    };

    const fn count(self) -> u8 {
        self.control as u8 + self.alt as u8 + self.shift as u8 + self.system as u8
    }

    fn find(name: &str) -> Option<Held> {
        let name = match name.to_ascii_lowercase().as_str() {
            // A settings file can come from another system.
            "control" => "Ctrl",
            "option" => "Alt",
            "win" | "cmd" | "command" | "super" => Self::SYSTEM,
            _ => name,
        };
        Self::NAMES
            .into_iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, held)| held)
    }
}

/// The key that completes a shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// A letter from A to Z, in upper case, or a digit.
    Character(char),
    /// A function key, from 1 to 24.
    Function(u8),
}

impl fmt::Display for Key {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Character(character) => write!(formatter, "{character}"),
            Self::Function(number) => write!(formatter, "F{number}"),
        }
    }
}

impl FromStr for Key {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut characters = text.chars();
        if let (Some(only), None) = (characters.next(), characters.next())
            && only.is_ascii_alphanumeric()
        {
            return Ok(Self::Character(only.to_ascii_uppercase()));
        }
        text.strip_prefix(['F', 'f'])
            .and_then(|number| number.parse().ok())
            .filter(|number| (1..=24).contains(number))
            .map(Self::Function)
            .ok_or("Use a letter, a digit or a function key")
    }
}

/// A combination of keys, such as Ctrl+Alt+S.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Shortcut {
    modifiers: Modifiers,
    key: Key,
}

impl Shortcut {
    /// A shortcut that takes nothing from other programs that they usually need.
    ///
    /// # Errors
    ///
    /// Returns what is wrong, in words for the user. A system-wide Ctrl+S or a plain letter would
    /// stop working everywhere else.
    pub const fn new(modifiers: Modifiers, key: Key) -> Result<Self, &'static str> {
        match key {
            Key::Character(character) => {
                if !character.is_ascii_uppercase() && !character.is_ascii_digit() {
                    return Err("Use a letter, a digit or a function key");
                }
                if modifiers.count() < 2 {
                    return Err("Hold at least two of Ctrl, Alt and Shift with it");
                }
            }
            Key::Function(number) => {
                if number == 0 || number > 24 {
                    return Err("Use a letter, a digit or a function key");
                }
                if modifiers.count() == 0 {
                    return Err("Hold at least Ctrl, Alt or Shift with it");
                }
                if number == 4 && modifiers.alt && modifiers.count() == 1 {
                    return Err("Alt+F4 closes windows");
                }
            }
        }
        Ok(Self { modifiers, key })
    }

    /// The keys to hold down.
    #[must_use]
    pub const fn modifiers(self) -> Modifiers {
        self.modifiers
    }

    /// The key that completes it.
    #[must_use]
    pub const fn key(self) -> Key {
        self.key
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut modifiers = self.modifiers;
        for (name, held) in Modifiers::NAMES {
            if *held(&mut modifiers) {
                write!(formatter, "{name}+")?;
            }
        }
        write!(formatter, "{}", self.key)
    }
}

impl FromStr for Shortcut {
    type Err = &'static str;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut modifiers = Modifiers::default();
        let (held, key) = text.rsplit_once('+').unwrap_or(("", text));
        for name in held.split('+').filter(|name| !name.is_empty()) {
            let find = Modifiers::find(name.trim()).ok_or("Unknown key before the last one")?;
            *find(&mut modifiers) = true;
        }
        Self::new(modifiers, key.trim().parse()?)
    }
}

/// What a shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ShortcutAction {
    /// Moves the keyboard to the first metric on the taskbar.
    FocusStrip,
    /// Opens the window.
    OpenWindow,
    /// Opens the overlay of a metric.
    OpenMetric(Metric),
}

impl ShortcutAction {
    /// Every action, in the order in which settings show them.
    pub fn all() -> impl Iterator<Item = Self> {
        [Self::FocusStrip, Self::OpenWindow]
            .into_iter()
            .chain(Metric::ALL.map(Self::OpenMetric))
    }

    /// The name in the settings file.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::FocusStrip => "focus_strip",
            Self::OpenWindow => "open_window",
            Self::OpenMetric(metric) => match metric {
                Metric::Cpu => "open_cpu",
                Metric::Gpu => "open_gpu",
                Metric::Memory => "open_memory",
                Metric::Download => "open_download",
                Metric::Upload => "open_upload",
                Metric::Disk => "open_disk",
                Metric::Temperature => "open_temperature",
                Metric::Battery => "open_battery",
                Metric::Latency => "open_latency",
                Metric::Quota => "open_quota",
                Metric::Clock => "open_clock",
            },
        }
    }
}

/// The shortcut of every action that has one. No two actions share a shortcut.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shortcuts(BTreeMap<ShortcutAction, Shortcut>);

impl Shortcuts {
    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The shortcut of an action.
    #[must_use]
    pub fn get(&self, action: ShortcutAction) -> Option<Shortcut> {
        self.0.get(&action).copied()
    }

    /// The action that a shortcut belongs to.
    #[must_use]
    pub fn action(&self, shortcut: Shortcut) -> Option<ShortcutAction> {
        self.iter()
            .find(|(_, known)| *known == shortcut)
            .map(|(action, _)| action)
    }

    /// Gives an action a shortcut or takes it away. A shortcut that belonged to another action
    /// moves to this one.
    pub fn set(&mut self, action: ShortcutAction, shortcut: Option<Shortcut>) {
        self.0
            .retain(|known, taken| *known != action && Some(*taken) != shortcut);
        if let Some(shortcut) = shortcut {
            self.0.insert(action, shortcut);
        }
    }

    /// Every action with its shortcut.
    pub fn iter(&self) -> impl Iterator<Item = (ShortcutAction, Shortcut)> + '_ {
        self.0.iter().map(|(action, shortcut)| (*action, *shortcut))
    }
}

impl Serialize for Shortcuts {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(
            self.iter()
                .map(|(action, shortcut)| (action.id(), shortcut.to_string())),
        )
    }
}

impl<'de> Deserialize<'de> for Shortcuts {
    /// Leaves out what this version does not know, because one line must not cost the user all
    /// other settings.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let written = BTreeMap::<String, String>::deserialize(deserializer)?;
        let mut shortcuts = Self::default();
        for action in ShortcutAction::all() {
            let shortcut = written.get(action.id()).and_then(|text| text.parse().ok());
            if let Some(shortcut) = shortcut
                && shortcuts.action(shortcut).is_none()
            {
                shortcuts.set(action, Some(shortcut));
            }
        }
        Ok(shortcuts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shortcut(text: &str) -> Shortcut {
        text.parse().expect("a valid shortcut")
    }

    #[test]
    fn text_goes_both_ways() {
        for text in ["Ctrl+Alt+S", "Ctrl+Alt+Shift+0", "Shift+F5", "Alt+F24"] {
            assert_eq!(shortcut(text).to_string(), text);
        }
        assert_eq!(shortcut("alt + control + s").to_string(), "Ctrl+Alt+S");
        assert_eq!(shortcut("Win+Alt+S"), shortcut("cmd+option+s"));
    }

    #[test]
    fn keys_that_other_programs_need_are_refused() {
        for text in [
            "S",
            "Ctrl+S",
            "Shift+A",
            "F5",
            "Alt+F4",
            "Ctrl+Alt+F25",
            "Ctrl+Alt+F0",
            "Ctrl+Alt+",
            "Ctrl+Alt",
            "Ctrl+Alt+Ä",
            "Ctrl+Hyper+S",
            "",
        ] {
            assert!(text.parse::<Shortcut>().is_err(), "{text}");
        }
        let held = Modifiers {
            control: true,
            alt: true,
            ..Modifiers::default()
        };
        assert!(Shortcut::new(held, Key::Character('s')).is_err());
    }

    #[test]
    fn a_shortcut_belongs_to_one_action() {
        let mut shortcuts = Shortcuts::default();
        let cpu = ShortcutAction::OpenMetric(Metric::Cpu);
        shortcuts.set(ShortcutAction::FocusStrip, Some(shortcut("Ctrl+Alt+S")));
        shortcuts.set(cpu, Some(shortcut("Ctrl+Alt+S")));
        assert_eq!(shortcuts.get(ShortcutAction::FocusStrip), None);
        assert_eq!(shortcuts.action(shortcut("Ctrl+Alt+S")), Some(cpu));
        shortcuts.set(cpu, None);
        assert!(shortcuts.is_empty());
    }

    #[test]
    fn every_action_has_its_own_name() {
        let mut names: Vec<_> = ShortcutAction::all().map(ShortcutAction::id).collect();
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
    }
}
