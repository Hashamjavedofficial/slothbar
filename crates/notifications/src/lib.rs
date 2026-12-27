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

impl<N: Notifier + ?Sized> Notifier for Box<N> {
    fn show(&mut self, alert: &Alert) -> Result<(), String> {
        (**self).show(alert)
    }
}

/// Shows alerts through the desktop's own notifications.
///
/// Windows is not covered: it accepts them only from an installed application, so the tray icon
/// shows them there.
#[cfg(not(windows))]
#[derive(Debug, Default)]
pub struct DesktopNotifier;

#[cfg(not(windows))]
impl Notifier for DesktopNotifier {
    fn show(&mut self, alert: &Alert) -> Result<(), String> {
        notify_rust::Notification::new()
            .appname("SlothBar")
            .summary(&alert.title)
            .body(&alert.body)
            .show()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

/// Remembers which alerts were delivered.
pub trait Ledger: Send {
    /// Whether `key` was delivered.
    ///
    /// # Errors
    ///
    /// Returns a readable reason when the record cannot be read.
    fn contains(&self, key: &AlertKey) -> Result<bool, String>;

    /// Records that `keys` were delivered, all of them or none.
    ///
    /// # Errors
    ///
    /// Returns a readable reason when the record cannot be saved.
    fn insert(&mut self, keys: &[AlertKey]) -> Result<(), String>;
}

/// Forgets everything on exit. Use a durable ledger for quotas.
#[derive(Debug, Default)]
pub struct MemoryLedger(HashSet<AlertKey>);

impl Ledger for MemoryLedger {
    fn contains(&self, key: &AlertKey) -> Result<bool, String> {
        Ok(self.0.contains(key))
    }

    fn insert(&mut self, keys: &[AlertKey]) -> Result<(), String> {
        self.0.extend(keys.iter().cloned());
        Ok(())
    }
}

/// Delivers each alert at most once per run, and once overall while its ledger works.
pub struct Dispatcher<N, L> {
    notifier: N,
    ledger: L,
    /// Shown, but not saved in the ledger yet. Keeps a full disk from repeating an alert.
    unsaved: Vec<AlertKey>,
}

impl<N: Notifier, L: Ledger> Dispatcher<N, L> {
    /// Creates a dispatcher.
    pub const fn new(notifier: N, ledger: L) -> Self {
        Self {
            notifier,
            ledger,
            unsaved: Vec::new(),
        }
    }

    /// Delivers `alert` unless it was delivered before. Returns whether it was shown now.
    ///
    /// # Errors
    ///
    /// Returns the reason when it could not be shown. It stays undelivered, so a later call
    /// tries again.
    pub fn dispatch(&mut self, alert: &Alert) -> Result<bool, String> {
        self.dispatch_highest(std::slice::from_ref(alert))
    }

    /// Delivers the last of `alerts` and marks the others as delivered, unless the last one was
    /// delivered before. Pass every threshold that was reached, lowest first, so that crossing
    /// several at once shows one message. Returns whether it was shown now.
    ///
    /// # Errors
    ///
    /// Returns the reason when it could not be shown. All stay undelivered, so a later call tries
    /// again.
    pub fn dispatch_highest(&mut self, alerts: &[Alert]) -> Result<bool, String> {
        if !self.unsaved.is_empty() && self.ledger.insert(&self.unsaved).is_ok() {
            self.unsaved.clear();
        }
        let Some(highest) = alerts.last() else {
            return Ok(false);
        };
        if self.unsaved.contains(&highest.key) || self.ledger.contains(&highest.key)? {
            return Ok(false);
        }
        self.notifier.show(highest)?;
        let keys: Vec<_> = alerts.iter().map(|alert| alert.key.clone()).collect();
        if self.ledger.insert(&keys).is_err() {
            self.unsaved.extend(keys);
        }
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
    fn several_thresholds_at_once_show_one_message() {
        #[derive(Default)]
        struct Shown(std::sync::Arc<std::sync::Mutex<Vec<u32>>>);
        impl Notifier for Shown {
            fn show(&mut self, alert: &Alert) -> Result<(), String> {
                self.0.lock().expect("locks").push(alert.key.threshold);
                Ok(())
            }
        }
        let shown = Shown::default();
        let seen = std::sync::Arc::clone(&shown.0);
        let mut dispatcher = Dispatcher::new(shown, MemoryLedger::default());
        let alerts = [50, 75, 90].map(quota);
        assert_eq!(dispatcher.dispatch_highest(&alerts), Ok(true));
        assert_eq!(dispatcher.dispatch_highest(&alerts), Ok(false));
        assert_eq!(dispatcher.dispatch(&alerts[0]), Ok(false));
        assert_eq!(dispatcher.dispatch(&quota(100)), Ok(true));
        assert_eq!(*seen.lock().expect("locks"), [90, 100]);
    }

    #[test]
    fn a_ledger_that_cannot_save_does_not_cause_repeats() {
        struct Full(u32, MemoryLedger);
        impl Ledger for Full {
            fn contains(&self, key: &AlertKey) -> Result<bool, String> {
                self.1.contains(key)
            }
            fn insert(&mut self, keys: &[AlertKey]) -> Result<(), String> {
                if self.0 > 0 {
                    self.0 -= 1;
                    return Err("the disk is full".to_owned());
                }
                self.1.insert(keys)
            }
        }
        let mut dispatcher = Dispatcher::new(Flaky(0), Full(2, MemoryLedger::default()));
        assert_eq!(dispatcher.dispatch(&quota(50)), Ok(true));
        assert_eq!(dispatcher.dispatch(&quota(50)), Ok(false));
        assert_eq!(dispatcher.dispatch(&quota(50)), Ok(false));
        assert!(dispatcher.unsaved.is_empty());
        assert_eq!(dispatcher.dispatch(&quota(50)), Ok(false));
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
