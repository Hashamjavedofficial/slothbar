//! A computer with made-up readings, for tests of the views.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use egui_kittest::Harness;
use jiff::tz::TimeZone;
use slothbar_analytics::calendar::{Calendar, Period};
use slothbar_analytics::quota::PlanStatus;
use slothbar_analytics::usage::{Coverage, RangeUsage, Usage};
use slothbar_analytics::view::{
    ConnectionHistory, DiskUse, NoActivity, PastActivity, ProgramUse, StorageView, UsageView,
};
use slothbar_core::activity::ActivityLog;
use slothbar_core::counter::CounterStep;
use slothbar_core::disk::{DiskAttribute, DiskHealth, DiskHealthSample, DiskInterface, DiskKind};
use slothbar_core::layout::{Metric, Placement};
use slothbar_core::reading::{Reading, Unavailable, UnavailableKind};
use slothbar_core::sample::{
    AdapterAddress, AdapterDetails, AdapterDetailsSample, Battery, BatterySample, Connection,
    ConnectionState, ConnectionTable, CoreKind, CpuSample, DiskActivity, DiskActivitySample,
    GpuClass, GpuDevice, GpuEngine, GpuEngineKind, GpuSample, InterfaceKind, InterfaceSample,
    LinkSpeed, LogicalCpu, MemoryPressure, MemorySample, NetworkSample, Outage, OutageEnd,
    ProcessGpu, ProcessGpuTable, ProcessKey, ProcessNetwork, ProcessNetworkTable, ProcessSample,
    ProcessTable, PublicAddressSample, QualitySample, ResolvedSelection, Sensor, SensorKind,
    SensorSample, StorageCapacitySample, TargetQuality, TcpState, TransferRate, TransportProtocol,
    Volume,
};
use slothbar_core::settings::Settings;
use slothbar_core::source::SourceId;
use slothbar_core::speed::{SpeedTestResult, SpeedTestStatus, SpeedTestTrigger};
use slothbar_core::usage::{Cycle, DataPlan, Weekday};
use slothbar_core::{ObservationSink, Payload, Snapshot, Timestamp, Topic, Update};
use slothbar_theme::{Density, Mode};

use crate::records::{Answers, Deletion, Forget, Periods, Question, Reply};
use crate::{Action, Host, MainWindow, View};

const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;
/// 2026-03-02 14:32:07 UTC.
const NOW: i64 = 1_772_461_927_000;
/// How long the computer has been watched, in seconds.
const WATCHED: u32 = 900;

/// The window with everything it reads. Settings that the user changes are applied, as in the
/// application, and every action is kept.
pub struct Desk {
    pub window: MainWindow,
    pub settings: Settings,
    pub snapshot: Snapshot,
    pub activity: ActivityLog,
    pub host: Host,
    pub mode: Mode,
    pub records: Answers,
    /// What the application would know from saved history. `None` if nothing can be saved.
    pub usage: Option<UsageView>,
    pub speed_test: SpeedTestStatus,
    pub actions: Vec<Action>,
}

