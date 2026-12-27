//! Internet speed tests and their comparison with the user's internet plan.

use serde::{Deserialize, Serialize};

use crate::reading::{Reading, Unavailable};

/// The outcome of one speed test. Speeds are in bits per second.
///
/// It holds no address, so it can be stored.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeedTestResult {
    /// When the test ended, in milliseconds since the Unix epoch. Identifies the result.
    pub finished_at: i64,
    /// What started the test.
    pub trigger: SpeedTestTrigger,
    /// `M-Lab`, or the host name of the user's own server. Results of different servers are not
    /// comparable.
    pub server: String,
    /// Download speed.
    pub download: Reading<f64>,
    /// Upload speed.
    pub upload: Reading<f64>,
    /// Round trip to the server, in milliseconds.
    pub latency_millis: Reading<f64>,
    /// Bytes that the test received, which count towards a data allowance.
    pub received: u64,
    /// Bytes that the test transmitted.
    pub transmitted: u64,
    /// Whether the data limit ended a direction early. Its speed is then only a rough estimate,
    /// because connections start slowly and buffers fill first.
    pub limited: bool,
}

/// What started a speed test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedTestTrigger {
    /// The user.
    Manual,
    /// The schedule.
    Scheduled,
}

/// What a running speed test is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpeedTestPhase {
    /// Finding a server and measuring the round trip.
    Connecting,
    /// Receiving.
    Download,
    /// Transmitting.
    Upload,
}

/// A running speed test.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeedTestProgress {
    /// What started it.
    pub trigger: SpeedTestTrigger,
    /// The current step.
    pub phase: SpeedTestPhase,
    /// The speed so far in this step, in bits per second.
    pub bits_per_second: Option<f64>,
    /// Bytes received so far in the whole test.
    pub received: u64,
    /// Bytes transmitted so far in the whole test.
    pub transmitted: u64,
}

/// Everything a view shows about speed tests.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpeedTestStatus {
    /// The running test, if any.
    pub running: Option<SpeedTestProgress>,
    /// The latest completed test.
    pub latest: Option<SpeedTestResult>,
    /// Why the latest attempt had no result. A completed test clears it.
    pub problem: Option<Unavailable>,
    /// When the next scheduled test may start, in milliseconds since the Unix epoch.
    pub next_scheduled: Option<i64>,
}

/// The speeds that the user's internet provider promises, in bits per second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InternetPlan {
    /// Download speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download: Option<u64>,
    /// Upload speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload: Option<u64>,
}

/// Measured speeds as percentages of the plan. A direction without a plan or a result is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PlanComparison {
    /// Download speed.
    pub download_percent: Option<f64>,
    /// Upload speed.
    pub upload_percent: Option<f64>,
    /// How many tests the comparison covers.
    pub tests: usize,
}

impl InternetPlan {
    /// Compares the median of `results` with the plan, because a single test often differs a lot.
    ///
    /// Tests that the data limit cut short are left out, because they are only rough.
    #[must_use]
    pub fn compare<'a>(
        &self,
        results: impl IntoIterator<Item = &'a SpeedTestResult>,
    ) -> PlanComparison {
        let results: Vec<_> = results
            .into_iter()
            .filter(|result| !result.limited)
            .collect();
        let percent = |speed: fn(&SpeedTestResult) -> &Reading<f64>, plan: Option<u64>| {
            let plan = plan.filter(|plan| *plan > 0)?;
            let speeds = results
                .iter()
                .filter_map(|result| speed(result).value().copied());
            Some(median(speeds.collect())? / plan as f64 * 100.0)
        };
        PlanComparison {
            download_percent: percent(|result| &result.download, self.download),
            upload_percent: percent(|result| &result.upload, self.upload),
            tests: results.len(),
        }
    }
}

fn median(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    match values.len() {
        0 => None,
        length if length % 2 == 1 => Some(values[middle]),
        _ => Some(f64::midpoint(values[middle - 1], values[middle])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(download: f64, limited: bool) -> SpeedTestResult {
        SpeedTestResult {
            finished_at: 0,
            trigger: SpeedTestTrigger::Manual,
            server: "test".to_owned(),
            download: Reading::Available(download),
            upload: Reading::pending(),
            latency_millis: Reading::pending(),
            received: 0,
            transmitted: 0,
            limited,
        }
    }

    #[test]
    fn a_plan_is_compared_with_the_median_of_complete_tests() {
        let plan = InternetPlan {
            download: Some(100_000_000),
            upload: Some(10_000_000),
        };
        let results = [
            result(80e6, false),
            result(5e6, false),
            result(90e6, false),
            result(1e6, true),
        ];
        let comparison = plan.compare(&results);
        assert_eq!(comparison.download_percent, Some(80.0));
        assert_eq!(comparison.upload_percent, None, "no upload was measured");
        assert_eq!(comparison.tests, 3);
    }

    #[test]
    fn nothing_is_compared_without_a_plan_or_a_result() {
        let empty = InternetPlan {
            download: Some(0),
            upload: None,
        };
        assert_eq!(
            empty.compare(&[result(1e6, false)]).download_percent,
            None,
            "a plan of zero is not a plan"
        );
        let plan = InternetPlan {
            download: Some(1),
            upload: Some(1),
        };
        assert_eq!(plan.compare(&[]), PlanComparison::default());
    }
}
