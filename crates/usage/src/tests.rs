use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::{TimeZone, TimeZoneDatabase};
use slothbar_analytics::calendar::Calendar;
use slothbar_analytics::usage::Direction;
use slothbar_analytics::view::{NoActivity, PastActivity, PeriodKind};
use slothbar_core::sample::{
    InterfaceKind, InterfaceSample, NetworkSample, ProcessKey, ProcessSample, ProcessTable,
    ResolvedSelection,
};
use slothbar_core::settings::Settings;
use slothbar_core::usage::{Cycle, DataPlan, PlanScope, ReportFormat, Retention, Weekday};
use slothbar_core::{
    Clock, CounterStep, Demand, ManualClock, ObservationSink, Payload, Reading, SessionId,
    SourceId, Update, Uptime,
};
use slothbar_notifications::{Alert, Notifier};
use slothbar_storage::{DeleteScope, History, Recorder, RecorderOptions, TrafficMinute};
use tempfile::TempDir;

use crate::{ServiceConfig, UsageQueries, UsageService};

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;
const GB: u64 = 1_000_000_000;

fn at(text: &str) -> i64 {
    text.parse::<Timestamp>().expect("valid").as_millisecond()
}

fn zone(name: &str) -> TimeZone {
    TimeZoneDatabase::bundled().get(name).expect("exists")
}

fn row(source: &str, kind: InterfaceKind, moment: i64, received: u64) -> TrafficMinute {
    TrafficMinute {
        session: SessionId(1),
        source: SourceId::new(source),
        name: source.to_owned(),
        kind,
        minute: moment.div_euclid(MINUTE),
        received,
        transmitted: received / 10,
        observed: Duration::from_secs(60),
        peak_received: 1.0,
        peak_transmitted: 1.0,
    }
}

#[derive(Clone, Default)]
struct Shown(Arc<Mutex<Vec<String>>>);

impl Shown {
    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().expect("locks"))
    }
}

impl Notifier for Shown {
    fn show(&mut self, alert: &Alert) -> Result<(), String> {
        self.0.lock().expect("locks").push(alert.title.clone());
        Ok(())
    }
}

/// A computer with a history folder that survives restarts of the service.
struct Computer {
    folder: TempDir,
    clock: Arc<ManualClock>,
    shown: Shown,
    settings: Settings,
}

impl Computer {
    fn new(now: i64) -> Self {
        Self {
            folder: tempfile::tempdir().expect("creates a directory"),
            clock: Arc::new(ManualClock::new(now)),
            shown: Shown::default(),
            settings: Settings::default(),
        }
    }

    fn path(&self) -> std::path::PathBuf {
        self.folder.path().join("history.db")
    }

    fn use_data(&self, moment: i64, bytes: u64) {
        History::open(&self.path())
            .and_then(|mut history| {
                history.write_minutes(&[row("wifi", InterfaceKind::WiFi, moment, bytes)])
            })
            .expect("writes");
    }

    fn start(&self, zone_name: &str) -> (UsageService, Recorder, Demand) {
        let history = History::open(&self.path()).expect("opens");
        let session = SessionId(self.clock.now().unix_millis);
        let recorder = Recorder::new(history, session);
        let demand = Demand::default();
        let config = ServiceConfig {
            path: self.path(),
            recorder: recorder.clone(),
            clock: Arc::clone(&self.clock) as Arc<dyn Clock>,
            system_zone: {
                let zone = zone(zone_name);
                Box::new(move || Some(zone.clone()))
            },
            notifier: Box::new(self.shown.clone()),
            demand: demand.clone(),
            on_change: Box::new(|| {}),
        };
        let service = UsageService::start(config, &self.settings).expect("starts");
        (service, recorder, demand)
    }

    /// Renews the view and waits for it.
    fn settle(service: &UsageService) {
        service.refresh();
        service.query(|_, _| Ok(())).wait().expect("answers");
    }

    fn files(&self, folder: &Path) -> BTreeSet<String> {
        fs::read_dir(self.folder.path().join(folder)).map_or_else(
            |_| BTreeSet::new(),
            |files| {
                files
                    .map(|file| {
                        file.expect("lists")
                            .file_name()
                            .into_string()
                            .expect("text")
                    })
                    .collect()
            },
        )
    }
}

fn plan(limit: u64) -> DataPlan {
    let mut plan = DataPlan::new("home", "Home");
    plan.limits.download = Some(limit);
    plan
}

