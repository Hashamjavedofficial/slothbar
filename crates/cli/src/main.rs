//! Headless access to the same engine the desktop application uses.

use std::collections::BTreeSet;
use std::error::Error;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use clap::{Args, Parser, Subcommand, ValueEnum};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use slothbar_analytics::calendar::Calendar;
use slothbar_analytics::view::{StorageView, UsageView};
use slothbar_core::settings::{ProbeTarget, Settings, SpeedTestServer};
use slothbar_core::usage::{PlanScope, ReportFormat};
use slothbar_core::{Clock, Engine, Reading, Snapshot, SystemClock, Topic, UnavailableKind};
use slothbar_network::{AppTraffic, AppTrafficStatus, Shared, SpeedTester};
use slothbar_storage::{History, data_directory, load_settings};
use slothbar_usage::UsageQueries;

/// Read measurements without a window. Output is JSON.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show which measurements work on this computer.
    Capabilities,
    /// List network adapters and which ones automatic selection chose.
    Adapters,
    /// Show addresses, gateways, link speed and Wi-Fi signal of each adapter.
    AdapterDetails {
        /// Include the name of the Wi-Fi network, which can reveal where the computer is.
        #[arg(long)]
        wifi_name: bool,
    },
    /// Show the address that other computers see. This asks an internet service.
    PublicAddress,
    /// Measure the speed of the internet connection. This can transfer several hundred megabytes.
    SpeedTest(SpeedTestArguments),
    /// List open network connections and the processes that own them.
    Connections,
    /// Show the network speed of each application. Windows asks for administrator rights, which
    /// only a small helper gets, and only until this command ends.
    AppTraffic {
        /// Seconds to measure.
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..))]
        seconds: u64,
    },
    /// Check the internet connection. This contacts the targets and your name server.
    Quality {
        /// An address to ping, or `address:port` for a TCP connection. Can be repeated.
        #[arg(long = "target")]
        targets: Vec<ProbeTarget>,
        /// Checks to make. Two are needed to confirm a failure.
        #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u64).range(1..))]
        count: u64,
    },
    /// Take one complete sample.
    Sample {
        /// Topics to measure. Defaults to everything that is not about single processes.
        #[arg(value_enum)]
        topics: Vec<TopicName>,
    },
    /// Print a snapshot per line until interrupted.
    Stream {
        /// Topics to measure. Defaults to everything that is not about single processes.
        #[arg(value_enum)]
        topics: Vec<TopicName>,
        /// Stop after this many lines.
        #[arg(long)]
        count: Option<u64>,
        /// Seconds between lines.
        #[arg(long, default_value_t = 1.0, value_parser = seconds)]
        interval: f64,
    },
    /// Show recorded data usage and the state of your data plans.
    Usage,
    /// Read health, verdicts and device attributes. Serial numbers are omitted.
    DiskHealth,
    /// Daily health and error counts for all disks. Defaults to the last 90 days.
    DiskHistory {
        /// First local day to include.
        from: Option<Date>,
        /// Last local day to include.
        to: Option<Date>,
    },
    /// Show what each program read from and wrote to disks. SlothBar must be set to track this.
    DiskUsage {
        /// The first day, such as 2027-01-01. Today if not given.
        from: Option<Date>,
        /// The last day. Today if not given.
        to: Option<Date>,
    },
    /// Print a usage report with one entry per day.
    Report {
        /// The first day, such as 2027-01-01.
        from: Date,
        /// The last day.
        to: Date,
        /// The file format.
        #[arg(long, value_enum, default_value = "csv")]
        format: FormatName,
    },
    /// Check the history database for damage and show its size.
    History,
}

#[derive(Clone, Copy, ValueEnum)]
enum FormatName {
    Csv,
    Json,
    Pdf,
}

impl From<FormatName> for ReportFormat {
    fn from(name: FormatName) -> Self {
        match name {
            FormatName::Csv => Self::Csv,
            FormatName::Json => Self::Json,
            FormatName::Pdf => Self::Pdf,
        }
    }
}

#[derive(Args)]
struct SpeedTestArguments {
    #[command(flatten)]
    server: ServerChoice,
    /// The most data to transfer, in megabytes.
    #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u32).range(10..=10_000))]
    limit: u32,
}