impl Desk {
    /// A gaming laptop on which everything can be measured.
    pub fn new() -> Self {
        let mut settings = Settings {
            onboarded: true,
            application_history: true,
            ..Settings::default()
        };
        settings.normalize();
        let activity = ActivityLog::default();
        let mut snapshot = Snapshot::default();
        let mut recorder = activity.recorder();
        for second in (0..=WATCHED).step_by(3) {
            for payload in processes(second) {
                let update = update(second, Ok(payload));
                recorder.observe(&update).expect("the record is in memory");
                snapshot.apply(&update);
            }
        }
        for payload in [
            Payload::Cpu(Arc::new(cpu())),
            Payload::Memory(Arc::new(memory())),
            Payload::Gpu(Arc::new(gpu())),
            Payload::Network(Arc::new(network())),
            Payload::AdapterDetails(Arc::new(adapters())),
            Payload::DiskActivity(Arc::new(disks())),
            Payload::DiskHealth(Arc::new(disk_health())),
            Payload::StorageCapacity(Arc::new(volumes())),
            Payload::Sensors(Arc::new(sensors())),
            Payload::Battery(Arc::new(battery())),
            Payload::Connections(Arc::new(connections())),
            Payload::Quality(Arc::new(quality())),
            Payload::PublicAddress(Arc::new(PublicAddressSample {
                v4: ok([203, 0, 113, 7].into()),
                v6: Reading::unsupported(),
                checked_at: Some(NOW - 600_000),
                change: None,
            })),
        ] {
            snapshot.apply(&update(WATCHED, Ok(payload)));
        }
        Self {
            window: MainWindow::new(&settings),
            settings,
            snapshot,
            activity,
            host: host(),
            mode: Mode::Light,
            records: records(),
            usage: Some(UsageView {
                updated_at: NOW - 30_000,
                storage: StorageView {
                    database: 38_400_000,
                    copies: 71_000_000,
                    backed_up_at: Some(NOW - 9 * 3_600_000),
                },
                ..UsageView::default()
            }),
            speed_test: SpeedTestStatus::default(),
            actions: Vec::new(),
        }
    }

    /// The same computer before the first measurement.
    pub fn starting() -> Self {
        Self {
            snapshot: Snapshot::default(),
            activity: ActivityLog::default(),
            usage: None,
            ..Self::new()
        }
    }

    /// The same readings in a new window.
    pub fn copy(&self) -> Self {
        Self {
            window: MainWindow::new(&self.settings),
            settings: self.settings.clone(),
            snapshot: self.snapshot.clone(),
            activity: self.activity.clone(),
            host: self.host.clone(),
            mode: self.mode,
            records: self.records.clone(),
            usage: self.usage.clone(),
            speed_test: self.speed_test.clone(),
            actions: Vec::new(),
        }
    }

    /// Makes a topic fail.
    pub fn fail(&mut self, topic: Topic, reason: Unavailable) {
        self.snapshot.apply(&Update {
            topic,
            ..update(WATCHED, Err(reason))
        });
    }

    /// Calls `content` with what the views may read.
    pub fn view<R>(&self, content: impl FnOnce(&View<'_>) -> R) -> R {
        let empty = self.snapshot.sequence == 0;
        let history = |metric, since: Timestamp| {
            if empty {
                Vec::new()
            } else {
                points(metric, since)
            }
        };
        content(&View {
            snapshot: &self.snapshot,
            now: at(WATCHED),
            settings: &self.settings,
            palette: self.mode.palette(),
            history: &history,
            history_version: 0,
            activity: &self.activity,
            host: &self.host,
            records: &self.records,
            usage: self.usage.as_ref(),
            speed_test: &self.speed_test,
        })
    }

    /// Answers what the window asks from saved history.
    fn look_up(&mut self) {
        let calendar = calendar();
        for question in self.window.questions(&self.settings) {
            if self.records.get(&question).is_some() {
                continue;
            }
            let answer = if self.usage.is_some() {
                Ok(reply(&question))
            } else {
                Err("Nothing is being saved".to_owned())
            };
            self.records.0.push((question, answer));
        }
        if let Some(usage) = &mut self.usage {
            let status = |plan: &DataPlan| {
                let period = calendar.period(&plan.cycle, NOW);
                let used = used(&period);
                let (usage, coverage) = (used.usage, used.coverage);
                PlanStatus::new(plan, &calendar, period, usage, coverage, NOW)
            };
            usage.plans = self.settings.usage.plans.iter().map(status).collect();
        }
    }

    /// Draws the window once and does what the application would do.
    pub fn frame(&mut self, ui: &mut egui::Ui) {
        self.look_up();
        let mut window = std::mem::take(&mut self.window);
        let actions = self.view(|view| window.show(ui, view));
        self.window = window;
        for action in actions {
            match &action {
                Action::Change(settings) => self.settings = (**settings).clone(),
                Action::SetPaused(paused) => self.host.paused = *paused,
                _ => {}
            }
            self.actions.push(action);
        }
    }

    /// A window of this size that shows the desk.
    pub fn harness(self, size: [f32; 2]) -> Harness<'static, Self> {
        let mode = self.mode;
        Harness::builder()
            .with_size(size)
            .with_context_setup(move |context| {
                slothbar_theme::install_fonts(context);
                slothbar_theme::apply(context, mode, Density::default(), true);
            })
            .build_ui_state(|ui, desk: &mut Self| desk.frame(ui), self)
    }
}

