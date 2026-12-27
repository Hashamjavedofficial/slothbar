//! Starts a program, watches it from outside and stops it again.

use std::error::Error;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use tempfile::TempDir;

use crate::report::Values;
use crate::usage::{Reader, Usage};

/// What the application logs once its first frame is on the screen.
const FIRST_FRAME: &str = "the first frame is shown";
const TIMING_LOG: &str = "slothbar::timing=debug";

/// Stops the program even if measuring fails.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn command(program: &[String]) -> Result<Command, Box<dyn Error>> {
    let (name, arguments) = program.split_first().ok_or("name a program to measure")?;
    let mut command = Command::new(name);
    command.args(arguments).stdin(Stdio::null());
    Ok(command)
}

/// An empty folder for settings and history, for a user who has finished the introduction.
fn data_folder() -> std::io::Result<TempDir> {
    let folder = tempfile::tempdir()?;
    std::fs::write(folder.path().join("settings.toml"), "onboarded = true\n")?;
    Ok(folder)
}

/// Runs `program` for `warm_up` and then measures it for `duration`.
pub fn usage(
    program: &[String],
    warm_up: Duration,
    duration: Duration,
) -> Result<Values, Box<dyn Error>> {
    // The program keeps its history in a folder of its own, so that runs do not affect each other
    // or the user's data.
    let data = data_folder()?;
    let child = command(program)?
        .env("SLOTHBAR_DATA_DIR", data.path())
        .stdout(Stdio::null())
        .spawn()?;
    let running = Running(child);
    thread::sleep(warm_up);
    of_process(running.0.id(), duration)
}

/// Measures a running process for `duration`.
pub fn of_process(pid: u32, duration: Duration) -> Result<Values, Box<dyn Error>> {
    let step = (duration / 60).max(Duration::from_secs(1));
    let mut reader = Reader::new()?;
    let first = reader.read(pid)?;
    let started = Instant::now();
    let mut memory = vec![(0.0, first.own() as f64)];
    let mut last = first.clone();
    while started.elapsed() < duration {
        thread::sleep(step.min(duration.saturating_sub(started.elapsed())));
        last = reader.read(pid)?;
        memory.push((started.elapsed().as_secs_f64(), last.own() as f64));
    }
    Ok(summarize(
        &first,
        &last,
        started.elapsed(),
        &memory,
        logical_processors(),
    ))
}

/// The processor count that shares are divided by.
pub fn logical_processors() -> usize {
    thread::available_parallelism().map_or(1, usize::from)
}

const MEGABYTE: f64 = 1024.0 * 1024.0;

fn summarize(
    first: &Usage,
    last: &Usage,
    elapsed: Duration,
    memory: &[(f64, f64)],
    processors: usize,
) -> Values {
    let seconds = elapsed.as_secs_f64();
    let mut values = Values::new();
    let mut add = |name: &str, value: Option<f64>| {
        if let Some(value) = value {
            values.insert(name.to_owned(), value);
        }
    };
    let megabytes = |bytes: Option<u64>| bytes.map(|bytes| bytes as f64 / MEGABYTE);
    let per_second =
        |first: Option<u64>, last: Option<u64>| Some(last?.saturating_sub(first?) as f64 / seconds);
    add(
        "cpu_percent",
        Some((last.cpu_seconds - first.cpu_seconds) / seconds / processors as f64 * 100.0),
    );
    add("resident_mb", megabytes(Some(last.resident)));
    add("private_mb", megabytes(last.private));
    add("anonymous_mb", megabytes(last.anonymous));
    add("peak_resident_mb", megabytes(last.peak_resident));
    add(
        "memory_growth_kb_per_minute",
        slope(memory).map(|bytes| bytes * 60.0 / 1024.0),
    );
    add("threads", last.threads.map(|count| count as f64));
    add("handles", last.handles.map(|count| count as f64));
    add(
        "wakeups_per_second",
        per_second(first.wakeups, last.wakeups),
    );
    add(
        "written_kb_per_minute",
        per_second(first.written, last.written).map(|bytes| bytes * 60.0 / 1024.0),
    );
    values
}

/// The slope of the straight line that fits `points` best.
fn slope(points: &[(f64, f64)]) -> Option<f64> {
    let count = points.len() as f64;
    let middle = |pick: fn(&(f64, f64)) -> f64| points.iter().map(pick).sum::<f64>() / count;
    let (x, y) = (middle(|point| point.0), middle(|point| point.1));
    let spread: f64 = points.iter().map(|point| (point.0 - x).powi(2)).sum();
    let together: f64 = points
        .iter()
        .map(|point| (point.0 - x) * (point.1 - y))
        .sum();
    (points.len() > 2 && spread > 0.0).then(|| together / spread)
}

/// Starts `program` and returns the time until it reports its first frame.
pub fn startup(program: &[String], timeout: Duration) -> Result<Values, Box<dyn Error>> {
    let data = data_folder()?;
    let mut command = command(program)?;
    command
        .env("SLOTHBAR_DATA_DIR", data.path())
        .env("SLOTHBAR_LOG", TIMING_LOG)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let started = Instant::now();
    let mut running = Running(command.spawn()?);
    let output = running.0.stderr.take().ok_or("no output to read")?;
    let (sender, receiver) = mpsc::channel();
    // Ends with the program, when its output closes.
    thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if line.contains(FIRST_FRAME) {
                let _ = sender.send(started.elapsed());
            }
        }
    });
    let elapsed = receiver
        .recv_timeout(timeout)
        .map_err(|_| "the program did not report a first frame")?;
    Ok(Values::from([(
        "startup_ms".to_owned(),
        elapsed.as_secs_f64() * 1000.0,
    )]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processor_time_is_a_share_of_the_whole_machine() {
        let first = Usage {
            cpu_seconds: 1.0,
            wakeups: Some(10),
            ..Usage::default()
        };
        let last = Usage {
            cpu_seconds: 3.0,
            wakeups: Some(30),
            ..Usage::default()
        };
        let values = summarize(&first, &last, Duration::from_secs(10), &[], 4);
        assert!((values["cpu_percent"] - 5.0).abs() < 1e-9);
        assert!((values["wakeups_per_second"] - 2.0).abs() < 1e-9);
        assert!(!values.contains_key("private_mb"), "missing is not zero");
    }

    #[test]
    fn growth_is_the_slope_and_not_the_last_step() {
        let steady: Vec<_> = (0..10).map(|x| (f64::from(x), 5.0)).collect();
        assert!(slope(&steady).expect("has a slope").abs() < 1e-9);
        let rising: Vec<_> = (0..10)
            .map(|x| (f64::from(x), f64::from(x) * 3.0))
            .collect();
        assert!((slope(&rising).expect("has a slope") - 3.0).abs() < 1e-9);
        assert_eq!(slope(&[(0.0, 1.0)]), None);
    }
}
