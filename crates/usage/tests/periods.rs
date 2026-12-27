//! Tries to misdate usage or repeat alerts at the level of plans.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::{TimeZone, TimeZoneDatabase};
use slothbar_analytics::calendar::Calendar;
use slothbar_core::sample::InterfaceKind;
use slothbar_core::settings::Settings;
use slothbar_core::usage::{Cycle, DataPlan, PlanScope, Retention, Weekday};
use slothbar_core::{Clock, Demand, ManualClock, SessionId, SourceId};
use slothbar_notifications::{Alert, Notifier};
use slothbar_storage::{History, Recorder, TrafficMinute};
use slothbar_usage::{ServiceConfig, UsageQueries, UsageService};
use tempfile::TempDir;

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

fn at(text: &str) -> i64 {
    text.parse::<Timestamp>().expect("valid").as_millisecond()
}

fn zone(name: &str) -> TimeZone {
    TimeZoneDatabase::bundled().get(name).expect("exists")
}

fn row(source: &str, moment: i64, received: u64) -> TrafficMinute {
    TrafficMinute {
        session: SessionId(1),
        source: SourceId::new(source),
        name: source.to_owned(),
        kind: InterfaceKind::Ethernet,
        minute: moment.div_euclid(MINUTE),
        received,
        transmitted: 0,
        observed: Duration::from_secs(60),
        peak_received: 1.0,
        peak_transmitted: 0.0,
    }
}

#[derive(Clone, Default)]
struct Shown(Arc<Mutex<Vec<String>>>);

impl Notifier for Shown {
    fn show(&mut self, alert: &Alert) -> Result<(), String> {
        self.0.lock().expect("locks").push(alert.title.clone());
        Ok(())
    }
}

struct Computer {
    folder: TempDir,
    clock: Arc<ManualClock>,
    shown: Shown,
    settings: Settings,
}

impl Computer {
    fn new(now: &str) -> Self {
        Self {
            folder: tempfile::tempdir().expect("creates a directory"),
            clock: Arc::new(ManualClock::new(at(now))),
            shown: Shown::default(),
            settings: Settings::default(),
        }
    }

    fn path(&self) -> PathBuf {
        self.folder.path().join("history.db")
    }

    fn write(&self, rows: &[TrafficMinute]) {
        History::open(&self.path())
            .and_then(|mut history| history.write_minutes(rows))
            .expect("writes");
    }

    fn start(&self, zone_name: &str) -> UsageService {
        let history = History::open(&self.path()).expect("opens");
        let config = ServiceConfig {
            path: self.path(),
            recorder: Recorder::new(history, SessionId(self.clock.now().unix_millis)),
            clock: Arc::clone(&self.clock) as Arc<dyn Clock>,
            system_zone: {
                let zone = zone(zone_name);
                Box::new(move || Some(zone.clone()))
            },
            notifier: Box::new(self.shown.clone()),
            demand: Demand::default(),
            on_change: Box::new(|| {}),
        };
        UsageService::start(config, &self.settings).expect("starts")
    }

    fn shown(&self) -> Vec<String> {
        std::mem::take(&mut self.shown.0.lock().expect("locks"))
    }
}

/// Renews the view and waits for it.
fn settle(service: &UsageService) {
    service.refresh();
    service.query(|_, _| Ok(())).wait().expect("answers");
}

/// A plan that renews on the 29th, 30th or 31st, through a leap and a common February.
#[test]
fn alerts_follow_a_plan_that_renews_on_the_30th() {
    let mut computer = Computer::new("2028-02-28T12:00:00Z");
    let mut plan = DataPlan::new("home", "Home");
    plan.cycle = Cycle::Month { day: 30 };
    plan.limits.combined = Some(1000);
    computer.settings.usage.plans = vec![plan];
    computer.write(&[
        row("lan", at("2028-02-28T10:00:00Z"), 600),
        // 29 February exists in 2028, so the plan renews then.
        row("lan", at("2028-02-29T10:00:00Z"), 800),
        row("lan", at("2028-03-29T23:59:00Z"), 1),
        row("lan", at("2028-03-30T00:00:00Z"), 990),
    ]);
    let service = computer.start("UTC");
    settle(&service);
    assert_eq!(computer.shown(), ["Home: 50% of data used"]);
    for (now, used, alert) in [
        ("2028-02-28T23:59:59Z", 600, None),
        ("2028-02-29T12:00:00Z", 801, Some("Home: 75% of data used")),
        ("2028-03-29T23:59:59Z", 801, None),
        ("2028-03-30T00:00:00Z", 990, Some("Home: 90% of data used")),
    ] {
        computer.clock.set_wall(at(now));
        settle(&service);
        assert_eq!(service.view().plans[0].used.received, used, "{now}");
        assert_eq!(computer.shown(), Vec::from_iter(alert), "{now}");
    }
}

/// The clock goes ahead into the next period by mistake, and back.
#[test]
fn a_clock_that_visits_the_next_period_repeats_no_alert() {
    let mut computer = Computer::new("2027-01-20T12:00:00Z");
    let mut plan = DataPlan::new("home", "Home");
    plan.limits.combined = Some(1000);
    computer.settings.usage.plans = vec![plan];
    computer.write(&[row("lan", at("2027-01-05T00:00:00Z"), 760)]);
    let service = computer.start("UTC");
    settle(&service);
    assert_eq!(computer.shown(), ["Home: 75% of data used"]);
    for now in ["2027-02-20T12:00:00Z", "2027-01-20T12:05:00Z"] {
        computer.clock.set_wall(at(now));
        settle(&service);
        assert!(computer.shown().is_empty(), "{now}");
    }
}

/// Zones that are not a whole number of hours from UTC.
#[test]
fn days_stay_exact_in_a_half_hour_zone_after_minutes_become_hours() {
    let calendar = Calendar::new(zone("Asia/Kolkata"), Weekday::Monday);
    let folder = tempfile::tempdir().expect("creates a directory");
    let path = folder.path().join("history.db");
    let mut history = History::open(&path).expect("opens");
    let day = calendar.period(&Cycle::Day, at("2027-03-10T12:00:00Z"));
    history
        .write_minutes(&[
            row("lan", day.range.start() - 10 * MINUTE, 1000),
            row("lan", day.range.start() + 10 * MINUTE, 1),
        ])
        .expect("writes");
    let now = day.range.end() + 60 * DAY;
    history
        .maintain(now, Retention::default())
        .expect("maintains");
    let queries = UsageQueries::new(history, calendar);
    let usage = queries
        .range_usage(&PlanScope::Automatic, day.range, now)
        .expect("queries")
        .usage;
    // The bytes cannot be told apart any more, and the result must say so.
    assert!(usage.received.abs_diff(1) <= usage.uncertain, "{usage:?}");
}