#[derive(Args)]
#[group(required = true, multiple = false)]
struct ServerChoice {
    /// Use the nearest server of Measurement Lab, a public research project. It publishes every
    /// result together with your public IP address: <https://www.measurementlab.net/privacy/>.
    #[arg(long)]
    mlab: bool,
    /// Use a LibreSpeed server, such as https://speed.example.com/.
    #[arg(long, value_name = "ADDRESS")]
    librespeed: Option<String>,
}

#[derive(Clone, Copy, ValueEnum)]
enum TopicName {
    Cpu,
    Memory,
    Network,
    Gpu,
    Disk,
    DiskHealth,
    Storage,
    Sensors,
    Battery,
    Processes,
    ProcessGpu,
}

impl From<TopicName> for Topic {
    fn from(name: TopicName) -> Self {
        match name {
            TopicName::Cpu => Self::Cpu,
            TopicName::Memory => Self::Memory,
            TopicName::Network => Self::Network,
            TopicName::Gpu => Self::Gpu,
            TopicName::Disk => Self::DiskActivity,
            TopicName::DiskHealth => Self::DiskHealth,
            TopicName::Storage => Self::StorageCapacity,
            TopicName::Sensors => Self::Sensors,
            TopicName::Battery => Self::Battery,
            TopicName::Processes => Self::Processes,
            TopicName::ProcessGpu => Self::ProcessGpu,
        }
    }
}

fn seconds(text: &str) -> Result<f64, String> {
    match text.parse::<f64>() {
        Ok(value) if (0.25..=3600.0).contains(&value) => Ok(value),
        _ => Err("must be a number of seconds from 0.25 to 3600".to_owned()),
    }
}

fn main() -> ExitCode {
    match run(Arguments::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        // The reader went away, as `head` does.
        Err(error)
            if error
                .downcast_ref::<io::Error>()
                .is_some_and(|error| error.kind() == io::ErrorKind::BrokenPipe) =>
        {
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("slothbar-cli: {error}");
            ExitCode::FAILURE
        }
    }
}

fn topics(names: &[TopicName]) -> BTreeSet<Topic> {
    if names.is_empty() {
        [
            Topic::Cpu,
            Topic::Memory,
            Topic::Network,
            Topic::Gpu,
            Topic::DiskActivity,
            Topic::DiskHealth,
            Topic::StorageCapacity,
            Topic::Sensors,
            Topic::Battery,
        ]
        .into()
    } else {
        names.iter().map(|name| Topic::from(*name)).collect()
    }
}

fn run(command: Command) -> Result<(), Box<dyn Error>> {
    if matches!(
        command,
        Command::Usage
            | Command::DiskHistory { .. }
            | Command::DiskUsage { .. }
            | Command::Report { .. }
            | Command::History
    ) {
        return run_history(&command);
    }
    measure(command)
}

/// Reads recorded history. It never changes the database, so the application can run meanwhile.
fn run_history(command: &Command) -> Result<(), Box<dyn Error>> {
    let folder = data_directory().ok_or("no home folder was found")?;
    let path = folder.join("history.db");
    if !path.exists() {
        return Err("there is no history yet".into());
    }
    let settings = load_settings(&folder.join("settings.toml"))?;
    let system = TimeZone::try_system().unwrap_or(TimeZone::UTC);
    let (calendar, zone_problem) = Calendar::from_settings(&settings.usage, system);
    let queries = UsageQueries::new(History::open_read_only(&path)?, calendar);
    let now = SystemClock::new().now().unix_millis;
    let mut output = io::stdout().lock();
    match command {
        Command::Report { from, to, format } => {
            let period = queries
                .calendar()
                .days(*from, *to)
                .ok_or("the last day is before the first")?;
            let report = queries.report("All adapters", &PlanScope::Automatic, period, now)?;
            output.write_all(&report.export((*format).into(), settings.units))?;
        }
        Command::DiskHistory { from, to } => {
            let to = to.unwrap_or_else(|| queries.calendar().day_of(now));
            let from = match from {
                Some(day) => *day,
                None => to.checked_sub(jiff::Span::new().days(89))?,
            };
            let period = queries
                .calendar()
                .days(from, to)
                .ok_or("the last day is before the first")?;
            let history = queries
                .history()
                .disk_history(period.range.start(), period.range.end())?;
            writeln!(output, "{}", serde_json::to_string_pretty(&history)?)?;
        }
        Command::DiskUsage { from, to } => {
            let today = queries.calendar().day_of(now);
            let to = to.unwrap_or(today);
            let period = queries
                .calendar()
                .days(from.unwrap_or(to), to)
                .ok_or("the last day is before the first")?;
            let used = queries.disk_use(period.range)?;
            writeln!(output, "{}", serde_json::to_string_pretty(&used)?)?;
        }
        Command::History => {
            queries.history().check()?;
            writeln!(
                output,
                "{}",
                serde_json::to_string_pretty(&storage(&queries))?
            )?;
        }
        _ => {
            let mut problems = settings.usage.problems();
            problems.extend(zone_problem);
            let plans = settings.usage.plans.iter();
            let view = UsageView {
                updated_at: now,
                time_zone: queries.calendar().zone_name(),
                periods: queries.periods(now)?,
                plans: plans
                    .map(|plan| queries.plan_status(plan, now))
                    .collect::<Result<_, _>>()?,
                storage: storage(&queries),
                problems,
            };
            writeln!(output, "{}", serde_json::to_string_pretty(&view)?)?;
        }
    }
    Ok(())
}