fn update(second: u32, result: Result<Payload, Unavailable>) -> Update {
    Update {
        topic: result.as_ref().map_or(Topic::Cpu, Payload::topic),
        at: at(second),
        took: Duration::from_millis(2),
        result,
    }
}

/// The moment `second` seconds after the start.
pub fn at(second: u32) -> Timestamp {
    Timestamp {
        unix_millis: NOW - 1000 * i64::from(WATCHED - second),
        monotonic: Duration::from_secs(u64::from(second)),
    }
}

/// A curve between 0 and 1 that looks like a busy computer and is the same on every run.
fn curve(second: f64, seed: f64) -> f64 {
    let slow = (second / 47.0 + seed).sin() * 0.22;
    let quick = (second / 5.3 + seed * 3.0).sin() * 0.09;
    let burst = if (second / 60.0 + seed).fract() < 0.12 {
        0.3
    } else {
        0.0
    };
    (0.36 + slow + quick + burst).clamp(0.01, 1.0)
}

fn points(metric: Metric, since: Timestamp) -> crate::Points {
    let (seed, scale) = match metric {
        Metric::Cpu => (0.0, 80.0),
        Metric::Gpu => (0.7, 95.0),
        Metric::Memory => (1.9, 40.0),
        Metric::Download => (0.2, 5.0e6),
        Metric::Upload => (2.6, 0.9e6),
        Metric::Disk => (3.4, 9.0e7),
        Metric::Temperature => (0.1, 80.0),
        Metric::Battery => (4.0, 90.0),
        Metric::Latency => (5.0, 30.0),
        Metric::Quota | Metric::Clock => return Vec::new(),
    };
    (0..=WATCHED)
        .map(|second| (at(second), scale * curve(f64::from(second), seed)))
        .filter(|(at, _)| at.monotonic >= since.monotonic)
        .collect()
}

fn host() -> Host {
    Host {
        version: "0.1.0".to_owned(),
        time_zone: TimeZone::UTC,
        topics: Topic::ALL.iter().copied().collect::<BTreeSet<_>>(),
        unavailable_placements: vec![(
            Placement::SecondaryMonitor,
            "Only one monitor is connected.".to_owned(),
        )],
        secondary_monitors: Vec::new(),
        autostart: Reading::Available(false),
        shortcuts: Ok(Vec::new()),
        inspector: true,
        paused: false,
        data_folder: Some("/data/slothbar".to_owned()),
        notices: Vec::new(),
    }
}

fn calendar() -> Calendar {
    Calendar::new(TimeZone::UTC, Weekday::Monday)
}

/// Made-up traffic since 100 days ago, with a day on which nothing was measured.
fn used(period: &Period) -> RangeUsage {
    const DAY: i64 = 86_400_000;
    let mut usage = Usage::default();
    let (mut elapsed, mut measured) = (0, 0);
    for day in calendar().split(period, &Cycle::Day) {
        let end = day.range.end().min(NOW);
        let length = (end - day.range.start()).max(0);
        elapsed += length;
        let ago = (NOW - day.range.start()) / DAY;
        if length == 0 || ago > 100 || ago == 9 {
            continue;
        }
        measured += length * 7 / 10;
        let busy = curve(ago as f64 * 60.0, 0.4) * length as f64 / DAY as f64;
        usage += Usage {
            received: (busy * 14e9) as u64,
            transmitted: (busy * 2.6e9) as u64,
            observed: millis(length * 7 / 10),
            peak_received: Some(31e6 + busy * 4e6),
            peak_transmitted: Some(5.1e6),
            uncertain: 0,
        };
    }
    let off = measured * 2 / 7;
    RangeUsage {
        range: period.range,
        usage,
        coverage: Coverage {
            elapsed: millis(elapsed),
            measured: millis(measured),
            off: millis(off),
        },
    }
}

