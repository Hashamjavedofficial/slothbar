//! Readings that carry an explicit reason when no value exists.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

/// Why a measurement has no current value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableKind {
    /// Collection has started but needs another sample, as rates do.
    Pending,
    /// Collection is off because nothing needs it or the user disabled it.
    Disabled,
    /// This hardware, driver or operating system does not provide the measurement.
    Unsupported,
    /// The operating system refused access.
    PermissionDenied,
    /// The device was present and is now gone.
    Disconnected,
    /// The last value is too old to present as current.
    Stale,
    /// The collector failed.
    Error,
}

/// A missing measurement with an optional explanation and recovery action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unavailable {
    /// The category, which decides how the interface presents the gap.
    pub kind: UnavailableKind,
    /// What happened, in words a user can read. Must not contain personal data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Cow<'static, str>>,
    /// What the user can do about it, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<Cow<'static, str>>,
}

impl Unavailable {
    /// Creates a reason with no further explanation.
    #[must_use]
    pub const fn new(kind: UnavailableKind) -> Self {
        Self {
            kind,
            detail: None,
            recovery: None,
        }
    }

    /// Adds an explanation.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<Cow<'static, str>>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Adds a recovery action.
    #[must_use]
    pub fn with_recovery(mut self, recovery: impl Into<Cow<'static, str>>) -> Self {
        self.recovery = Some(recovery.into());
        self
    }
}

/// A value, or the reason there is none. A valid zero is always `Available`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reading<T> {
    /// A measured value.
    Available(T),
    /// No value, with the reason.
    Unavailable(Unavailable),
}

impl<T> Reading<T> {
    /// A rate or percentage that still needs a second sample.
    #[must_use]
    pub const fn pending() -> Self {
        Self::Unavailable(Unavailable::new(UnavailableKind::Pending))
    }

    /// A measurement this system cannot provide.
    #[must_use]
    pub const fn unsupported() -> Self {
        Self::Unavailable(Unavailable::new(UnavailableKind::Unsupported))
    }

    /// The value, if there is one.
    pub const fn value(&self) -> Option<&T> {
        match self {
            Self::Available(value) => Some(value),
            Self::Unavailable(_) => None,
        }
    }

    /// The reason there is no value, if there is none.
    pub const fn reason(&self) -> Option<&Unavailable> {
        match self {
            Self::Available(_) => None,
            Self::Unavailable(reason) => Some(reason),
        }
    }

    /// Transforms the value and keeps the reason.
    pub fn map<U>(self, transform: impl FnOnce(T) -> U) -> Reading<U> {
        match self {
            Self::Available(value) => Reading::Available(transform(value)),
            Self::Unavailable(reason) => Reading::Unavailable(reason),
        }
    }

    /// Converts an optional value, treating `None` as unsupported.
    pub fn from_option(value: Option<T>) -> Self {
        value.map_or_else(Self::unsupported, Self::Available)
    }
}

impl<T> Default for Reading<T> {
    fn default() -> Self {
        Self::pending()
    }
}

impl<T> From<Unavailable> for Reading<T> {
    fn from(reason: Unavailable) -> Self {
        Self::Unavailable(reason)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_is_distinct_from_missing_in_json() {
        let zero = serde_json::to_string(&Reading::Available(0_u8)).expect("serializes");
        let missing = serde_json::to_string(&Reading::<u8>::unsupported()).expect("serializes");
        assert_eq!(zero, r#"{"available":0}"#);
        assert_eq!(missing, r#"{"unavailable":{"kind":"unsupported"}}"#);
    }
}
