//! Usage reports as CSV, JSON and PDF.
//!
//! All three come from one [`Report`], whose totals are the sums of its rows. Byte counts are
//! exact integers in every format.

mod pdf;

use std::collections::BTreeMap;
use std::fmt::Write;
use std::time::Duration;

use jiff::Timestamp;
use serde::Serialize;
use slothbar_core::SourceId;
use slothbar_core::units::UnitFormat;
use slothbar_core::usage::ReportFormat;

use crate::calendar::{Calendar, Period};
use crate::usage::{Coverage, Direction, Usage};

/// Usage of one adapter.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceUsage {
    /// Stable identity.
    pub source: SourceId,
    /// Display name.
    pub name: String,
    /// What it used.
    pub usage: Usage,
}

/// One line of a report's breakdown, usually a day.
#[derive(Clone, Debug, PartialEq)]
pub struct ReportPart {
    /// The time it covers.
    pub period: Period,
    /// How much of it was measured.
    pub coverage: Coverage,
    /// Usage per adapter. Empty if nothing was measured.
    pub sources: Vec<SourceUsage>,
}

impl ReportPart {
    /// Usage of all adapters.
    #[must_use]
    pub fn total(&self) -> Usage {
        self.sources.iter().map(|source| source.usage).sum()
    }
}

/// A usage report.
#[derive(Clone, Debug)]
pub struct Report {
    /// What it is about, such as the name of a data plan.
    pub title: String,
    /// When it was made, in UTC milliseconds.
    pub generated_at: i64,
    /// The time it covers.
    pub period: Period,
    /// How much of it was measured.
    pub coverage: Coverage,
    /// The breakdown, oldest first. The parts cover the period without overlapping.
    pub parts: Vec<ReportPart>,
    /// The calendar that decided where days start.
    pub calendar: Calendar,
}

impl Report {
    /// Totals per adapter, ordered by identity.
    #[must_use]
    pub fn sources(&self) -> Vec<SourceUsage> {
        let mut sources: BTreeMap<&SourceId, SourceUsage> = BTreeMap::new();
        for source in self.parts.iter().flat_map(|part| &part.sources) {
            sources
                .entry(&source.source)
                .and_modify(|total| {
                    total.usage += source.usage;
                    total.name.clone_from(&source.name);
                })
                .or_insert_with(|| source.clone());
        }
        sources.into_values().collect()
    }

    /// Usage of all adapters over the whole period.
    #[must_use]
    pub fn total(&self) -> Usage {
        self.parts.iter().map(ReportPart::total).sum()
    }

    /// The report as a file. `units` applies to the rounded figures in a PDF.
    #[must_use]
    pub fn export(&self, format: ReportFormat, units: UnitFormat) -> Vec<u8> {
        match format {
            ReportFormat::Csv => self.to_csv().into_bytes(),
            ReportFormat::Json => self.to_json().into_bytes(),
            ReportFormat::Pdf => pdf::render(self, units),
        }
    }

    /// The file name for a scheduled report, without personal data, such as
    /// `slothbar-usage-2027-01-01-to-2027-01-31.csv`.
    #[must_use]
    pub fn file_name(&self, format: ReportFormat) -> String {
        self.named("usage", format)
    }

    /// The file name for a report that the user asked for, such as
    /// `slothbar-export-2027-01-01-to-2027-01-31.csv`. It differs from [`Self::file_name`], so
    /// that a scheduled report never replaces it.
    #[must_use]
    pub fn export_name(&self, format: ReportFormat) -> String {
        self.named("export", format)
    }

    fn named(&self, kind: &str, format: ReportFormat) -> String {
        format!(
            "slothbar-{kind}-{}-to-{}.{}",
            self.period.first_day,
            self.period.last_day(),
            format.extension()
        )
    }

    /// One row per part and adapter. Units are part of the column names. A part without
    /// measurements has one row whose usage is empty, not zero.
    #[must_use]
    pub fn to_csv(&self) -> String {
        let mut text = String::from(
            "start_local,end_local,start_utc,end_utc,time_zone,adapter,adapter_id,\
             download_bytes,upload_bytes,total_bytes,\
             average_download_bytes_per_second,average_upload_bytes_per_second,\
             peak_download_bytes_per_second,peak_upload_bytes_per_second,\
             uncertain_bytes,adapter_measured_seconds,\
             elapsed_seconds,measured_seconds,off_seconds,missing_seconds,known_percent\r\n",
        );
        let zone = field(&self.calendar.zone_name());
        for part in &self.parts {
            let range = part.period.range;
            let start = format!(
                "{},{},{},{},{zone}",
                self.calendar.local_text(range.start()),
                self.calendar.local_text(range.end()),
                utc_text(range.start()),
                utc_text(range.end()),
            );
            let coverage = &part.coverage;
            let end = format!(
                "{},{},{},{},{}",
                seconds(coverage.elapsed),
                seconds(coverage.measured),
                seconds(coverage.off),
                seconds(coverage.missing()),
                coverage.known_share().map_or_else(String::new, percent),
            );
            if part.sources.is_empty() {
                let _ = write!(text, "{start},,,,,,,,,,,,{end}\r\n");
            }
            for source in &part.sources {
                let usage = &source.usage;
                let _ = write!(
                    text,
                    "{start},{},{},{},{},{},{},{},{},{},{},{},{end}\r\n",
                    field(&source.name),
                    field(source.source.as_str()),
                    usage.received,
                    usage.transmitted,
                    usage.total(),
                    rate(usage.average(Direction::Download)),
                    rate(usage.average(Direction::Upload)),
                    rate(usage.peak_received),
                    rate(usage.peak_transmitted),
                    usage.uncertain,
                    seconds(usage.observed),
                );
            }
        }
        text
    }

