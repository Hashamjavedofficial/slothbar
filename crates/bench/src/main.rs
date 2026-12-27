//! Measures what SlothBar uses, always in the same way. See docs/PERFORMANCE.md.

mod cycle;
mod report;
mod usage;
mod watch;
mod workload;

use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand};

use crate::report::{Report, compare};
use crate::workload::Load;

/// Measures what SlothBar uses. Use release builds and leave the computer alone meanwhile.
#[derive(Parser)]
#[command(version)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start a program several times and measure processor time, memory, threads and disk writes.
    Usage {
        #[command(flatten)]
        output: Output,
        /// Seconds to wait before measuring.
        #[arg(long, default_value_t = 5)]
        warm_up: u64,
        /// Seconds to measure.
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..))]
        seconds: u64,
        /// Measure this running process instead, once.
        #[arg(long, conflicts_with_all = ["program", "runs"])]
        pid: Option<u32>,
        /// The program and its arguments.
        #[arg(last = true, required_unless_present = "pid")]
        program: Vec<String>,
    },
    /// Start `slothbar` several times and measure the time until its first frame.
    Startup {
        #[command(flatten)]
        output: Output,
        /// The program and its arguments.
        #[arg(last = true, required = true)]
        program: Vec<String>,
    },
    /// Run a part of SlothBar without a window, to be measured with `usage`.
    Run {
        #[arg(value_enum)]
        load: Load,
        /// Stop after this many seconds.
        #[arg(long)]
        seconds: Option<u64>,
    },
    /// Open and close every overlay many times. Fails if threads, handles, topics or
    /// memory stay behind.
    Overlays {
        /// How many times to open each of the four overlays.
        #[arg(long, default_value_t = 100)]
        rounds: u32,
        /// Milliseconds to keep each one open.
        #[arg(long, default_value_t = 50)]
        hold: u64,
    },
    /// Measure how long a newly opened overlay waits for its list of programs.
    FirstReadings,
    /// Measure how long each collector takes.
    Collectors {
        #[arg(long, default_value_t = 100)]
        count: usize,
    },
    /// Measure how much memory an hour of process activity needs.
    History {
        /// How many processes are running.
        #[arg(long, default_value_t = 300)]
        processes: usize,
    },
    /// Compare two reports. Fails if the second one is clearly worse.
    Compare { before: PathBuf, after: PathBuf },
}

#[derive(clap::Args)]
struct Output {
    /// What is measured, for the report.
    #[arg(long, default_value = "")]
    scenario: String,
    /// How many times to start the program.
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..))]
    runs: u32,
    /// Also write the report to this JSON file.
    #[arg(long)]
    save: Option<PathBuf>,
}

fn main() -> ExitCode {
    match run(Arguments::parse().command) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("slothbar-bench: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<ExitCode, Box<dyn Error>> {
    match command {
        Command::Usage {
            output,
            warm_up,
            seconds,
            pid,
            program,
        } => {
            let duration = Duration::from_secs(seconds);
            let runs = if let Some(pid) = pid {
                vec![watch::of_process(pid, duration)?]
            } else {
                (0..output.runs)
                    .map(|_| watch::usage(&program, Duration::from_secs(warm_up), duration))
                    .collect::<Result<_, _>>()?
            };
            finish(&output, Some([warm_up, seconds]), runs)?;
        }
        Command::Startup { output, program } => {
            let runs = (0..output.runs)
                .map(|_| watch::startup(&program, Duration::from_secs(60)))
                .collect::<Result<_, _>>()?;
            finish(&output, None, runs)?;
        }
        Command::Run { load, seconds } => {
            workload::run(load, seconds.map(Duration::from_secs))?;
        }
        Command::Overlays { rounds, hold } => {
            cycle::run(rounds, Duration::from_millis(hold))?;
        }
        Command::FirstReadings => cycle::first_readings()?,
        Command::Collectors { count } => cycle::collectors(count),
        Command::History { processes } => cycle::full_history(processes)?,
        Command::Compare { before, after } => {
            let read = |path| -> Result<Report, Box<dyn Error>> {
                Ok(serde_json::from_str(&fs::read_to_string(path)?)?)
            };
            let (table, worse) = compare(&read(before)?, &read(after)?)?;
            print!("{table}");
            if worse {
                return Ok(ExitCode::FAILURE);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn finish(
    output: &Output,
    seconds: Option<[u64; 2]>,
    runs: Vec<report::Values>,
) -> Result<(), Box<dyn Error>> {
    let report = Report::new(output.scenario.clone(), seconds, runs)?;
    print!("{}", report.table());
    if let Some(path) = &output.save {
        fs::write(path, serde_json::to_string_pretty(&report)?)?;
    }
    Ok(())
}
