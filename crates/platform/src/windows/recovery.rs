//! Follows the taskbars while Explorer starts, or starts again after a crash.
//!
//! A new taskbar is visible seconds before it can say what is on it, and it can describe itself
//! before everything is in place. Until then the metrics that belong there stay hidden, instead of
//! jumping to another place and back.

use std::time::{Duration, Instant};

use super::desktop::{Desktop, FoundTaskbar};

/// Metrics whose taskbar is not ready stay hidden this long. Then they go somewhere else.
const GRACE: Duration = Duration::from_secs(4);
/// Time between two looks at a taskbar that is not ready.
const RETRY: Duration = Duration::from_millis(500);
/// Time until a new taskbar is asked again whether it looks the same.
const CONFIRM: Duration = Duration::from_millis(250);
/// After this, a taskbar that never answers is only looked at as often as any other.
const PATIENCE: Duration = Duration::from_secs(15);
/// Time between two looks for a taskbar when there is none at all. This costs little.
const NONE_RETRY: Duration = Duration::from_secs(1);
/// Icons keep arriving after a restart, and no event reports them.
const SETTLING: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Recovery {
    /// Since when something is missing, or when Explorer last said that it started.
    since: Option<Instant>,
    /// The displays that had a taskbar when everything was in order.
    expected: Vec<String>,
    /// The displays whose taskbar is missing or not ready.
    awaited: Vec<String>,
    settling_until: Option<Instant>,
}

impl Recovery {
    /// Explorer has made new taskbars.
    pub(super) fn restarted(&mut self, now: Instant) {
        self.since = Some(now);
    }

    /// Compares a new description of the desktop with the one before. Returns when to look again,
    /// if that should be sooner than usual.
    pub(super) fn observe(
        &mut self,
        now: Instant,
        before: Option<&Desktop>,
        desktop: &Desktop,
    ) -> Option<Duration> {
        let elapsed = self.since.map(|since| now.duration_since(since));
        let in_grace = elapsed.is_some_and(|elapsed| elapsed < GRACE);
        // A taskbar that is still being built looks different each time.
        let ready = |found: &FoundTaskbar| {
            found.mapped
                && (!in_grace || before.is_some_and(|before| before.taskbars.contains(found)))
        };
        if elapsed.is_some() && !in_grace {
            // Some displays may have no taskbar any more, because the user changed that setting.
            self.expected.clear();
        }
        let none = desktop.taskbars.is_empty();
        self.awaited = desktop
            .monitors
            .iter()
            .filter(|monitor| {
                let mut here = desktop
                    .taskbars
                    .iter()
                    .filter(|found| found.taskbar.monitor == monitor.id)
                    .peekable();
                let due = here.peek().is_some()
                    || self.expected.contains(&monitor.id)
                    || (none && monitor.primary);
                due && !here.any(ready)
            })
            .map(|monitor| monitor.id.clone())
            .collect();

        if self.awaited.is_empty() {
            self.expected = desktop
                .taskbars
                .iter()
                .map(|found| found.taskbar.monitor.clone())
                .collect();
            if let Some(elapsed) = elapsed {
                tracing::info!(after = ?elapsed, "the taskbar is ready");
                self.since = None;
                self.settling_until = Some(now + SETTLING);
            }
            return self
                .settling_until
                .is_some_and(|until| now < until)
                .then_some(RETRY);
        }

        let elapsed = now.duration_since(*self.since.get_or_insert(now));
        let only_unconfirmed = !none && desktop.taskbars.iter().all(|found| found.mapped);
        if elapsed >= PATIENCE {
            none.then_some(NONE_RETRY)
        } else if only_unconfirmed {
            Some(CONFIRM)
        } else {
            Some(RETRY)
        }
    }

