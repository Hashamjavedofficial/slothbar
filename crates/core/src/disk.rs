//! Details and health of disks, and the one place that judges them.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::reading::Reading;
use crate::source::SourceId;

/// A disk with this much of its rated endurance left, in percent, deserves attention.
pub const LOW_LIFE: u8 = 10;
/// Hard disks are built for up to 60 °C. They do not report a limit of their own.
pub const HOT_HARD_DISK: f32 = 60.0;

/// The health of all disks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskHealthSample {
    /// One entry per disk.
    pub disks: Vec<DiskHealth>,
}

impl DiskHealthSample {
    /// The disk that needs attention most. Among equal ones it is the first.
    #[must_use]
    pub fn worst(&self) -> Option<&DiskHealth> {
        self.disks.iter().reduce(|worst, disk| {
            let status = |disk: &DiskHealth| disk.verdict().status.value().copied();
            if status(disk) > status(worst) {
                disk
            } else {
                worst
            }
        })
    }
}

/// The last report on a UTC day. Only these fields can reach saved history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiskDay {
    /// Opaque drive identity.
    pub id: SourceId,
    /// Measurement time in Unix milliseconds.
    pub at: i64,
    /// Verdict when known.
    pub status: Option<DiskStatus>,
    /// Rated life remaining in percent.
    pub life: Option<u8>,
    /// Composite temperature in degrees Celsius.
    pub temperature: Option<f32>,
    /// Lifetime bytes written.
    pub written: Option<u64>,
    /// Lifetime bytes read.
    pub read: Option<u64>,
    /// Power-on hours.
    pub hours: Option<u64>,
    /// Error counts reported by this sample.
    pub errors: std::collections::BTreeMap<String, u64>,
    /// Out-of-range temperature, independent of other faults.
    pub hot: bool,
}

/// A changed counter, including decreases after a reset or sector recovery.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ErrorChange {
    /// Disk identity.
    pub id: SourceId,
    /// Time of the first report of the new value.
    pub at: i64,
    /// Counter name.
    pub counter: String,
    /// Last known value.
    pub before: u64,
    /// New value.
    pub after: u64,
}

/// Daily history and every observed change in error counts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskHistory {
    /// Daily measurements, oldest first.
    pub days: Vec<DiskDay>,
    /// Counter changes, latest first.
    pub changes: Vec<ErrorChange>,
}

/// What one disk reports about itself.
///
/// Totals count from the day the disk was made, and not from when `SlothBar` was installed.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DiskHealth {
    /// The same identity as in [`crate::sample::DiskActivity`].
    pub id: SourceId,
    /// The model, or another name if the disk does not tell it.
    pub name: String,
    /// No new report was taken. The displayed values must not enter history or trigger alerts.
    #[serde(default)]
    pub cached: bool,
    /// When the system last updated a cached report, in UTC milliseconds.
    #[serde(default)]
    pub reported_at: Option<i64>,
    /// What kind of disk it is.
    pub kind: DiskKind,
    /// How it is connected.
    pub interface: Reading<DiskInterface>,
    /// Firmware version.
    pub firmware: Reading<String>,
    /// Serial number. It identifies the computer's owner to the maker, so it never leaves memory:
    /// it is not saved, exported or written to the log.
    #[serde(skip)]
    pub serial: Reading<String>,
    /// Size in bytes.
    pub capacity: Reading<u64>,
    /// Where its volumes are mounted, such as `C:`.
    pub volumes: Vec<String>,
    /// Revolutions per minute of a hard disk.
    pub rotation_rpm: Reading<u32>,

    /// Rated endurance that is left, from 100 to 0.
    pub life_left_percent: Reading<u8>,
    /// Bytes that the computer has written to the disk over its life.
    pub written_bytes: Reading<u64>,
    /// Bytes that the computer has read from the disk over its life.
    pub read_bytes: Reading<u64>,
    /// Temperature now.
    pub temperature_celsius: Reading<f32>,
    /// The temperature from which the disk itself calls it too hot.
    pub temperature_limit_celsius: Reading<f32>,
    /// Hours switched on.
    pub power_on_hours: Reading<u64>,
    /// How often it was switched on.
    pub power_cycles: Reading<u64>,
    /// How often it lost power without warning.
    pub unsafe_shutdowns: Reading<u64>,
    /// Reserve blocks that are left, in percent.
    pub spare_percent: Reading<u8>,
    /// The reserve below which the disk warns, in percent.
    pub spare_threshold_percent: Reading<u8>,
    /// Errors in which the disk could not return the right data.
    pub media_errors: Reading<u64>,
    /// Damaged sectors that were replaced by reserve sectors.
    pub reallocated_sectors: Reading<u64>,
    /// Sectors that could not be read and wait for a decision.
    pub pending_sectors: Reading<u64>,
    /// Sectors that could not be corrected in a test.
    pub uncorrectable_sectors: Reading<u64>,
    /// Whether the disk itself expects to fail soon.
    pub failure_predicted: Reading<bool>,
    /// What the disk itself warns about. Empty if it is content.
    pub warnings: Reading<Vec<DiskWarning>>,
    /// Everything that the disk counts, as it reports it.
    pub attributes: Vec<DiskAttribute>,
}