fn millis(value: i64) -> Duration {
    Duration::from_millis(u64::try_from(value).expect("not negative"))
}

fn reply(question: &Question) -> Reply {
    let calendar = calendar();
    match question {
        Question::Periods { cycle, count, .. } => {
            let mut parts = Vec::new();
            let mut period = calendar.period(cycle, NOW);
            for _ in 0..*count {
                parts.push((period, used(&period)));
                period = calendar.previous(cycle, &period);
            }
            parts.reverse();
            Reply::Usage(Periods { whole: None, parts })
        }
        Question::Dates {
            first_day,
            last_day,
            ..
        } => {
            let whole = calendar.days(*first_day, *last_day).expect("in order");
            let parts = calendar.split(&whole, &Cycle::Day);
            Reply::Usage(Periods {
                whole: Some((whole, used(&whole))),
                parts: parts.iter().map(|day| (*day, used(day))).collect(),
            })
        }
        Question::Connection(range) => Reply::Connection(ConnectionHistory {
            checked: millis((range.end().min(NOW) - range.start()).max(0) / 2),
            down: Duration::from_secs(252),
            outages: vec![Outage {
                started_at: NOW - 7_200_000,
                until: NOW - 6_948_000,
                cause: ConnectionState::GatewayUnreachable,
                end: OutageEnd::Recovered,
            }],
        }),
        Question::SpeedTests => Reply::SpeedTests(
            (0..9)
                .map(|test| SpeedTestResult {
                    finished_at: NOW - (9 - test) * 39 * 3_600_000,
                    trigger: SpeedTestTrigger::Scheduled,
                    server: "speed.example.com".to_owned(),
                    download: ok(88e6 + 9e6 * curve(test as f64 * 31.0, 0.2)),
                    upload: ok(18e6 + 3e6 * curve(test as f64 * 17.0, 0.7)),
                    latency_millis: ok(12.0 + test as f64),
                    received: 131_000_000,
                    transmitted: 24_000_000,
                    limited: test == 4,
                })
                .collect(),
        ),
        Question::Activity(_) => Reply::Activity(PastActivity::Unknown(NoActivity::ComputerOff)),
        Question::DiskHistory => Reply::DiskHistory(slothbar_core::disk::DiskHistory {
            days: disk_health().disks[0].daily(NOW).into_iter().collect(),
            changes: vec![],
        }),
        Question::DiskUse(_) => Reply::DiskUse(DiskUse {
            programs: PROCESSES
                .iter()
                .zip(1..)
                .map(|((name, ..), place)| ProgramUse {
                    name: (*name).to_owned(),
                    read: 9_000_000_000 / place,
                    written: 2_000_000_000 / place,
                })
                .collect(),
            recorded: Duration::from_secs(11_520),
        }),
        Question::Deletion(_) => Reply::Deletion(Deletion::default()),
    }
}

fn records() -> Answers {
    let deletion = |what, deletion| (Question::Deletion(what), Ok(Reply::Deletion(deletion)));
    Answers(vec![
        deletion(
            Forget::Applications,
            Deletion {
                applications: 48_210,
                ..Deletion::default()
            },
        ),
        deletion(
            Forget::Everything,
            Deletion {
                traffic_bytes: 412_000_000_000,
                entries: 96_400,
                applications: 48_210,
            },
        ),
    ])
}

