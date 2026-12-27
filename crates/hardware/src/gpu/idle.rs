//! Lets a graphics processor sleep.

use std::time::Duration;

use slothbar_core::{Reading, Timestamp, Unavailable, UnavailableKind};

/// Laptops switch their fast graphics processor off when nothing uses it, and asking its driver for a
/// temperature can keep it on. After this long without work, such a device is left alone.
const PATIENCE: Duration = Duration::from_secs(10);

/// Decides when to stop reading a device that should be able to sleep.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct IdleWatch {
    busy_at: Option<Timestamp>,
}

impl IdleWatch {
    /// Whether the device was ever seen busy.
    #[cfg_attr(windows, allow(dead_code))]
    pub(super) const fn was_busy(&self) -> bool {
        self.busy_at.is_some()
    }

    /// Records whether the device had work, as far as is known without asking its driver, and
    /// says whether the driver may be asked now.
    pub(super) fn may_read(&mut self, now: Timestamp, busy: bool) -> bool {
        if busy {
            self.busy_at = Some(now);
        }
        // A device that was never seen busy counts as asleep.
        self.busy_at
            .is_some_and(|then| now.elapsed_since(then) < PATIENCE)
    }
}

/// Why the readings of a sleeping device are missing.
pub(super) fn asleep<T>() -> Reading<T> {
    Unavailable::new(UnavailableKind::Disabled)
        .with_detail("Idle. Reading it could keep it from switching off")
        .into()
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, ManualClock};

    use super::*;

    #[test]
    fn an_idle_device_is_left_alone_until_it_works_again() {
        let clock = ManualClock::new(0);
        let mut watch = IdleWatch::default();
        assert!(!watch.may_read(clock.now(), false), "asleep from the start");
        assert!(watch.may_read(clock.now(), true));
        clock.advance(Duration::from_secs(9));
        assert!(watch.may_read(clock.now(), false));
        clock.advance(Duration::from_secs(1));
        assert!(!watch.may_read(clock.now(), false));
        assert!(watch.may_read(clock.now(), true));
    }
}