// Payloads and snapshots can be debugged. Keep the serial out even there.
impl std::fmt::Debug for DiskHealth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiskHealth")
            .field("id", &self.id)
            .field("cached", &self.cached)
            .finish_non_exhaustive()
    }
}

/// Kinds of disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskKind {
    /// Flash memory.
    Ssd,
    /// Spinning platters.
    HardDisk,
    /// Made up by a virtual machine or by software, so it has no health of its own.
    Virtual,
    /// Not known.
    #[default]
    Other,
}

/// How a disk is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskInterface {
    /// `NVMe`.
    Nvme,
    /// SATA or its older parallel form.
    Sata,
    /// USB.
    Usb,
    /// SCSI or SAS.
    Scsi,
    /// Behind a RAID controller.
    Raid,
    /// A memory card or soldered flash memory.
    Card,
    /// Anything else.
    Other,
}

impl DiskInterface {
    /// The usual name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Nvme => "NVMe",
            Self::Sata => "SATA",
            Self::Usb => "USB",
            Self::Scsi => "SCSI",
            Self::Raid => "RAID",
            Self::Card => "Memory card",
            Self::Other => "Other",
        }
    }
}

/// What an `NVMe` disk warns about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskWarning {
    /// The reserve is used up.
    SpareLow,
    /// Too hot or too cold.
    Temperature,
    /// So many errors that the disk is no longer reliable.
    Unreliable,
    /// A critical warning that this version cannot interpret.
    Other,
    /// It does not accept writes any more.
    ReadOnly,
    /// Its protection against power loss failed.
    BackupFailed,
}

/// One value that a disk counts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskAttribute {
    /// The number of the attribute. `None` for `NVMe`, whose values have no numbers.
    pub id: Option<u8>,
    /// What it means, or an empty text if that is not known.
    pub name: String,
    /// The maker's rating, where higher is better.
    pub value: Option<u8>,
    /// The worst rating so far.
    pub worst: Option<u8>,
    /// The rating below which the disk counts as failing.
    pub threshold: Option<u8>,
    /// The number itself.
    pub raw: Option<u64>,
}

/// How a disk is doing. Ordered from good to bad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiskStatus {
    /// Nothing is wrong.
    Good,
    /// Worn or damaged. Make sure that there is a backup, and watch it.
    Caution,
    /// Failing. Save the data and replace it.
    Bad,
}

impl DiskStatus {
    /// The name that the interface shows.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Good => "Good",
            Self::Caution => "Caution",
            Self::Bad => "Bad",
        }
    }
}

/// A reason for the status of a disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// How serious it is.
    pub status: DiskStatus,
    /// What is wrong, as a short sentence.
    pub text: String,
}

/// The status of a disk and the reasons for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Verdict {
    /// The status. If the disk does not report its health, this says why, and is never `Good`.
    pub status: Reading<DiskStatus>,
    /// Why the status is not `Good`, the worst first.
    pub findings: Vec<Finding>,
}