fn ok<T>(value: T) -> Reading<T> {
    Reading::Available(value)
}

fn cpu() -> CpuSample {
    CpuSample {
        model: ok("Example Core 7, 16 threads".to_owned()),
        physical_cores: ok(10),
        utilization: ok(23.4),
        logical: (0..16_u8)
            .map(|core| LogicalCpu {
                utilization: ok(f32::from(core * 5 % 60) + 4.0),
                frequency_mhz: ok(2_400 + 100 * u64::from(core)),
                kind: ok(if core < 12 {
                    CoreKind::Performance
                } else {
                    CoreKind::Efficiency
                }),
            })
            .collect(),
        temperature_celsius: ok(71.0),
        power_watts: ok(38.2),
        load_average: Reading::unsupported(),
        uptime_seconds: 22_320,
    }
}

fn memory() -> MemorySample {
    MemorySample {
        installed: ok(16 * GIB),
        total: 15 * GIB + 700 * MIB,
        used: 9 * GIB + 512 * MIB,
        available: 6 * GIB + 188 * MIB,
        cached: ok(4 * GIB),
        compressed: ok(310 * MIB),
        swap_total: 4 * GIB,
        swap_used: 700 * MIB,
        pressure: ok(MemoryPressure::Normal),
    }
}

fn gpu() -> GpuSample {
    let engine = |kind, utilization| GpuEngine {
        kind,
        utilization: ok(utilization),
    };
    GpuSample {
        devices: vec![
            GpuDevice {
                id: SourceId::new("gpu-dedicated"),
                name: "Example Graphics 4060 Laptop".to_owned(),
                class: ok(GpuClass::Dedicated),
                utilization: ok(64.0),
                engines: vec![
                    engine(GpuEngineKind::ThreeD, 64.0),
                    engine(GpuEngineKind::VideoDecode, 12.0),
                    engine(GpuEngineKind::Copy, 3.0),
                ],
                dedicated_used: ok(3 * GIB + 200 * MIB),
                dedicated_total: ok(8 * GIB),
                shared_used: ok(210 * MIB),
                temperature_celsius: ok(66.0),
                clock_mhz: ok(2_370),
                power_watts: ok(74.0),
                fan_rpm: Reading::Unavailable(
                    Unavailable::new(UnavailableKind::Unsupported)
                        .with_detail("The driver does not report fan speed"),
                ),
            },
            GpuDevice {
                id: SourceId::new("gpu-integrated"),
                name: "Example Integrated Graphics".to_owned(),
                class: ok(GpuClass::Integrated),
                utilization: ok(4.0),
                engines: vec![engine(GpuEngineKind::ThreeD, 4.0)],
                dedicated_used: Reading::unsupported(),
                dedicated_total: Reading::unsupported(),
                shared_used: ok(420 * MIB),
                temperature_celsius: Reading::unsupported(),
                clock_mhz: Reading::unsupported(),
                power_watts: Reading::unsupported(),
                fan_rpm: Reading::unsupported(),
            },
        ],
    }
}

fn network() -> NetworkSample {
    let step = |amount| CounterStep::Delta {
        amount,
        elapsed: Duration::from_secs(1),
    };
    let interface = |id: &str, name: &str, kind, connected, down, up| InterfaceSample {
        id: SourceId::new(id),
        name: name.to_owned(),
        kind,
        connected: ok(connected),
        connected_since: ok(NOW - 11_520_000),
        received_total: 18 * GIB,
        transmitted_total: 2 * GIB,
        received: step(down),
        transmitted: step(up),
    };
    NetworkSample {
        interfaces: vec![
            interface(
                "wifi",
                "Wi-Fi",
                InterfaceKind::WiFi,
                true,
                1_250_000,
                87_500,
            ),
            interface("ethernet", "Ethernet", InterfaceKind::Ethernet, false, 0, 0),
            interface("vpn", "Work VPN", InterfaceKind::Vpn, true, 41_000, 6_000),
        ],
        selection: ResolvedSelection {
            ids: vec![SourceId::new("wifi")],
            explanation: "Wi-Fi carries the default route.".to_owned(),
        },
    }
}

