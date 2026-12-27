//! Reports that are due late, or cover the same time.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::{TimeZone, TimeZoneDatabase};
use slothbar_analytics::calendar::Calendar;
use slothbar_core::sample::InterfaceKind;
use slothbar_core::settings::Settings;
use slothbar_core::usage::{Cycle, PlanScope, ReportFormat, Weekday};
use slothbar_core::{Clock, Demand, ManualClock, SessionId, SourceId};
use slothbar_notifications::{Alert, Notifier};
use slothbar_storage::{History, Recorder, TrafficMinute};
use slothbar_usage::{ServiceConfig, UsageService};
use tempfile::TempDir;

const MINUTE: i64 = 60_000;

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

struct Silent;

impl Notifier for Silent {
    fn show(&mut self, _: &Alert) -> Result<(), String> {
        Ok(())
    }
}

struct Computer {
    folder: TempDir,
    clock: Arc<ManualClock>,
    settings: Settings,
}

impl Computer {
    fn new(now: &str) -> Self {
        Self {
            folder: tempfile::tempdir().expect("creates a directory"),
            clock: Arc::new(ManualClock::new(at(now))),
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
            notifier: Box::new(Silent),
            demand: Demand::default(),
            on_change: Box::new(|| {}),
        };
        UsageService::start(config, &self.settings).expect("starts")
    }
}

/// Renews the view and waits for it.
fn settle(service: &UsageService) {
    service.refresh();
    service.query(|_, _| Ok(())).wait().expect("answers");
}

fn files(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .expect("lists")
        .map(|file| {
            file.expect("lists")
                .file_name()
                .into_string()
                .expect("text")
        })
        .collect();
    names.sort();
    names
}

/// Each plan has its own report, and both cover the same month.
#[test]
fn reports_on_two_plans_do_not_overwrite_each_other() {
    let computer = Computer::new("2027-01-20T12:00:00Z");
    computer.write(&[
        row("lan", at("2027-01-05T00:00:00Z"), 1),
        row("phone", at("2027-01-05T00:00:00Z"), 2),
    ]);
    let service = computer.start("UTC");
    let folder = computer.folder.path().join("exports");
    let calendar = Calendar::new(TimeZone::UTC, Weekday::Monday);
    let month = calendar.period(&Cycle::Month { day: 1 }, computer.clock.now().unix_millis);
    for adapter in ["lan", "phone"] {
        service
            .export(
                adapter.to_owned(),
                PlanScope::Only(vec![SourceId::new(adapter)]),
                month,
                ReportFormat::Csv,
                folder.clone(),
            )
            .wait()
            .expect("exports");
    }
    assert_eq!(files(&folder).len(), 2, "{:?}", files(&folder));
}

/// Reports that are due after a long break.
#[test]
fn every_day_of_a_long_break_has_its_report() {
    let mut computer = Computer::new("2027-01-01T12:00:00Z");
    computer.settings.usage.reports.enabled = true;
    computer.settings.usage.reports.cycle = Cycle::Day;
    computer.settings.usage.reports.formats = vec![ReportFormat::Csv];
    computer.write(&[row("lan", at("2027-01-01T10:00:00Z"), 1)]);
    let service = computer.start("UTC");
    settle(&service);
    computer.clock.set_wall(at("2027-01-21T12:00:00Z"));
    settle(&service);
    settle(&service);
    let written = files(&computer.folder.path().join("reports"));
    let problems = service.view().problems.clone();
    assert!(
        written.len() == 20 || !problems.is_empty(),
        "{} of 20 reports, and nothing says so",
        written.len()
    );
}

/// Someone travels while the application keeps running.
#[test]
fn a_changed_time_zone_is_used_without_a_restart() {
    let computer = Computer::new("2027-01-20T12:00:00Z");
    computer.write(&[row("lan", at("2027-01-05T00:00:00Z"), 1)]);
    let current = Arc::new(Mutex::new(Some(zone("Asia/Karachi"))));
    let shared = Arc::clone(&current);
    let history = History::open(&computer.path()).expect("opens");
    let config = ServiceConfig {
        path: computer.path(),
        recorder: Recorder::new(history, SessionId(1)),
        clock: Arc::clone(&computer.clock) as Arc<dyn Clock>,
        system_zone: Box::new(move || shared.lock().expect("locks").clone()),
        notifier: Box::new(Silent),
        demand: Demand::default(),
        on_change: Box::new(|| {}),
    };
    let service = UsageService::start(config, &computer.settings).expect("starts");
    let mut zones = Vec::new();
    // The second one cannot be read.
    for next in [Some("America/New_York"), None] {
        settle(&service);
        zones.push(service.view().time_zone.clone());
        *current.lock().expect("locks") = next.map(zone);
    }
    settle(&service);
    zones.push(service.view().time_zone.clone());
    assert_eq!(
        zones,
        ["Asia/Karachi", "America/New_York", "America/New_York"]
    );
}