fn storage(queries: &UsageQueries) -> StorageView {
    let history = queries.history();
    let size = history.size();
    StorageView {
        database: size.database,
        copies: size.copies,
        backed_up_at: history.backed_up_at(),
    }
}

/// The user's settings, so that a command contacts the services that they chose and no others.
fn saved_settings() -> Result<Settings, Box<dyn Error>> {
    Ok(match data_directory() {
        Some(folder) => load_settings(&folder.join("settings.toml"))?,
        None => Settings::default(),
    })
}

fn measure(command: Command) -> Result<(), Box<dyn Error>> {
    let mut settings = Settings::default();
    match &command {
        Command::SpeedTest(arguments) => return speed_test(arguments),
        Command::Quality { targets, .. } => {
            settings.quality = saved_settings()?.quality;
            settings.quality.enabled = true;
            if !targets.is_empty() {
                settings.quality.targets = targets.iter().map(ToString::to_string).collect();
            }
        }
        Command::PublicAddress => {
            settings.public_address = saved_settings()?.public_address;
            settings.public_address.enabled = true;
        }
        Command::AdapterDetails { wifi_name } => settings.wifi_name = *wifi_name,
        _ => {}
    }
    let network = Shared::default();
    network.set(&settings);
    let (changed, changes) = mpsc::sync_channel(1);
    let engine = Engine::builder()
        .collectors(slothbar_collectors::all())
        .collectors(slothbar_hardware::all())
        .collectors(slothbar_network::all(&network))
        .on_battery(slothbar_hardware::on_battery)
        .on_change(move || {
            // A full channel already has a wakeup waiting.
            let _ = changed.try_send(());
        })
        .start()?;
    let wait = |wanted: &BTreeSet<Topic>| {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !complete(&engine.snapshot(), wanted) && Instant::now() < deadline {
            let _ = changes.recv_timeout(Duration::from_millis(100));
        }
        engine.snapshot()
    };
    let mut output = io::stdout().lock();

    match command {
        Command::Capabilities => {
            let wanted = topics(&[]).into_iter().chain([Topic::Processes]).collect();
            let _guards: Vec<_> = Topic::ALL
                .iter()
                .map(|topic| engine.request(*topic))
                .collect();
            let snapshot = wait(&wanted);
            for topic in Topic::ALL {
                let state = topic_state(&snapshot, *topic);
                writeln!(
                    output,
                    "{}",
                    serde_json::json!({ "topic": topic, "state": state })
                )?;
            }
        }
        Command::DiskHealth => {
            let _guard = engine.request(Topic::DiskHealth);
            let snapshot = wait(&BTreeSet::from([Topic::DiskHealth]));
            let report = snapshot.disk_health.reading.clone().map(|sample| {
                sample
                    .disks
                    .iter()
                    .map(|d| serde_json::json!({"disk":d,"verdict":d.verdict()}))
                    .collect::<Vec<_>>()
            });
            print(&mut output, &report)?;
        }
        Command::Adapters => {
            let _guard = engine.request(Topic::Network);
            let snapshot = wait(&BTreeSet::from([Topic::Network]));
            print(&mut output, &snapshot.network.reading)?;
        }
        Command::AdapterDetails { .. } => {
            let _guard = engine.request(Topic::AdapterDetails);
            let snapshot = wait(&BTreeSet::from([Topic::AdapterDetails]));
            print(&mut output, &snapshot.adapter_details.reading)?;
        }
        Command::PublicAddress => {
            let _guard = engine.request(Topic::PublicAddress);
            let answered = |snapshot: &Snapshot| match &snapshot.public_address.reading {
                Reading::Available(sample) => [
                    sample.v4.reason().map(|reason| reason.kind),
                    sample.v6.reason().map(|reason| reason.kind),
                ]
                .iter()
                .all(|missing| *missing != Some(UnavailableKind::Pending)),
                Reading::Unavailable(reason) => reason.kind != UnavailableKind::Pending,
            };
            let deadline = Instant::now() + Duration::from_secs(15);
            while !answered(&engine.snapshot()) && Instant::now() < deadline {
                let _ = changes.recv_timeout(Duration::from_millis(100));
            }
            print(&mut output, &engine.snapshot().public_address.reading)?;
        }
        Command::SpeedTest(_) => unreachable!("handled above"),
        Command::Connections => {
            let _guard = engine.request(Topic::Connections);
            let snapshot = wait(&BTreeSet::from([Topic::Connections]));
            print(&mut output, &snapshot.connections.reading)?;
        }
        Command::AppTraffic { seconds } => {
            if !AppTraffic::supported() {
                return Err("this system has no helper that measures applications".into());
            }
            let _guards = [Topic::ProcessNetwork, Topic::Processes].map(|t| engine.request(t));
            let _view = network.app_traffic.show();
            let mut end = None;
            loop {
                let _ = changes.recv_timeout(Duration::from_millis(100));
                match network.app_traffic.status() {
                    AppTrafficStatus::Stopped(reason) => {
                        return Err(reason.detail.unwrap_or_default().into());
                    }
                    AppTrafficStatus::Measuring => {
                        let end = end
                            .get_or_insert_with(|| Instant::now() + Duration::from_secs(seconds));
                        if Instant::now() >= *end {
                            break;
                        }
                    }
                    AppTrafficStatus::Off | AppTrafficStatus::Asking => {}
                }
            }
            print_app_traffic(&mut output, &engine.snapshot())?;
        }
        Command::Quality { count, .. } => {
            let _guard = engine.request(Topic::Quality);
            let mut printed = 0;
            while printed < count {
                changes.recv()?;
                let snapshot = engine.snapshot();
                let runs = snapshot.health.get(&Topic::Quality).map_or(0, |h| h.runs);
                if runs > printed {
                    printed = runs;
                    print(&mut output, &snapshot.quality.reading)?;
                }
            }
        }
        Command::Sample { topics: names } => {
            let wanted = topics(&names);
            let _guards: Vec<_> = wanted.iter().map(|topic| engine.request(*topic)).collect();
            writeln!(output, "{}", serde_json::to_string_pretty(&*wait(&wanted))?)?;
        }
        Command::Stream {
            topics: names,
            count,
            interval,
        } => {
            let wanted = topics(&names);
            let _guards: Vec<_> = wanted.iter().map(|topic| engine.request(*topic)).collect();
            wait(&wanted);
            let mut printed = 0;
            while count.is_none_or(|count| printed < count) {
                if printed > 0 {
                    std::thread::sleep(Duration::from_secs_f64(interval));
                }
                writeln!(output, "{}", serde_json::to_string(&*engine.snapshot())?)?;
                output.flush()?;
                printed += 1;
            }
        }
        Command::Usage
        | Command::DiskHistory { .. }
        | Command::DiskUsage { .. }
        | Command::Report { .. }
        | Command::History => {}
    }
    Ok(())
}