/// Addresses from the ranges that are reserved for documentation.
fn adapters() -> AdapterDetailsSample {
    AdapterDetailsSample {
        adapters: vec![AdapterDetails {
            id: SourceId::new("wifi"),
            name: "Wi-Fi".to_owned(),
            description: ok("Example Wireless 6E".to_owned()),
            kind: InterfaceKind::WiFi,
            connected: ok(true),
            addresses: ok(vec![AdapterAddress {
                address: [192, 0, 2, 24].into(),
                prefix: 24,
            }]),
            gateways: ok(vec![[192, 0, 2, 1].into()]),
            link_speed: ok(LinkSpeed {
                receive: 1_200_000_000,
                transmit: 960_000_000,
            }),
            wifi_signal_percent: ok(82),
            wifi_name: ok("Example Home".to_owned()),
        }],
        dns_servers: ok(vec![[192, 0, 2, 53].into()]),
    }
}

fn disks() -> DiskActivitySample {
    DiskActivitySample {
        devices: vec![DiskActivity {
            id: SourceId::new("disk"),
            name: "Example NVMe".to_owned(),
            read_rate: ok(4.2e7),
            write_rate: ok(3.1e6),
            read_ops: ok(610.0),
            write_ops: ok(45.0),
            busy_percent: ok(11.0),
        }],
    }
}

fn disk_health() -> DiskHealthSample {
    DiskHealthSample {
        disks: vec![DiskHealth {
            id: SourceId::new("disk"),
            name: "Example NVMe".to_owned(),
            kind: DiskKind::Ssd,
            interface: ok(DiskInterface::Nvme),
            firmware: ok("1B2QEXM7".to_owned()),
            serial: ok("EXAMPLE-SERIAL".to_owned()),
            capacity: ok(1_000_204_886_016),
            volumes: vec!["C:".to_owned(), "D:".to_owned()],
            life_left_percent: ok(94),
            written_bytes: ok(21_400_000_000_000),
            read_bytes: ok(35_900_000_000_000),
            temperature_celsius: ok(44.0),
            temperature_limit_celsius: ok(82.0),
            power_on_hours: ok(3_120),
            power_cycles: ok(842),
            unsafe_shutdowns: ok(17),
            spare_percent: ok(100),
            spare_threshold_percent: ok(10),
            media_errors: ok(0),
            warnings: ok(Vec::new()),
            attributes: vec![DiskAttribute {
                id: None,
                name: "Controller busy time in minutes".to_owned(),
                value: None,
                worst: None,
                threshold: None,
                raw: Some(2_210),
            }],
            ..DiskHealth::default()
        }],
    }
}

fn volumes() -> StorageCapacitySample {
    let volume = |mount: &str, total, available| Volume {
        id: SourceId::new(mount),
        mount: mount.to_owned(),
        total,
        available,
    };
    StorageCapacitySample {
        volumes: vec![
            volume("C:", 476 * GIB, 71 * GIB),
            volume("D:", 931 * GIB, 402 * GIB),
        ],
    }
}

fn sensors() -> SensorSample {
    SensorSample {
        sensors: vec![
            Sensor {
                id: SourceId::new("fan"),
                label: "Processor fan".to_owned(),
                kind: SensorKind::FanSpeed,
                value: ok(2_810.0),
            },
            Sensor {
                id: SourceId::new("disk-temperature"),
                label: "Drive".to_owned(),
                kind: SensorKind::Temperature,
                value: ok(44.0),
            },
        ],
    }
}

fn battery() -> BatterySample {
    BatterySample {
        batteries: vec![Battery {
            id: SourceId::new("battery"),
            name: "Battery".to_owned(),
            charge_percent: ok(76.0),
            charging: ok(false),
            power_watts: ok(21.5),
            remaining_seconds: ok(9_300),
            health_percent: ok(91.0),
            cycles: Reading::unsupported(),
            full_capacity_wh: ok(64.0),
            design_capacity_wh: ok(70.0),
        }],
    }
}