#[test]
fn each_alert_appears_once_per_period_even_after_restarts_and_travel() {
    let mut computer = Computer::new(at("2027-01-10T12:00:00Z"));
    computer.settings.usage.plans = vec![plan(100 * GB)];
    computer.use_data(at("2027-01-05T12:00:00Z"), 80 * GB);
    let (service, ..) = computer.start("Asia/Tashkent");
    Computer::settle(&service);
    // 50% and 75% were crossed together.
    assert_eq!(computer.shown.take(), ["Home: 75% of download data used"]);
    drop(service);

    for zone in ["Asia/Tashkent", "America/New_York"] {
        let (service, ..) = computer.start(zone);
        Computer::settle(&service);
        assert!(computer.shown.take().is_empty(), "repeated in {zone}");
    }

    computer.use_data(at("2027-01-06T12:00:00Z"), 30 * GB);
    let (service, ..) = computer.start("Asia/Tashkent");
    Computer::settle(&service);
    assert_eq!(computer.shown.take(), ["Home: download data limit reached"]);

    // A larger package is a new limit.
    computer.settings.usage.plans = vec![plan(200 * GB)];
    service.set_settings(&computer.settings);
    Computer::settle(&service);
    assert_eq!(computer.shown.take(), ["Home: 50% of download data used"]);

    // The next month starts from zero.
    computer.clock.set_wall(at("2027-02-02T12:00:00Z"));
    Computer::settle(&service);
    assert!(computer.shown.take().is_empty());
    computer.use_data(at("2027-02-02T11:00:00Z"), 190 * GB);
    Computer::settle(&service);
    assert_eq!(computer.shown.take(), ["Home: 90% of download data used"]);
}

#[test]
fn an_unlimited_plan_counts_without_alerts() {
    let mut computer = Computer::new(at("2027-01-10T12:00:00Z"));
    computer.settings.usage.plans = vec![DataPlan::new("home", "Home")];
    computer.use_data(at("2027-01-05T12:00:00Z"), 80 * GB);
    let (service, ..) = computer.start("UTC");
    Computer::settle(&service);
    let view = service.view();
    assert_eq!(view.plans[0].used.received, 80 * GB);
    assert_eq!(view.plans[0].limits[0].remaining(), None);
    assert!(computer.shown.take().is_empty());
    assert!(view.problems.is_empty(), "{:?}", view.problems);
}

#[test]
fn the_view_follows_the_local_calendar_and_leaves_out_copies() {
    let computer = Computer::new(at("2027-01-06T20:00:00Z"));
    // 7 January has begun in Tashkent, but not in UTC.
    let mut history = History::open(&computer.path()).expect("opens");
    let wifi = InterfaceKind::WiFi;
    let vpn = InterfaceKind::Vpn;
    history
        .write_minutes(&[
            row("wifi", wifi, at("2027-01-06T19:30:00Z"), 1),
            row("wifi", wifi, at("2027-01-06T18:30:00Z"), 10),
            row("wifi", wifi, at("2027-01-01T18:30:00Z"), 100),
            row("wifi", wifi, at("2026-12-31T18:59:00Z"), 1000),
            row("vpn", vpn, at("2027-01-06T19:30:00Z"), 5000),
        ])
        .expect("writes");
    let (service, ..) = computer.start("Asia/Tashkent");
    Computer::settle(&service);
    let view = service.view();
    assert_eq!(view.time_zone, "Asia/Tashkent");
    let used: Vec<_> = view
        .periods
        .iter()
        .map(|period| (period.kind, period.usage.usage.received))
        .collect();
    assert_eq!(
        used,
        [
            (PeriodKind::Today, 1),
            (PeriodKind::ThisWeek, 11),
            (PeriodKind::ThisMonth, 111),
            (PeriodKind::ThisYear, 111),
        ]
    );
    let only_vpn = PlanScope::Only(vec![SourceId::new("vpn")]);
    let vpn = service.query(move |queries, now| {
        let today = queries.calendar().period(&Cycle::Day, now);
        queries.range_usage(&only_vpn, today.range, now)
    });
    assert_eq!(vpn.wait().expect("answers").usage.received, 5000);
}