    /// Whether metrics for the taskbar on this display should wait.
    pub(super) fn holds(&self, now: Instant, monitor: &str) -> bool {
        self.since
            .is_some_and(|since| now.duration_since(since) < GRACE)
            && self.awaited.iter().any(|awaited| awaited == monitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Edge, Rect};
    use crate::surface::ShellTheme;
    use crate::{Monitor, Taskbar};

    /// Two displays, with the given taskbars: display, window, and the width of its icons if it
    /// answers.
    fn desktop(taskbars: &[(&str, isize, Option<i32>)]) -> Desktop {
        let monitor = |id: &str, x, primary| Monitor {
            id: id.to_owned(),
            bounds: Rect::new(x, 0, 1000, 800),
            work_area: Rect::new(x, 0, 1000, 760),
            scale: 1.0,
            primary,
        };
        Desktop {
            monitors: vec![monitor("left", 0, true), monitor("right", 1000, false)],
            taskbars: taskbars
                .iter()
                .map(|(monitor, window, icons)| FoundTaskbar {
                    window: *window,
                    taskbar: Taskbar {
                        monitor: (*monitor).to_owned(),
                        edge: Edge::Bottom,
                        bounds: Rect::new(0, 760, 1000, 40),
                        occupied: Vec::new(),
                        apps: icons.map(|width| Rect::new(0, 760, width, 40)),
                        notifications: None,
                        auto_hide: false,
                    },
                    mapped: icons.is_some(),
                })
                .collect(),
            theme: ShellTheme::Dark,
        }
    }

    struct Run {
        recovery: Recovery,
        start: Instant,
        before: Option<Desktop>,
    }

    impl Run {
        fn new() -> Self {
            let mut run = Self {
                recovery: Recovery::default(),
                start: Instant::now(),
                before: None,
            };
            let next = run.at(0, &[("left", 1, Some(300)), ("right", 2, Some(200))]);
            assert_eq!(next, None);
            assert_eq!(run.held(0), [false, false]);
            run
        }

        fn time(&self, milliseconds: u64) -> Instant {
            self.start + Duration::from_millis(milliseconds)
        }

        fn at(
            &mut self,
            milliseconds: u64,
            taskbars: &[(&str, isize, Option<i32>)],
        ) -> Option<Duration> {
            let now = self.time(milliseconds);
            let desktop = desktop(taskbars);
            let next = self.recovery.observe(now, self.before.as_ref(), &desktop);
            self.before = Some(desktop);
            next
        }

        fn held(&self, milliseconds: u64) -> [bool; 2] {
            let now = self.time(milliseconds);
            ["left", "right"].map(|monitor| self.recovery.holds(now, monitor))
        }
    }

    #[test]
    fn each_taskbar_is_used_as_soon_as_it_looks_the_same_twice() {
        let mut run = Run::new();
        assert_eq!(run.at(100, &[]), Some(RETRY));
        assert_eq!(run.held(100), [true, true]);
        run.recovery.restarted(run.time(1000));
        assert_eq!(run.at(1100, &[("left", 3, None)]), Some(RETRY));
        assert_eq!(run.held(1100), [true, true]);
        // The left one answers, but its icons are still arriving.
        run.at(1600, &[("left", 3, Some(50)), ("right", 4, None)]);
        assert_eq!(run.held(1600), [true, true]);
        run.at(2100, &[("left", 3, Some(300)), ("right", 4, None)]);
        assert_eq!(run.held(2100), [true, true]);
        let both = [("left", 3, Some(300)), ("right", 4, Some(200))];
        assert_eq!(run.at(2600, &both), Some(CONFIRM));
        assert_eq!(run.held(2600), [false, true]);
        // From here it only looks for late icons, and then as often as usual.
        assert_eq!(run.at(2850, &both), Some(RETRY));
        assert_eq!(run.held(2850), [false, false]);
        assert_eq!(run.at(8000, &both), None);
    }

    #[test]
    fn metrics_move_when_a_taskbar_stays_away() {
        let mut run = Run::new();
        run.at(100, &[]);
        assert_eq!(run.held(4000), [true, true]);
        assert_eq!(run.held(4200), [false, false]);
        assert_eq!(run.at(6000, &[]), Some(RETRY));
        assert_eq!(run.at(20_000, &[]), Some(NONE_RETRY));
    }

    #[test]
    fn a_taskbar_that_never_answers_is_not_asked_all_the_time() {
        let mut run = Run::new();
        let silent = [("left", 1, None), ("right", 2, Some(200))];
        assert_eq!(run.at(100, &silent), Some(RETRY));
        assert_eq!(run.held(100), [true, false]);
        assert_eq!(run.held(4200), [false, false]);
        assert_eq!(run.at(15_200, &silent), None);
    }

    #[test]
    fn a_display_may_lose_its_taskbar_for_good() {
        let mut run = Run::new();
        let one = [("left", 1, Some(300))];
        run.at(100, &one);
        assert_eq!(run.held(100), [false, true]);
        run.at(4200, &one);
        assert_eq!(run.held(4200), [false, false]);
        assert_eq!(run.at(11_000, &one), None);
    }
}