/// Identity of an example process.
pub fn process(index: usize) -> ProcessKey {
    ProcessKey {
        pid: 1_000 + u32::try_from(index).expect("few processes"),
        start: 5_000,
    }
}

/// Name, share of the processor and memory in MiB.
const PROCESSES: [(&str, f64, u64); 9] = [
    ("game.exe", 22.0, 4_100),
    ("browser.exe", 9.0, 1_240),
    ("editor.exe", 6.0, 890),
    ("rust-analyzer.exe", 14.0, 2_050),
    ("music.exe", 1.2, 260),
    ("explorer.exe", 0.6, 180),
    ("chat.exe", 0.9, 410),
    ("sync.exe", 0.3, 95),
    ("slothbar.exe", 0.2, 48),
];

/// Tables in the order in which the recorder joins them.
fn processes(second: u32) -> [Payload; 3] {
    let share = |index: usize| curve(f64::from(second), index as f64) * 2.0;
    let gpu = ProcessGpu {
        process: process(0),
        device: SourceId::new("gpu-dedicated"),
        engine: GpuEngineKind::ThreeD,
        utilization: ok(61.0),
        dedicated_memory: ok(2_900 * MIB),
        shared_memory: ok(120 * MIB),
    };
    let network = |index: usize, received: f64| ProcessNetwork {
        process: process(index),
        rate: ok(TransferRate {
            received: received * share(index),
            transmitted: 12_000.0,
        }),
        received: ok(420 * MIB),
        transmitted: ok(9 * MIB),
        connections: ok(4),
    };
    let table = PROCESSES
        .iter()
        .enumerate()
        .map(|(index, (name, cpu, memory))| ProcessSample {
            key: process(index),
            started_at: Some(5_000),
            parent_pid: None,
            name: Arc::from(*name),
            cpu: ok((cpu * share(index)) as f32),
            memory: memory * MIB,
            private_memory: Reading::unsupported(),
            role: Reading::unsupported(),
            threads: ok(24),
            disk_read_rate: ok(1.0e4 * share(index)),
            disk_write_rate: ok(2.0e3),
            disk_read_total: ok(310 * MIB),
            disk_write_total: ok(45 * MIB),
        })
        .collect();
    [
        Payload::ProcessGpu(Arc::new(ProcessGpuTable { entries: vec![gpu] })),
        Payload::ProcessNetwork(Arc::new(ProcessNetworkTable {
            entries: vec![network(1, 9.0e5), network(4, 4.0e4)],
            unattributed: Reading::unsupported(),
            unattributed_connections: 0,
            dropped_events: 0,
        })),
        Payload::Processes(Arc::new(ProcessTable { processes: table })),
    ]
}

fn connections() -> ConnectionTable {
    ConnectionTable {
        connections: vec![Connection {
            process: Some(process(1)),
            protocol: TransportProtocol::Tcp,
            local: ([192, 0, 2, 24], 50_123).into(),
            remote: Some(([198, 51, 100, 7], 443).into()),
            state: Some(TcpState::Established),
        }],
    }
}

fn quality() -> QualitySample {
    QualitySample {
        latency_millis: ok(14.2),
        jitter_millis: ok(1.6),
        loss_percent: ok(0.0),
        dns_millis: ok(11.0),
        gateway_millis: ok(2.1),
        state: ConnectionState::Online,
        explanation: "Every server answers.".to_owned(),
        state_since: NOW - 7_200_000,
        up_since: Some(NOW - 7_200_000),
        targets: vec![TargetQuality {
            target: "192.0.2.80".to_owned(),
            latency_millis: ok(14.2),
            loss_percent: ok(0.0),
        }],
        outages: Vec::new(),
    }
}
