//! Measures history with 60 days of simulated traffic, metrics and applications.
//!
//! Run it with `cargo run --release -p slothbar-storage --example history_benchmark`. It uses a
//! temporary folder and never touches your own history. Add `-- 365` to simulate a year, which takes a few minutes.

use std::error::Error;
use std::time::{Duration, Instant};

use slothbar_core::layout::Metric;
use slothbar_core::sample::{
    CpuSample, GpuDevice, GpuSample, InterfaceKind, InterfaceSample, MemorySample, NetworkSample,
    ProcessKey, ProcessSample, ProcessTable, ResolvedSelection,
};
use slothbar_core::usage::Retention;
use slothbar_core::{
    CounterStep, ObservationSink, Payload, Reading, SessionId, SourceId, Timestamp, Update,
};
use slothbar_storage::{History, Recorder, RecorderOptions};

const DAY: i64 = 86_400_000;
const ADAPTERS: usize = 3;
const PROCESSES: u32 = 250;

fn main() -> Result<(), Box<dyn Error>> {
    let days: i64 = std::env::args()
        .nth(1)
        .map_or(Ok(60), |days| days.parse())?;
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("history.db");
    let options = RecorderOptions {
        disk_health: false,
        retention: Retention::default(),
        applications: true,
        disk_use: true,
    };
    let mut recorder =
        Recorder::with_options(History::open(&path)?, SessionId(1), options, || None);

    // One measurement every 20 seconds gives the same rows as one per second.
    let (mut slowest, start) = (Duration::ZERO, Instant::now());
    let applications_from = (days - 7) * DAY;
    let mut at = 0;
    while at < days * DAY {
        let now = Timestamp {
            unix_millis: at,
            monotonic: Duration::from_millis(u64::try_from(at)?),
        };
        for payload in payloads(at, at >= applications_from) {
            let update = Update {
                topic: payload.topic(),
                at: now,
                took: Duration::ZERO,
                result: Ok(payload),
            };
            let before = Instant::now();
            recorder.observe(&update)?;
            slowest = slowest.max(before.elapsed());
        }
        at += 20_000;
    }
    recorder.flush()?;
    println!("{days} days recorded in {:.1?}", start.elapsed());
    println!("slowest single update, with write and maintenance: {slowest:.1?}");
    println!("database: {:.1} MB", recorder.size().database as f64 / 1e6);

    let history = History::open_read_only(&path)?;
    let end = days * DAY;
    let sources: Vec<_> = (0..ADAPTERS).map(source).collect();
    timed("totals for 30 days of minutes", || {
        history.traffic_totals(end - 30 * DAY, end).map(|_| ())
    })?;
    timed("totals for a year", || {
        history.traffic_totals(0, end).map(|_| ())
    })?;
    timed("processor chart for 24 hours", || {
        let from = end - DAY;
        history
            .metric_series(Metric::Cpu, from, end, 60_000)
            .map(|_| ())
    })?;
    timed("traffic chart for a year by day", || {
        history.traffic_series(&sources, 0, end, DAY).map(|_| ())
    })?;
    timed("applications at a past moment", || {
        history.activity_at(end - DAY).map(|_| ())
    })?;
    timed("integrity check", || history.check())?;
    timed("backup", || history.back_up())?;
    drop(recorder);
    timed("open with an integrity check", || {
        History::open_or_recover(&path).map(|_| ())
    })?;
    Ok(())
}

fn timed<E>(what: &str, mut work: impl FnMut() -> Result<(), E>) -> Result<(), E> {
    let mut times = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        work()?;
        times.push(start.elapsed());
    }
    times.sort_unstable();
    println!("{what}: {:.2?} (median of 5)", times[2]);
    Ok(())
}

fn source(index: usize) -> SourceId {
    SourceId::from_parts("net", &[&index.to_le_bytes()])
}

fn payloads(at: i64, applications: bool) -> Vec<Payload> {
    let wave = (at / 20_000 % 1000) as u64;
    let step = |amount| CounterStep::Delta {
        amount,
        elapsed: Duration::from_secs(20),
    };
    let interfaces = (0..ADAPTERS)
        .map(|index| InterfaceSample {
            id: source(index),
            name: format!("Adapter {index}"),
            kind: InterfaceKind::Ethernet,
            connected: Reading::Available(true),
            connected_since: Reading::unsupported(),
            received_total: 0,
            transmitted_total: 0,
            received: step(wave * 12_345),
            transmitted: step(wave * 1_234),
        })
        .collect();
    let percent = Reading::Available(wave as f32 / 10.0);
    let mut payloads: Vec<Payload> = vec![
        NetworkSample {
            interfaces,
            selection: ResolvedSelection::default(),
        }
        .into(),
        CpuSample {
            utilization: percent.clone(),
            ..CpuSample::default()
        }
        .into(),
        MemorySample {
            total: 1000,
            used: wave,
            ..MemorySample::default()
        }
        .into(),
        GpuSample {
            devices: vec![gpu(percent)],
        }
        .into(),
    ];
    if applications {
        let processes = (0..PROCESSES)
            .map(|pid| ProcessSample {
                key: ProcessKey { pid, start: 1 },
                name: format!("program-{pid}.exe").into(),
                cpu: Reading::Available(((u64::from(pid) * 7 + wave) % 100) as f32 / 100.0),
                memory: u64::from(pid) * 1_000_000,
                ..ProcessSample::default()
            })
            .collect();
        payloads.push(ProcessTable { processes }.into());
    }
    payloads
}

fn gpu(utilization: Reading<f32>) -> GpuDevice {
    GpuDevice {
        id: SourceId::from_parts("gpu", &[b"0"]),
        name: "Graphics".into(),
        class: Reading::unsupported(),
        utilization,
        engines: Vec::new(),
        dedicated_used: Reading::unsupported(),
        dedicated_total: Reading::unsupported(),
        shared_used: Reading::unsupported(),
        temperature_celsius: Reading::unsupported(),
        clock_mhz: Reading::unsupported(),
        power_watts: Reading::unsupported(),
        fan_rpm: Reading::unsupported(),
    }
}