/// A clock that is years ahead must not fill the folder.
#[test]
fn only_so_many_missed_reports_are_written_and_the_user_is_told() {
    let mut computer = Computer::new("2027-01-01T12:00:00Z");
    computer.settings.usage.reports.enabled = true;
    computer.settings.usage.reports.cycle = Cycle::Day;
    computer.settings.usage.reports.formats = vec![ReportFormat::Csv];
    computer.write(&[row("lan", at("2027-01-01T10:00:00Z"), 1)]);
    let service = computer.start("UTC");
    settle(&service);
    computer.clock.set_wall(at("2037-01-01T12:00:00Z"));
    for _ in 0..12 {
        settle(&service);
    }
    let written = files(&computer.folder.path().join("reports"));
    assert_eq!(written.len(), 100);
    assert!(written[0].contains("2036-09-23"), "{}", written[0]);
    let problems = service.view().problems.clone();
    assert!(problems[0].contains("last 100 periods"), "{problems:?}");
}

/// The user exports a plan's month before SlothBar writes its own report on that month.
#[test]
fn a_scheduled_report_does_not_replace_what_the_user_exported() {
    let mut computer = Computer::new("2027-01-31T12:00:00Z");
    computer.settings.usage.reports.enabled = true;
    computer.settings.usage.reports.formats = vec![ReportFormat::Csv];
    computer.write(&[
        row("lan", at("2027-01-05T00:00:00Z"), 1),
        row("phone", at("2027-01-05T00:00:00Z"), 2),
    ]);
    let service = computer.start("UTC");
    settle(&service);
    let folder = computer.folder.path().join("reports");
    let calendar = Calendar::new(TimeZone::UTC, Weekday::Monday);
    let month = calendar.period(&Cycle::Month { day: 1 }, computer.clock.now().unix_millis);
    let exported = service
        .export(
            "Phone".to_owned(),
            PlanScope::Only(vec![SourceId::new("phone")]),
            month,
            ReportFormat::Csv,
            folder.clone(),
        )
        .wait()
        .expect("exports");
    let before = fs::read_to_string(&exported).expect("reads");
    computer.clock.set_wall(at("2027-02-01T12:00:00Z"));
    settle(&service);
    let after = fs::read_to_string(&exported).expect("reads");
    assert!(after == before, "the exported report was replaced");
    assert_eq!(files(&folder).len(), 2);
}

/// The clock is a month ahead for a while around the end of a day.
#[test]
fn a_report_written_too_early_is_written_again() {
    let mut computer = Computer::new("2027-01-10T12:00:00Z");
    computer.settings.usage.reports.enabled = true;
    computer.settings.usage.reports.cycle = Cycle::Day;
    computer.settings.usage.reports.formats = vec![ReportFormat::Csv];
    computer.write(&[row("lan", at("2027-01-10T10:00:00Z"), 1)]);
    let service = computer.start("UTC");
    settle(&service);
    for (now, rows) in [
        ("2027-01-12T12:00:00Z", vec![]),
        // Corrected two days later. Traffic of 11 January was saved after its report.
        ("2027-01-10T13:00:00Z", vec![]),
        (
            "2027-01-11T12:00:00Z",
            vec![row("lan", at("2027-01-11T11:00:00Z"), 40)],
        ),
        ("2027-01-13T12:00:00Z", vec![]),
    ] {
        computer.write(&rows);
        computer.clock.set_wall(at(now));
        settle(&service);
    }
    let report = computer
        .folder
        .path()
        .join("reports/slothbar-usage-2027-01-11-to-2027-01-11.csv");
    let text = fs::read_to_string(report).expect("was written");
    assert!(text.contains(",lan,lan,40,"), "{text}");
}
