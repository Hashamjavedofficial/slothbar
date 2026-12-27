//! Headless access to the same engine the desktop application uses.

use std::collections::BTreeSet;
use std::error::Error;
use std::io::{self, Write};
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand, ValueEnum};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use slothbar_analytics::calendar::Calendar;
use slothbar_analytics::view::{StorageView, UsageView};
use slothbar_core::settings::{ProbeTarget, QualitySettings};
use slothbar_core::usage::{PlanScope, ReportFormat};
use slothbar_core::{Clock, Engine, Reading, Snapshot, SystemClock, Topic, UnavailableKind};
use slothbar_network::{SharedQuality, SharedSelection};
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
    AdapterDetails,
    /// List open network connections and the processes that own them.
    Connections,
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

#[derive(Clone, Copy, ValueEnum)]
enum TopicName {
    Cpu,
    Memory,
    Network,
    Gpu,
    Disk,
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
        Command::Usage | Command::Report { .. } | Command::History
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

fn measure(command: Command) -> Result<(), Box<dyn Error>> {
    let quality = SharedQuality::default();
    if let Command::Quality { targets, .. } = &command {
        let mut settings = QualitySettings {
            enabled: true,
            ..QualitySettings::default()
        };
        if !targets.is_empty() {
            settings.targets = targets.iter().map(ToString::to_string).collect();
        }
        quality.set(settings);
    }
    let (changed, changes) = mpsc::sync_channel(1);
    let engine = Engine::builder()
        .collectors(slothbar_collectors::all())
        .collectors(slothbar_hardware::all())
        .collectors(slothbar_network::all(SharedSelection::default(), quality))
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
        Command::Adapters => {
            let _guard = engine.request(Topic::Network);
            let snapshot = wait(&BTreeSet::from([Topic::Network]));
            print(&mut output, &snapshot.network.reading)?;
        }
        Command::AdapterDetails => {
            let _guard = engine.request(Topic::AdapterDetails);
            let snapshot = wait(&BTreeSet::from([Topic::AdapterDetails]));
            print(&mut output, &snapshot.adapter_details.reading)?;
        }
        Command::Connections => {
            let _guard = engine.request(Topic::Connections);
            let snapshot = wait(&BTreeSet::from([Topic::Connections]));
            print(&mut output, &snapshot.connections.reading)?;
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
        Command::Usage | Command::Report { .. } | Command::History => {}
    }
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
        StorageCapacity => storage_capacity,
        Sensors => sensors,
        Battery => battery,
        Processes => processes,
        ProcessGpu => process_gpu,
        ProcessNetwork => process_network,
        Connections => connections,
        Quality => quality,
    };
    if snapshot.health.contains_key(&topic) {
        state
    } else {
        slothbar_core::Unavailable::new(UnavailableKind::Unsupported)
            .with_detail("This version has no collector for it")
            .into()
    }
}