/// Runs one test and shows its progress on the error stream, so that the output stays JSON.
fn speed_test(arguments: &SpeedTestArguments) -> Result<(), Box<dyn Error>> {
    let mut settings = Settings::default().speed_test;
    settings.server = Some(match &arguments.server.librespeed {
        Some(address) => SpeedTestServer::LibreSpeed(address.clone()),
        None => SpeedTestServer::MLab,
    });
    settings.limit_megabytes = arguments.limit;
    let (changed, changes) = mpsc::sync_channel(1);
    let tester = SpeedTester::new(
        Arc::new(SystemClock::new()),
        Shared::default().test_running,
        &[],
        move || {
            let _ = changed.try_send(());
        },
        |_| {},
    );
    tester.set(settings);
    tester
        .start()
        .map_err(|reason| reason.detail.unwrap_or_default())?;
    loop {
        let status = tester.status();
        if let Some(result) = status.latest {
            return print(&mut io::stdout().lock(), &Reading::Available(result));
        }
        if let Some(reason) = status.problem {
            return Err(reason.detail.unwrap_or_default().into());
        }
        if let Some(test) = status.running {
            let megabits = test.bits_per_second.unwrap_or_default() / 1e6;
            eprintln!("{:?}: {megabits:.1} Mbit/s", test.phase);
        }
        changes.recv()?;
    }
}