#[test]
fn reports_match_the_ledger_after_aggregation() {
    let calendar = Calendar::new(zone("America/New_York"), Weekday::Sunday);
    let folder = tempfile::tempdir().expect("creates a directory");
    let path = folder.path().join("history.db");
    let mut history = History::open(&path).expect("opens");
    // March 2027 has a 23-hour day in New York.
    let month = calendar.period(&Cycle::Month { day: 1 }, at("2027-03-15T12:00:00Z"));
    let rows: Vec<_> = (0..)
        .map(|index| month.range.start() + index * 37 * MINUTE)
        .take_while(|moment| *moment < month.range.end())
        .zip(1_u64..)
        .map(|(moment, bytes)| row("wifi", InterfaceKind::WiFi, moment, bytes * 1_000_003))
        .collect();
    history.write_minutes(&rows).expect("writes");
    let expected: u64 = rows.iter().map(|row| row.received).sum();
    for days_later in [0, 60, 900] {
        let now = month.range.end() + days_later * DAY;
        history
            .maintain(now, Retention::default())
            .expect("maintains");
        let reader = History::open_read_only(&path).expect("opens");
        let queries = UsageQueries::new(reader, calendar.clone());
        let ledger = queries
            .range_usage(&PlanScope::Automatic, month.range, now)
            .expect("queries");
        let report = queries
            .report("Home", &PlanScope::Automatic, month, now)
            .expect("queries");
        assert_eq!(report.parts.len(), 31);
        assert_eq!(report.total().received, ledger.usage.received);
        assert_eq!(report.total().transmitted, ledger.usage.transmitted);
        if days_later < 900 {
            // Hours still fit the time zone exactly.
            assert_eq!(ledger.usage.received, expected);
            assert_eq!(ledger.usage.uncertain, 0);
        } else {
            // Days in UTC do not, and the report says how much is affected.
            let difference = ledger.usage.total().abs_diff(expected + expected / 10);
            assert!(ledger.usage.uncertain > 0);
            assert!(difference <= ledger.usage.uncertain);
        }
        let csv = report.to_csv();
        assert_eq!(csv.lines().count(), 32);
    }
}

#[test]
fn scheduled_reports_cover_finished_periods_once_and_catch_up() {
    let mut computer = Computer::new(at("2027-01-10T12:00:00Z"));
    computer.settings.usage.reports.enabled = true;
    computer.settings.usage.reports.formats = vec![ReportFormat::Csv, ReportFormat::Json];
    computer.use_data(at("2027-01-05T12:00:00Z"), 7);
    let folder = Path::new("reports");
    let (service, ..) = computer.start("UTC");
    Computer::settle(&service);
    assert!(computer.files(folder).is_empty(), "January is not over");
    drop(service);

    // Not running again until March.
    computer.clock.set_wall(at("2027-03-02T12:00:00Z"));
    let (service, ..) = computer.start("UTC");
    Computer::settle(&service);
    let expected: BTreeSet<String> = [
        "slothbar-usage-2027-01-01-to-2027-01-31.csv",
        "slothbar-usage-2027-01-01-to-2027-01-31.json",
        "slothbar-usage-2027-02-01-to-2027-02-28.csv",
        "slothbar-usage-2027-02-01-to-2027-02-28.json",
    ]
    .map(str::to_owned)
    .into();
    assert_eq!(computer.files(folder), expected);
    let january = computer.folder.path().join(folder);
    let january = january.join("slothbar-usage-2027-01-01-to-2027-01-31.csv");
    assert!(
        fs::read_to_string(&january)
            .expect("reads")
            .contains(",wifi,wifi,7,0,7,")
    );

    // A report that the user moved away does not come back.
    fs::remove_file(&january).expect("removes");
    Computer::settle(&service);
    drop(service);
    let (service, ..) = computer.start("UTC");
    Computer::settle(&service);
    assert_eq!(computer.files(folder).len(), 3);
}

#[test]
fn a_backup_is_made_daily_and_can_be_restored() {
    let computer = Computer::new(Timestamp::now().as_millisecond());
    let now = computer.clock.now().unix_millis;
    computer.use_data(now - DAY, 50);
    let (service, ..) = computer.start("UTC");
    Computer::settle(&service);
    let first = service.view().storage.backed_up_at.expect("backed up");
    Computer::settle(&service);
    assert_eq!(service.view().storage.backed_up_at, Some(first));

    computer.use_data(now - DAY, 1);
    service.restore_backup().wait().expect("restores");
    let received = |service: &UsageService| {
        let range = slothbar_analytics::TimeRange::new(0, i64::MAX).expect("valid");
        let usage = service
            .query(move |queries, now| queries.range_usage(&PlanScope::Automatic, range, now));
        usage.wait().expect("answers").usage.received
    };
    assert_eq!(received(&service), 50);

    let preview =
        service.query(|queries, _| queries.history().preview_deletion(DeleteScope::Everything));
    let preview = preview.wait().expect("counts");
    assert_eq!(preview.traffic_bytes, 55);
    service.delete(preview).wait().expect("deletes");
    assert_eq!(received(&service), 0);
}