impl DiskHealth {
    /// Extracts a historical reading without any identifying text or raw attributes.
    #[must_use]
    pub fn daily(&self, now: i64) -> Option<DiskDay> {
        let at = self.reported_at.unwrap_or(now);
        if self.cached
            || at > now
            || now.saturating_sub(at) > 3_600_000
            || self.kind == DiskKind::Virtual
        {
            return None;
        }
        let mut errors = std::collections::BTreeMap::new();
        for (name, reading) in [
            ("Media errors", &self.media_errors),
            ("Replaced sectors", &self.reallocated_sectors),
            ("Pending sectors", &self.pending_sectors),
            ("Uncorrectable sectors", &self.uncorrectable_sectors),
            ("Unsafe shutdowns", &self.unsafe_shutdowns),
        ] {
            if let Some(count) = reading.value() {
                errors.insert(name.to_owned(), *count);
            }
        }
        for a in &self.attributes {
            let name = match a.id {
                None if a.name == "Entries in the error log" || a.name == "num err log entries" => {
                    "Error log entries"
                }
                Some(199) => "Interface errors",
                Some(187) => "Reported uncorrectable errors",
                _ => continue,
            };
            if let Some(count) = a.raw {
                errors.insert(name.into(), count);
            }
        }
        let day = DiskDay {
            id: self.id.clone(),
            at,
            status: self.verdict().status.value().copied(),
            life: self.life_left_percent.value().copied(),
            temperature: self.temperature_celsius.value().copied(),
            written: self.written_bytes.value().copied(),
            read: self.read_bytes.value().copied(),
            hours: self.power_on_hours.value().copied(),
            errors,
            hot: self.temperature_warning(),
        };
        (day.status.is_some()
            || day.life.is_some()
            || day.temperature.is_some()
            || day.written.is_some()
            || day.read.is_some()
            || day.hours.is_some()
            || !day.errors.is_empty())
        .then_some(day)
    }

    /// Judges the disk. The window, the overlay, the command line and the warnings all use this, so
    /// they never disagree.
    #[must_use]
    pub fn verdict(&self) -> Verdict {
        let mut findings = Vec::new();
        let mut add = |status, text: String| findings.push(Finding { status, text });
        if self.failure_predicted.value() == Some(&true) {
            add(
                DiskStatus::Bad,
                "The disk itself expects to fail soon.".into(),
            );
        }
        for warning in self.warnings.value().into_iter().flatten() {
            let (status, text) = match warning {
                DiskWarning::Other => (
                    DiskStatus::Caution,
                    "The controller reports another critical warning.",
                ),
                DiskWarning::SpareLow => (DiskStatus::Bad, "The reserve blocks are used up."),
                DiskWarning::Unreliable => (
                    DiskStatus::Bad,
                    "The disk reports so many errors that it is no longer reliable.",
                ),
                DiskWarning::ReadOnly => {
                    (DiskStatus::Bad, "The disk does not accept writes any more.")
                }
                DiskWarning::BackupFailed => (
                    DiskStatus::Bad,
                    "The disk's protection against power loss has failed.",
                ),
                DiskWarning::Temperature => (
                    DiskStatus::Caution,
                    "The disk reports that its temperature is out of range.",
                ),
            };
            add(status, text.into());
        }
        self.judge_wear(&mut add);
        self.judge_errors(&mut add);
        if self.temperature_warning()
            && !self
                .warnings
                .value()
                .is_some_and(|v| v.contains(&DiskWarning::Temperature))
        {
            add(
                DiskStatus::Caution,
                "The disk is hotter than it should be.".into(),
            );
        }
        findings.sort_by_key(|finding| std::cmp::Reverse(finding.status));
        let status = match (findings.first(), self.says_how_it_is()) {
            (Some(worst), _) => Reading::Available(worst.status),
            (None, Ok(())) => Reading::Available(DiskStatus::Good),
            (None, Err(reason)) => reason,
        };
        Verdict { status, findings }
    }