/// Prints a line per process that transferred something, with its name but no addresses.
fn print_app_traffic(output: &mut impl Write, snapshot: &Snapshot) -> Result<(), Box<dyn Error>> {
    let table = match &snapshot.process_network.reading {
        Reading::Available(table) => table,
        Reading::Unavailable(reason) => {
            return Err(reason.detail.clone().unwrap_or_default().into());
        }
    };
    for entry in &table.entries {
        let total = |reading: &Reading<u64>| reading.value().copied().unwrap_or_default();
        if total(&entry.received) + total(&entry.transmitted) == 0 {
            continue;
        }
        let name = snapshot
            .processes
            .reading
            .value()
            .and_then(|list| list.processes.iter().find(|p| p.key == entry.process))
            .map(|process| process.name.clone());
        let line = serde_json::json!({ "name": name, "traffic": entry });
        writeln!(output, "{line}")?;
    }
    let rest = serde_json::json!({
        "unattributed": table.unattributed,
        "dropped_events": table.dropped_events,
    });
    writeln!(output, "{rest}")?;
    Ok(())
}

/// Prints a value, or fails with the reason why there is none.
fn print<T: serde::Serialize>(
    output: &mut impl Write,
    reading: &Reading<T>,
) -> Result<(), Box<dyn Error>> {
    match reading {
        Reading::Available(value) => {
            writeln!(output, "{}", serde_json::to_string_pretty(value)?)?;
            Ok(output.flush()?)
        }
        Reading::Unavailable(reason) => Err(reason
            .detail
            .as_deref()
            .unwrap_or("this measurement is not available")
            .into()),
    }
}

/// Whether every wanted topic has a result, and rates have had their second sample.
fn complete(snapshot: &Snapshot, wanted: &BTreeSet<Topic>) -> bool {
    wanted.iter().all(|topic| {
        let Some(health) = snapshot.health.get(topic) else {
            return false;
        };
        health.failures > 0
            || match topic {
                Topic::Cpu | Topic::Network | Topic::DiskActivity | Topic::Processes => {
                    health.runs >= 2
                }
                // Windows measures them as rates.
                Topic::Gpu | Topic::ProcessGpu => !cfg!(windows) || health.runs >= 2,
                _ => true,
            }
    })
}

/// The outcome of the latest run of `topic`.
fn topic_state(snapshot: &Snapshot, topic: Topic) -> Reading<()> {
    macro_rules! state {
        ($($name:ident => $slot:ident,)+) => {
            match topic {
                $(Topic::$name => snapshot.$slot.reading.clone().map(|_| ()),)+
            }
        };
    }
    let state = state! {
        Cpu => cpu,
        Memory => memory,
        Network => network,
        AdapterDetails => adapter_details,
        Gpu => gpu,
        DiskActivity => disk_activity,
        DiskHealth => disk_health,
        StorageCapacity => storage_capacity,
        Sensors => sensors,
        Battery => battery,
        Processes => processes,
        ProcessGpu => process_gpu,
        ProcessNetwork => process_network,
        Connections => connections,
        Quality => quality,
        PublicAddress => public_address,
    };
    if snapshot.health.contains_key(&topic) {
        state
    } else {
        slothbar_core::Unavailable::new(UnavailableKind::Unsupported)
            .with_detail("This version has no collector for it")
            .into()
    }
}