#[test]
fn only_what_history_needs_is_measured() {
    let mut computer = Computer::new(at("2027-01-10T12:00:00Z"));
    computer.settings.usage.record_metrics = false;
    let (service, _, demand) = computer.start("UTC");
    use slothbar_core::Topic;
    let active = |topic| demand.consumers(topic) > 0;
    assert!(active(Topic::Network) && !active(Topic::Cpu) && !active(Topic::Processes));
    computer.settings.usage.record_metrics = true;
    computer.settings.application_history = true;
    service.set_settings(&computer.settings);
    Computer::settle(&service);
    assert!(active(Topic::Cpu) && active(Topic::Processes));
    drop(service);
    assert!(Topic::ALL.iter().all(|topic| !active(*topic)));
}

#[test]
fn an_unexplained_moment_says_why() {
    let start = at("2027-01-10T12:00:00Z");
    let clock = Arc::new(ManualClock::new(start));
    let folder = tempfile::tempdir().expect("creates a directory");
    let path = folder.path().join("history.db");
    let awake = Arc::new(Mutex::new(Duration::from_secs(1000)));
    let shared = Arc::clone(&awake);
    let running = Arc::clone(&clock);
    let options = |applications| RecorderOptions {
        applications,
        ..RecorderOptions::default()
    };
    let mut recorder = Recorder::with_options(
        History::open(&path).expect("opens"),
        SessionId(1),
        options(false),
        move || {
            Some(Uptime {
                awake: *shared.lock().expect("locks"),
                total: running.now().monotonic,
            })
        },
    );
    let step = CounterStep::Delta {
        amount: 1,
        elapsed: Duration::from_secs(1),
    };
    let run = |recorder: &mut Recorder, seconds: u64| {
        for _ in 0..seconds {
            let payloads: [Payload; 2] = [
                NetworkSample {
                    interfaces: vec![InterfaceSample {
                        id: SourceId::new("wifi"),
                        name: "wifi".to_owned(),
                        kind: InterfaceKind::WiFi,
                        connected: Reading::Available(true),
                        connected_since: Reading::unsupported(),
                        received_total: 0,
                        transmitted_total: 0,
                        received: step,
                        transmitted: step,
                    }],
                    selection: ResolvedSelection::default(),
                }
                .into(),
                ProcessTable {
                    processes: vec![ProcessSample {
                        key: ProcessKey { pid: 1, start: 1 },
                        name: "editor".into(),
                        ..ProcessSample::default()
                    }],
                }
                .into(),
            ];
            for payload in payloads {
                let update = Update {
                    topic: payload.topic(),
                    at: clock.now(),
                    took: Duration::ZERO,
                    result: Ok(payload),
                };
                recorder.observe(&update).expect("records");
            }
            clock.advance(Duration::from_secs(1));
        }
    };
    run(&mut recorder, 120); // From 12:00, without application history.
    recorder.set_options(options(true));
    run(&mut recorder, 120); // From 12:02, with it.
    clock.advance(Duration::from_secs(3600)); // Asleep from 12:04.
    run(&mut recorder, 10);
    clock.advance(Duration::from_secs(3600)); // Closed from about 13:04.
    *awake.lock().expect("locks") += Duration::from_secs(3600);
    run(&mut recorder, 10);
    recorder.flush().expect("writes");

    let now = clock.now().unix_millis;
    let queries = UsageQueries::new(
        History::open_read_only(&path).expect("opens"),
        Calendar::new(TimeZone::UTC, Weekday::Monday),
    );
    let past = |minutes: i64| {
        queries
            .past_activity(start + minutes * MINUTE, now, Retention::default())
            .expect("queries")
    };
    assert_eq!(past(1), PastActivity::Unknown(NoActivity::TurnedOff));
    let PastActivity::Recorded(sample) = past(3) else {
        panic!("was recorded");
    };
    assert_eq!(&*sample.rows[0].name, "editor");
    assert_eq!(past(30), PastActivity::Unknown(NoActivity::ComputerOff));
    assert_eq!(past(90), PastActivity::Unknown(NoActivity::NotRunning));
    assert_eq!(
        past(-30 * 24 * 60),
        PastActivity::Unknown(NoActivity::Expired)
    );
    let session = &queries
        .range_usage(
            &PlanScope::Automatic,
            slothbar_analytics::TimeRange::new(start, now).expect("valid"),
            now,
        )
        .expect("queries");
    assert_eq!(session.usage.in_direction(Direction::Combined), 260 * 2);
    assert_eq!(session.coverage.off, Duration::from_secs(3601));
}