    /// Includes the controller's own temperature warning, even on a failing disk.
    #[must_use]
    pub fn temperature_warning(&self) -> bool {
        let heat = self.temperature_celsius.value().copied();
        let limit = match self.temperature_limit_celsius.value() {
            Some(limit) => Some(*limit),
            None if self.kind == DiskKind::HardDisk => Some(HOT_HARD_DISK),
            None => None,
        };
        let told = self
            .warnings
            .value()
            .is_some_and(|warnings| warnings.contains(&DiskWarning::Temperature));
        told || matches!((heat,limit),(Some(heat),Some(limit)) if heat>=limit)
    }

    fn judge_wear(&self, add: &mut impl FnMut(DiskStatus, String)) {
        match self.life_left_percent.value() {
            Some(0) => add(
                DiskStatus::Caution,
                "The disk has reached the end of its rated endurance.".into(),
            ),
            Some(left) if *left <= LOW_LIFE => add(
                DiskStatus::Caution,
                format!("Only {left}% of the rated endurance is left."),
            ),
            _ => {}
        }
        if let (Some(spare), Some(threshold)) = (
            self.spare_percent.value(),
            self.spare_threshold_percent.value(),
        ) && (1..=99).contains(threshold)
            && spare <= threshold
            && !self
                .warnings
                .value()
                .is_some_and(|warnings| warnings.contains(&DiskWarning::SpareLow))
        {
            let status = if spare < threshold {
                DiskStatus::Bad
            } else {
                DiskStatus::Caution
            };
            add(
                status,
                format!("Only {spare}% of the reserve blocks are left."),
            );
        }
    }

    fn judge_errors(&self, add: &mut impl FnMut(DiskStatus, String)) {
        let count = |reading: &Reading<u64>| reading.value().copied().unwrap_or(0);
        let mut counted = |number: u64, one: &str, many: &str| match number {
            0 => {}
            1 => add(DiskStatus::Caution, format!("1 {one}")),
            _ => add(DiskStatus::Caution, format!("{number} {many}")),
        };
        counted(
            count(&self.media_errors),
            "time the disk could not return the right data.",
            "times the disk could not return the right data.",
        );
        // Solid-state disks replace worn blocks as a matter of course.
        if self.kind == DiskKind::HardDisk {
            counted(
                count(&self.pending_sectors),
                "sector cannot be read at the moment.",
                "sectors cannot be read at the moment.",
            );
            counted(
                count(&self.uncorrectable_sectors),
                "sector could not be corrected.",
                "sectors could not be corrected.",
            );
            counted(
                count(&self.reallocated_sectors),
                "damaged sector was replaced.",
                "damaged sectors were replaced.",
            );
        }
    }

    /// Whether the disk reports anything from which its health can be told.
    fn says_how_it_is(&self) -> Result<(), Reading<DiskStatus>> {
        if self.warnings.value().is_some() || self.failure_predicted.value().is_some() {
            return Ok(());
        }
        let reason = self.failure_predicted.reason().or(self.warnings.reason());
        Err(reason
            .cloned()
            .map_or_else(Reading::unsupported, Reading::Unavailable))
    }

    /// Hours of use that are left at the pace so far, from the rated endurance. `None` while too
    /// little is used up to tell.
    #[must_use]
    pub fn hours_left(&self) -> Option<u64> {
        let left = u64::from(*self.life_left_percent.value()?);
        let used = 100_u64.checked_sub(left)?;
        // Whole percents: one can be anything up to two.
        let hours = *self.power_on_hours.value()?;
        (used >= 3 && hours > 0).then(|| hours.saturating_mul(left) / used)
    }