    /// The report as JSON.
    #[must_use]
    pub fn to_json(&self) -> String {
        let document = Document {
            format: "slothbar-usage-report",
            version: 1,
            title: &self.title,
            generated_at: utc_text(self.generated_at),
            time_zone: self.calendar.zone_name(),
            units: Units {
                traffic: "bytes",
                rates: "bytes per second",
                time: "seconds",
            },
            period: self.json_part(&self.period, &self.coverage, &self.sources()),
            parts: self
                .parts
                .iter()
                .map(|part| self.json_part(&part.period, &part.coverage, &part.sources))
                .collect(),
        };
        // Every key is text and every number is finite, so this cannot fail.
        let mut text = serde_json::to_string_pretty(&document).unwrap_or_default();
        text.push('\n');
        text
    }

    fn json_part(&self, period: &Period, coverage: &Coverage, sources: &[SourceUsage]) -> Part {
        let total: Usage = sources.iter().map(|source| source.usage).sum();
        Part {
            start_local: self.calendar.local_text(period.range.start()),
            end_local: self.calendar.local_text(period.range.end()),
            start_utc: utc_text(period.range.start()),
            end_utc: utc_text(period.range.end()),
            coverage: PartCoverage {
                elapsed: coverage.elapsed.as_secs_f64(),
                measured: coverage.measured.as_secs_f64(),
                off: coverage.off.as_secs_f64(),
                missing: coverage.missing().as_secs_f64(),
                known_share: coverage.known_share(),
            },
            total: (!sources.is_empty()).then(|| Bytes::from(&total)),
            adapters: sources
                .iter()
                .map(|source| Adapter {
                    name: source.name.clone(),
                    id: source.source.clone(),
                    traffic: Bytes::from(&source.usage),
                    average_download: source.usage.average(Direction::Download),
                    average_upload: source.usage.average(Direction::Upload),
                    peak_download: source.usage.peak_received,
                    peak_upload: source.usage.peak_transmitted,
                    measured: source.usage.observed.as_secs_f64(),
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
struct Document<'a> {
    format: &'static str,
    version: u32,
    title: &'a str,
    generated_at: String,
    time_zone: String,
    units: Units,
    period: Part,
    parts: Vec<Part>,
}

#[derive(Serialize)]
struct Units {
    traffic: &'static str,
    rates: &'static str,
    time: &'static str,
}

#[derive(Serialize)]
struct Part {
    start_local: String,
    end_local: String,
    start_utc: String,
    end_utc: String,
    coverage: PartCoverage,
    /// Missing if nothing was measured.
    total: Option<Bytes>,
    adapters: Vec<Adapter>,
}

#[derive(Serialize)]
struct PartCoverage {
    elapsed: f64,
    measured: f64,
    off: f64,
    missing: f64,
    known_share: Option<f64>,
}

#[derive(Serialize)]
struct Bytes {
    download: u64,
    upload: u64,
    total: u64,
    uncertain: u64,
}

impl From<&Usage> for Bytes {
    fn from(usage: &Usage) -> Self {
        Self {
            download: usage.received,
            upload: usage.transmitted,
            total: usage.total(),
            uncertain: usage.uncertain,
        }
    }
}

#[derive(Serialize)]
struct Adapter {
    name: String,
    id: SourceId,
    #[serde(flatten)]
    traffic: Bytes,
    average_download: Option<f64>,
    average_upload: Option<f64>,
    peak_download: Option<f64>,
    peak_upload: Option<f64>,
    measured: f64,
}

/// Quotes a CSV field where needed. A name that a spreadsheet would run as a formula gets a
/// leading apostrophe, because anyone who can rename an adapter chooses it.
fn field(text: &str) -> String {
    let formula = text.starts_with(['=', '+', '-', '@', '\t', '\r']);
    let text = if formula {
        format!("'{text}")
    } else {
        text.to_owned()
    };
    if text.contains(['"', ',', '\r', '\n']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

fn utc_text(unix_millis: i64) -> String {
    Timestamp::from_millisecond(unix_millis).map_or_else(
        |_| String::new(),
        |time| time.strftime("%Y-%m-%dT%H:%M:%SZ").to_string(),
    )
}

fn seconds(duration: Duration) -> String {
    format!("{:.3}", duration.as_secs_f64())
}

fn percent(share: f64) -> String {
    format!("{:.1}", share * 100.0)
}

fn rate(value: Option<f64>) -> String {
    value.map_or_else(String::new, |value| format!("{value:.0}"))
}

#[cfg(test)]
mod tests {
    use jiff::tz::TimeZoneDatabase;
    use slothbar_core::usage::{Cycle, Weekday};

    use super::*;

    pub(super) fn report(days: usize, names: &[&str]) -> Report {
        let zone = TimeZoneDatabase::bundled()
            .get("Asia/Tashkent")
            .expect("exists");
        let calendar = Calendar::new(zone, Weekday::Monday);
        // 1 January 2027 in Tashkent.
        let start = 1_798_743_600_000;
        let period = calendar.period(&Cycle::Year, start);
        let coverage = |period: &Period, share: u32| {
            let elapsed = Duration::from_millis(
                u64::try_from(period.range.end() - period.range.start()).expect("positive"),
            );
            Coverage {
                elapsed,
                measured: elapsed * share / 100,
                off: elapsed / 4,
            }
        };
        let parts: Vec<_> = calendar
            .split(&period, &Cycle::Day)
            .into_iter()
            .take(days)
            .enumerate()
            .map(|(index, period)| ReportPart {
                coverage: coverage(&period, if index == 1 { 0 } else { 75 }),
                period,
                sources: names
                    .iter()
                    .filter(|_| index != 1)
                    .enumerate()
                    .map(|(position, name)| {
                        let base = 1_234_567_891 * (index as u64 % 7 + 1);
                        SourceUsage {
                            source: SourceId::new(format!("net:{position}")),
                            name: (*name).to_owned(),
                            usage: Usage {
                                received: base / (position as u64 + 1),
                                transmitted: base / 10,
                                observed: Duration::from_secs(3600),
                                peak_received: Some(12_500_000.0),
                                peak_transmitted: Some(0.0),
                                uncertain: 0,
                            },
                        }
                    })
                    .collect(),
            })
            .collect();
        let period = calendar
            .days(parts[0].period.first_day, parts[days - 1].period.last_day())
            .expect("valid");
        Report {
            title: "Home".to_owned(),
            generated_at: start,
            coverage: coverage(&period, 70),
            period,
            parts,
            calendar,
        }
    }

    #[test]
    fn csv_and_json_add_up_to_the_report() {
        let report = report(31, &["Wi-Fi", "Ethernet"]);
        let total = report.total();
        assert!(total.received > 0);

        let csv = report.to_csv();
        let mut lines = csv.lines();
        let columns: Vec<_> = lines.next().expect("has a header").split(',').collect();
        let index = |name| columns.iter().position(|column| *column == name);
        let mut sums = [0_u64; 3];
        let mut rows = 0;
        for line in lines {
            let cells: Vec<_> = line.split(',').collect();
            assert_eq!(cells.len(), columns.len(), "{line}");
            for (sum, name) in
                sums.iter_mut()
                    .zip(["download_bytes", "upload_bytes", "total_bytes"])
            {
                let cell = cells[index(name).expect("has the column")];
                *sum += cell.parse::<u64>().unwrap_or(0);
            }
            rows += 1;
        }
        assert_eq!(rows, 30 * 2 + 1);
        assert_eq!(sums, [total.received, total.transmitted, total.total()]);

        let json: serde_json::Value = serde_json::from_str(&report.to_json()).expect("parses");
        assert_eq!(json["period"]["total"]["total"], total.total());
        assert_eq!(json["time_zone"], "Asia/Tashkent");
        assert_eq!(json["period"]["start_local"], "2027-01-01T00:00:00+05:00");
        assert_eq!(json["period"]["start_utc"], "2026-12-31T19:00:00Z");
        let parts: u64 = json["parts"]
            .as_array()
            .expect("is a list")
            .iter()
            .filter_map(|part| part["total"]["total"].as_u64())
            .sum();
        assert_eq!(parts, total.total());
    }

    #[test]
    fn a_day_without_measurements_is_empty_and_not_zero() {
        let report = report(3, &["Wi-Fi"]);
        let csv = report.to_csv();
        let line = csv.lines().nth(2).expect("has three days");
        assert!(
            line.contains("Asia/Tashkent,,,,,,,,,,,,86400.000,0.000"),
            "{line}"
        );
        let json: serde_json::Value = serde_json::from_str(&report.to_json()).expect("parses");
        assert!(json["parts"][1]["total"].is_null());
    }

    #[test]
    fn adapter_names_cannot_break_out_of_their_field() {
        assert_eq!(field("Wi-Fi"), "Wi-Fi");
        assert_eq!(field("a,\"b\""), "\"a,\"\"b\"\"\"");
        assert_eq!(field("=HYPERLINK(1,2)"), "\"'=HYPERLINK(1,2)\"");
        assert_eq!(field("-1"), "'-1");
    }

    #[test]
    fn the_file_name_states_the_period() {
        assert_eq!(
            report(31, &["Wi-Fi"]).file_name(ReportFormat::Pdf),
            "slothbar-usage-2027-01-01-to-2027-01-31.pdf"
        );
    }
}
