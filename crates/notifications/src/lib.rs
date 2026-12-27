//! Alert identity, deduplication and delivery contracts.
//!
//! Rules decide that something happened and build an [`Alert`]. The [`Dispatcher`] makes sure
//! each alert is delivered once, including after a restart when its [`Ledger`] is durable.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use slothbar_core::SourceId;

/// Identifies one alert occurrence. Two alerts with equal keys are the same alert.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AlertKey {
    /// The rule, such as `quota.combined`.
    pub rule: String,
    /// What it is about, if it is about one source.
    pub source: Option<SourceId>,
    /// Start of the period it belongs to, in UTC milliseconds. A new period can alert again.
    pub period_start: i64,
    /// The threshold reached, in the rule's own unit, such as 75 for 75%.
    pub threshold: u32,
}

/// A message for the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    /// Identity.
    pub key: AlertKey,
    /// Short title.
    pub title: String,
    /// One or two sentences.
    pub body: String,
}

/// Shows alerts, for example as desktop notifications.
pub trait Notifier: Send {
    /// Shows one alert.
    ///
    /// # Errors
    ///
    /// Returns a readable reason when it could not be shown. It will be tried again.
    fn show(&mut self, alert: &Alert) -> Result<(), String>;
}

/// Remembers which alerts were delivered.
pub trait Ledger: Send {
    /// Whether `key` was delivered.
    fn contains(&self, key: &AlertKey) -> bool;
    /// Records that `key` was delivered.
    fn insert(&mut self, key: &AlertKey);
}

/// Forgets everything on exit. Use a durable ledger for quotas.
#[derive(Debug, Default)]
pub struct MemoryLedger(HashSet<AlertKey>);

impl Ledger for MemoryLedger {
    fn contains(&self, key: &AlertKey) -> bool {
        self.0.contains(key)
    }

    fn insert(&mut self, key: &AlertKey) {
        self.0.insert(key.clone());
    }
}

/// Delivers each alert at most once.
pub struct Dispatcher<N, L> {
    notifier: N,
    ledger: L,
}

impl<N: Notifier, L: Ledger> Dispatcher<N, L> {
    /// Creates a dispatcher.
    pub const fn new(notifier: N, ledger: L) -> Self {
        Self { notifier, ledger }
    }

    /// Delivers `alert` unless it was delivered before. Returns whether it was shown now.
    ///
    /// # Errors
    ///
    /// Returns the notifier's reason. The alert stays undelivered so a later call can retry.
    pub fn dispatch(&mut self, alert: &Alert) -> Result<bool, String> {
        if self.ledger.contains(&alert.key) {
            return Ok(false);
        }
        self.notifier.show(alert)?;
        self.ledger.insert(&alert.key);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flaky(u32);
    impl Notifier for Flaky {
        fn show(&mut self, _: &Alert) -> Result<(), String> {
            if self.0 == 0 {
                return Ok(());
            }
            self.0 -= 1;
            Err("notifications are off".to_owned())
        }
    }

    fn quota(threshold: u32) -> Alert {
        Alert {
            key: AlertKey {
                rule: "quota.combined".to_owned(),
                source: None,
                period_start: 0,
                threshold,
            },
            title: String::new(),
            body: String::new(),
        }
    }

    #[test]
    fn repeats_are_suppressed_and_failures_are_retried() {
        let mut dispatcher = Dispatcher::new(Flaky(1), MemoryLedger::default());
        assert!(dispatcher.dispatch(&quota(50)).is_err());
        assert_eq!(dispatcher.dispatch(&quota(50)), Ok(true));
        assert_eq!(dispatcher.dispatch(&quota(50)), Ok(false));
        assert_eq!(dispatcher.dispatch(&quota(75)), Ok(true));
    }
}