    /// Everything about the disk as text, for a support request. Without the serial number.
    #[must_use]
    pub fn describe(&self, units: crate::units::UnitFormat) -> String {
        let mut text = format!("{}\n", self.name);
        let mut line = |name: &str, value: Option<String>| {
            if let Some(value) = value {
                let _ = writeln!(text, "{name}: {value}");
            }
        };
        let verdict = self.verdict();
        line(
            "Health",
            verdict.status.value().map(|status| status.name().into()),
        );
        if self.cached {
            line(
                "Reading",
                Some("Last report, current power state unavailable or asleep".into()),
            );
        }
        for (name, reason) in [
            ("Health", verdict.status.reason()),
            ("Total written", self.written_bytes.reason()),
            ("Total read", self.read_bytes.reason()),
            ("Life left", self.life_left_percent.reason()),
            ("Temperature", self.temperature_celsius.reason()),
            ("Hours on", self.power_on_hours.reason()),
        ] {
            if let Some(reason) = reason {
                line(
                    name,
                    Some(format!(
                        "Unavailable ({})",
                        reason.detail.as_deref().unwrap_or("not reported")
                    )),
                );
            }
        }
        for finding in &verdict.findings {
            line("Reason", Some(finding.text.clone()));
        }
        let number = |reading: &Reading<u64>| reading.value().map(u64::to_string);
        let percent = |reading: &Reading<u8>| reading.value().map(|share| format!("{share}%"));
        let bytes = |reading: &Reading<u64>| reading.value().map(|bytes| units.bytes(*bytes));
        let heat = |reading: &Reading<f32>| reading.value().map(|heat| units.temperature(*heat));
        line("Life left", percent(&self.life_left_percent));
        line("Total written", bytes(&self.written_bytes));
        line("Total read", bytes(&self.read_bytes));
        line("Temperature", heat(&self.temperature_celsius));
        line("Too hot from", heat(&self.temperature_limit_celsius));
        line("Hours on", number(&self.power_on_hours));
        line("Times switched on", number(&self.power_cycles));
        line("Sudden power losses", number(&self.unsafe_shutdowns));
        line("Media errors", number(&self.media_errors));
        line("Replaced sectors", number(&self.reallocated_sectors));
        line("Pending sectors", number(&self.pending_sectors));
        line("Uncorrectable sectors", number(&self.uncorrectable_sectors));
        line("Reserve", percent(&self.spare_percent));
        line("Reserve threshold", percent(&self.spare_threshold_percent));
        line(
            "Connection",
            self.interface.value().map(|i| i.name().into()),
        );
        line("Firmware", self.firmware.value().cloned());
        line("Size", bytes(&self.capacity));
        line(
            "Volumes",
            (!self.volumes.is_empty()).then(|| self.volumes.join(" ")),
        );
        for attribute in &self.attributes {
            let part = |value: Option<u8>| value.map_or_else(|| "-".into(), |v| v.to_string());
            let id = attribute.id.map(|id| format!("{id} ")).unwrap_or_default();
            let ratings = attribute.id.map(|_| {
                format!(
                    " (value {}, worst {}, limit {})",
                    part(attribute.value),
                    part(attribute.worst),
                    part(attribute.threshold)
                )
            });
            line(
                &format!("{id}{}", attribute.name),
                Some(format!(
                    "{}{}",
                    attribute
                        .raw
                        .map_or_else(|| "Unavailable (unknown unit)".into(), |n| n.to_string()),
                    ratings.unwrap_or_default()
                )),
            );
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reading::{Unavailable, UnavailableKind};

    fn healthy() -> DiskHealth {
        DiskHealth {
            kind: DiskKind::Ssd,
            warnings: Reading::Available(Vec::new()),
            life_left_percent: Reading::Available(97),
            spare_percent: Reading::Available(100),
            spare_threshold_percent: Reading::Available(10),
            media_errors: Reading::Available(0),
            temperature_celsius: Reading::Available(41.0),
            temperature_limit_celsius: Reading::Available(82.0),
            power_on_hours: Reading::Available(3_000),
            ..DiskHealth::default()
        }
    }

    fn status(disk: &DiskHealth) -> Option<DiskStatus> {
        disk.verdict().status.value().copied()
    }

    #[test]
    fn a_content_disk_is_good_without_reasons() {
        let verdict = healthy().verdict();
        assert_eq!(verdict.status, Reading::Available(DiskStatus::Good));
        assert!(verdict.findings.is_empty());
    }

    #[test]
    fn a_disk_that_reports_nothing_is_never_good() {
        let reason = Unavailable::new(UnavailableKind::PermissionDenied).with_detail("No access");
        let silent = DiskHealth {
            warnings: reason.clone().into(),
            failure_predicted: reason.clone().into(),
            life_left_percent: reason.clone().into(),
            ..DiskHealth::default()
        };
        assert_eq!(silent.verdict().status, Reading::Unavailable(reason));
    }

    #[test]
    fn the_worst_reason_comes_first_and_decides() {
        let disk = DiskHealth {
            life_left_percent: Reading::Available(4),
            warnings: Reading::Available(vec![DiskWarning::Temperature, DiskWarning::ReadOnly]),
            ..healthy()
        };
        let verdict = disk.verdict();
        assert_eq!(verdict.status, Reading::Available(DiskStatus::Bad));
        assert!(verdict.findings[0].text.contains("does not accept writes"));
        assert_eq!(verdict.findings.len(), 3);
    }

    #[test]
    fn wear_reserve_heat_and_errors_ask_for_caution() {
        let changes: [fn(&mut DiskHealth); 5] = [
            |disk| disk.life_left_percent = Reading::Available(10),
            |disk| disk.life_left_percent = Reading::Available(0),
            |disk| disk.spare_percent = Reading::Available(10),
            |disk| disk.media_errors = Reading::Available(1),
            |disk| disk.temperature_celsius = Reading::Available(82.0),
        ];
        for (index, change) in changes.iter().enumerate() {
            let mut disk = healthy();
            change(&mut disk);
            assert_eq!(status(&disk), Some(DiskStatus::Caution), "change {index}");
        }
        let mut disk = healthy();
        disk.life_left_percent = Reading::Available(11);
        assert_eq!(status(&disk), Some(DiskStatus::Good));
        disk.spare_percent = Reading::Available(9);
        assert_eq!(status(&disk), Some(DiskStatus::Bad));
    }

    #[test]
    fn replaced_sectors_matter_on_hard_disks_only() {
        let mut disk = DiskHealth {
            reallocated_sectors: Reading::Available(3),
            ..healthy()
        };
        assert_eq!(status(&disk), Some(DiskStatus::Good));
        disk.kind = DiskKind::HardDisk;
        let verdict = disk.verdict();
        assert_eq!(verdict.status, Reading::Available(DiskStatus::Caution));
        assert_eq!(verdict.findings[0].text, "3 damaged sectors were replaced.");
    }

    #[test]
    fn the_worst_disk_comes_forward_and_an_unknown_one_does_not() {
        let named = |name: &str, life| DiskHealth {
            name: name.to_owned(),
            life_left_percent: Reading::Available(life),
            ..healthy()
        };
        let unknown = DiskHealth::default();
        let sample = DiskHealthSample {
            disks: vec![unknown, named("new", 99), named("worn", 3), named("old", 5)],
        };
        assert_eq!(sample.worst().expect("has disks").name, "worn");
    }

    #[test]
    fn the_rest_of_its_life_follows_the_pace_so_far() {
        let mut disk = healthy();
        assert_eq!(disk.hours_left(), Some(3_000 * 97 / 3));
        disk.life_left_percent = Reading::Available(98);
        assert_eq!(disk.hours_left(), None, "too early to tell");
        disk.life_left_percent = Reading::Available(0);
        assert_eq!(disk.hours_left(), Some(0));
    }

    #[test]
    fn a_life_estimate_cannot_prove_health_and_sleep_does_not_advance_history() {
        let mut disk = DiskHealth {
            life_left_percent: Reading::Available(93),
            ..Default::default()
        };
        assert_eq!(status(&disk), None);
        disk.cached = true;
        assert_eq!(disk.daily(10_000), None);
        disk.cached = false;
        disk.reported_at = Some(10_000);
        assert_eq!(disk.daily(4_000_000), None);
        assert_eq!(disk.daily(20_000).expect("recent").at, 10_000);
    }

    #[test]
    fn the_serial_number_stays_out_of_text_and_exports() {
        let disk = DiskHealth {
            serial: Reading::Available("SECRET-1".to_owned()),
            ..healthy()
        };
        let text = disk.describe(crate::units::UnitFormat::default());
        let json = serde_json::to_string(&disk).expect("serializes");
        assert!(text.contains("Health: Good") && !text.contains("SECRET"));
        assert!(!json.contains("SECRET"));
        assert!(!format!("{disk:?}").contains("SECRET"));
    }
}
