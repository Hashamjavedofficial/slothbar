//! Results that can be stored and compared.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::Command;

use serde::{Deserialize, Serialize};
use sysinfo::System;

/// The results of one run, by name. The unit is part of the name.
pub type Values = BTreeMap<String, f64>;

/// Where and how something was measured. Results are only comparable if this matches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Environment {
    pub system: Option<String>,
    pub processor: Option<String>,
    pub logical_processors: usize,
    pub memory_mb: u64,
    pub on_battery: bool,
    pub optimized: bool,
}

/// Repeated runs of one scenario.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub scenario: String,
    pub version: String,
    pub commit: Option<String>,
    pub environment: Environment,
    /// Seconds before measuring, and seconds measured.
    pub seconds: Option<[u64; 2]>,
    pub runs: Vec<Values>,
}

impl Report {
    pub fn new(
        scenario: String,
        seconds: Option<[u64; 2]>,
        runs: Vec<Values>,
    ) -> Result<Self, sysinfo::Error> {
        let mut system = System::new()?;
        system.refresh_memory();
        system.refresh_cpu_all();
        Ok(Self {
            scenario,
            version: env!("CARGO_PKG_VERSION").to_owned(),
            commit: commit(),
            environment: Environment {
                system: System::long_os_version().ok(),
                processor: system.cpus().first().map(|cpu| cpu.brand().to_owned()),
                logical_processors: crate::watch::logical_processors(),
                memory_mb: system.total_memory() / 1024 / 1024,
                on_battery: slothbar_hardware::on_battery(),
                optimized: !cfg!(debug_assertions),
            },
            seconds,
            runs,
        })
    }

    /// The middle value of the runs that have `name`, with the lowest and the highest.
    pub fn middle(&self, name: &str) -> Option<[f64; 3]> {
        let mut values: Vec<f64> = self
            .runs
            .iter()
            .filter_map(|run| run.get(name).copied())
            .collect();
        values.sort_by(f64::total_cmp);
        let half = values.len() / 2;
        let middle = if values.len() % 2 == 1 {
            values[half]
        } else {
            f64::midpoint(*values.get(half.checked_sub(1)?)?, values[half])
        };
        Some([middle, values[0], values[values.len() - 1]])
    }

    fn names(&self) -> BTreeMap<&str, ()> {
        self.runs
            .iter()
            .flat_map(|run| run.keys().map(|name| (name.as_str(), ())))
            .collect()
    }

    /// A Markdown table with the middle, lowest and highest value of the runs.
    pub fn table(&self) -> String {
        let mut text = format!(
            "{} ({} runs)\n\n| Measurement | Middle | Lowest | Highest |\n|---|---|---|---|\n",
            self.scenario,
            self.runs.len()
        );
        for (name, ()) in self.names() {
            if let Some([middle, lowest, highest]) = self.middle(name) {
                let _ = writeln!(
                    text,
                    "| {name} | {middle:.3} | {lowest:.3} | {highest:.3} |"
                );
            }
        }
        text
    }
}

fn commit() -> Option<String> {
    let git = |arguments: &[&str]| {
        let output = Command::new("git").args(arguments).output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let commit = git(&["rev-parse", "--short=12", "HEAD"])?;
    let changed = git(&["status", "--porcelain", "--untracked-files=no"])?;
    Some(if changed.is_empty() {
        commit
    } else {
        format!("{commit} with local changes")
    })
}

/// How much worse a value may get: as a share, and as an amount below which it is noise.
fn allowance(name: &str) -> Option<(f64, f64)> {
    match name {
        "cpu_percent" => Some((0.10, 0.02)),
        "resident_mb" | "private_mb" | "anonymous_mb" | "peak_resident_mb" => Some((0.10, 1.0)),
        "startup_ms" => Some((0.15, 20.0)),
        "threads" | "handles" => Some((0.0, 0.5)),
        _ => None,
    }
}

/// Compares two reports. Returns a table, and whether anything got worse than allowed.
pub fn compare(before: &Report, after: &Report) -> Result<(String, bool), String> {
    if before.scenario != after.scenario || before.seconds != after.seconds {
        return Err("the reports are about different scenarios or durations".to_owned());
    }
    if before.environment != after.environment {
        return Err("the reports come from different computers or conditions".to_owned());
    }
    let mut worse = false;
    let mut text =
        "| Measurement | Before | After | Change | |\n|---|---|---|---|---|\n".to_owned();
    for (name, ()) in before.names() {
        let (Some([old, ..]), Some([new, ..])) = (before.middle(name), after.middle(name)) else {
            // A value that is gone cannot be judged, so do not pass it silently.
            let _ = writeln!(text, "| {name} | | | | missing afterwards |");
            worse = true;
            continue;
        };
        let change = new - old;
        let regressed = allowance(name)
            .is_some_and(|(share, amount)| change > amount && change > old.abs() * share);
        worse |= regressed;
        let relative = if old == 0.0 {
            String::new()
        } else {
            format!(" ({:+.1}%)", change / old * 100.0)
        };
        let verdict = if regressed { "worse" } else { "" };
        let _ = writeln!(
            text,
            "| {name} | {old:.3} | {new:.3} | {change:+.3}{relative} | {verdict} |"
        );
    }
    Ok((text, worse))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(values: &[(&str, f64)]) -> Report {
        Report {
            scenario: "test".to_owned(),
            version: "0".to_owned(),
            commit: None,
            environment: Environment {
                system: None,
                processor: None,
                logical_processors: 4,
                memory_mb: 1,
                on_battery: false,
                optimized: true,
            },
            seconds: None,
            runs: vec![
                values
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), *value))
                    .collect(),
            ],
        }
    }

    fn worse(name: &str, before: f64, after: f64) -> bool {
        compare(&report(&[(name, before)]), &report(&[(name, after)]))
            .expect("comparable")
            .1
    }

    #[test]
    fn small_changes_are_noise_and_large_ones_are_not() {
        assert!(!worse("private_mb", 30.0, 32.0), "under 10%");
        assert!(worse("private_mb", 30.0, 34.0));
        assert!(!worse("private_mb", 1.0, 1.9), "under a megabyte");
        assert!(!worse("private_mb", 34.0, 30.0), "better");
        assert!(!worse("cpu_percent", 0.01, 0.02));
        assert!(worse("cpu_percent", 0.2, 0.25));
        assert!(!worse("startup_ms", 400.0, 450.0), "under 15%");
        assert!(worse("startup_ms", 400.0, 470.0));
        assert!(worse("threads", 10.0, 11.0));
    }

    #[test]
    fn different_conditions_are_not_compared() {
        let before = report(&[("cpu_percent", 1.0)]);
        let mut after = before.clone();
        after.environment.on_battery = true;
        assert!(compare(&before, &after).is_err());
    }

    #[test]
    fn a_missing_value_does_not_pass() {
        let before = report(&[("cpu_percent", 1.0)]);
        assert!(compare(&before, &report(&[])).expect("comparable").1);
    }

    #[test]
    fn the_middle_ignores_one_outlier() {
        let mut runs = report(&[("startup_ms", 100.0)]);
        for value in [110.0, 900.0] {
            runs.runs.push([("startup_ms".to_owned(), value)].into());
        }
        assert_eq!(runs.middle("startup_ms"), Some([110.0, 100.0, 900.0]));
        assert_eq!(runs.middle("other"), None);
    }
}
