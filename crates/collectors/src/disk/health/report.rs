//! Takes apart what disks report about themselves. Safe, bounds-checked and tested on every system.

use slothbar_core::Reading;
use slothbar_core::disk::{DiskAttribute, DiskHealth, DiskKind, DiskWarning};

/// The size of the health reports of both `NVMe` and ATA disks.
pub const REPORT: usize = 512;
/// `NVMe` counts data in thousands of these, whatever block size the disk uses.
const NVME_UNIT: u64 = 1000 * 512;
const SECTOR: u64 = 512;
const GIB: u64 = 1 << 30;
const MIB_32: u64 = 32 << 20;
/// Over a hundred years. Some disks count something else where others count hours.
const MAX_HOURS: u64 = 1_000_000;

/// Up to eight bytes at `offset`, lowest first.
fn number(report: &[u8], offset: usize, length: usize) -> Option<u64> {
    let bytes = report.get(offset..offset.checked_add(length)?)?;
    Some(
        bytes
            .iter()
            .rev()
            .fold(0, |value, byte| value << 8 | u64::from(*byte)),
    )
}

/// Reject counters too large for a summary instead of inventing a total.
fn counter(report: &[u8], offset: usize) -> Option<u64> {
    let (low, high) = (number(report, offset, 8)?, number(report, offset + 8, 8)?);
    (high == 0).then_some(low)
}

/// Kelvin to degrees Celsius. Zero means that there is no such value.
fn celsius(kelvin: Option<u64>) -> Option<f32> {
    kelvin
        .filter(|kelvin| (200..500).contains(kelvin))
        .map(|kelvin| kelvin as f32 - 273.0)
}

fn plain(name: impl Into<String>, raw: u64) -> DiskAttribute {
    DiskAttribute {
        id: None,
        name: name.into(),
        value: None,
        worst: None,
        threshold: None,
        raw: Some(raw),
    }
}

/// Fills in the health log of an `NVMe` disk, page 2 of its logs. Returns whether it was one.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn nvme_health(disk: &mut DiskHealth, log: &[u8]) -> bool {
    let byte = |offset: usize| log.get(offset).copied();
    // A log of only zeros comes from drivers that do not know the question.
    let (Some(flags), Some(used), true) = (
        byte(0),
        byte(5),
        log.len() >= REPORT
            && log[..REPORT].iter().any(|b| *b != 0)
            && log[..REPORT].iter().any(|b| *b != 255),
    ) else {
        return false;
    };
    let warnings = [
        (0, DiskWarning::SpareLow),
        (1, DiskWarning::Temperature),
        (2, DiskWarning::Unreliable),
        (3, DiskWarning::ReadOnly),
        (4, DiskWarning::BackupFailed),
    ];
    disk.warnings = Reading::Available(
        warnings
            .into_iter()
            .filter(|(bit, _)| flags & (1 << bit) != 0)
            .map(|(_, warning)| warning)
            .chain((flags & !31 != 0).then_some(DiskWarning::Other))
            .collect(),
    );
    disk.temperature_celsius = Reading::from_option(celsius(number(log, 1, 2)));
    disk.spare_percent = Reading::from_option(byte(3).filter(|share| *share <= 100));
    disk.spare_threshold_percent = Reading::from_option(byte(4).filter(|share| *share <= 100));
    // It can go on to 255.
    disk.life_left_percent = Reading::Available(100_u8.saturating_sub(used));
    let count = |offset| Reading::from_option(counter(log, offset));
    let data = |offset| {
        Reading::from_option(
            counter(log, offset)
                .filter(|n| *n != 0)
                .and_then(|units| units.checked_mul(NVME_UNIT)),
        )
    };
    disk.read_bytes = data(32);
    disk.written_bytes = data(48);
    disk.power_cycles = count(112);
    disk.power_on_hours = count(128);
    disk.unsafe_shutdowns = count(144);
    disk.media_errors = count(160);
    let mut attributes = vec![
        plain("Critical warnings (bits)", flags.into()),
        plain(
            "Composite temperature (K)",
            number(log, 1, 2).expect("complete report"),
        ),
        plain("Available spare (%)", log[3].into()),
        plain("Spare threshold (%)", log[4].into()),
        plain("Rated endurance used in percent", u64::from(used)),
        plain("Endurance group warnings (bits)", log[6].into()),
    ];
    for (name, offset) in [
        ("Data units read", 32),
        ("Data units written", 48),
        ("Power cycles", 112),
        ("Power-on hours", 128),
        ("Unsafe shutdowns", 144),
        ("Media errors", 160),
        ("Reads asked for", 64),
        ("Writes asked for", 80),
        ("Minutes the controller was busy", 96),
        ("Entries in the error log", 176),
    ] {
        attributes.extend(counter(log, offset).map(|raw| plain(name, raw)));
    }
    for (name, offset) in [
        ("Thermal management 1 transitions", 216),
        ("Thermal management 2 transitions", 220),
        ("Thermal management 1 seconds", 224),
        ("Thermal management 2 seconds", 228),
        ("Minutes above the warning temperature", 192),
        ("Minutes above the critical temperature", 196),
    ] {
        attributes.extend(number(log, offset, 4).map(|raw| plain(name, raw)));
    }
    for sensor in 0..8 {
        if let Some(heat) = celsius(number(log, 200 + sensor * 2, 2)) {
            let name = format!("Temperature sensor {} in °C", sensor + 1);
            if heat < 0.0 {
                attributes.push(plain(
                    format!("Temperature sensor {} in K", sensor + 1),
                    (heat + 273.0) as u64,
                ));
            } else {
                attributes.push(plain(name, heat as u64));
            }
        }
    }
    disk.attributes = attributes;
    true
}

/// Fills in the temperature limit from the description of an `NVMe` controller.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn nvme_controller(disk: &mut DiskHealth, identify: &[u8]) {
    let (warning, critical) = (number(identify, 266, 2), number(identify, 268, 2));
    disk.temperature_limit_celsius = Reading::from_option(celsius(warning).or(celsius(critical)));
}

/// The attributes in the health data of an ATA disk, or none if the data is not valid.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ata_attributes(data: &[u8]) -> Vec<DiskAttribute> {
    let Some(data) = data.get(..REPORT) else {
        return Vec::new();
    };
    // All bytes add up to zero. Anything else is not such a report.
    if data.iter().fold(0_u8, |sum, byte| sum.wrapping_add(*byte)) != 0 {
        return Vec::new();
    }
    data[2..362]
        .as_chunks::<12>()
        .0
        .iter()
        .filter(|entry| entry[0] != 0)
        .map(|entry| DiskAttribute {
            id: Some(entry[0]),
            name: attribute_name(entry[0]).to_owned(),
            value: Some(entry[3]),
            worst: Some(entry[4]),
            threshold: None,
            raw: number(entry, 5, 6),
        })
        .collect()
}

/// Draws conclusions from the attributes of an ATA disk.
///
/// Only the meaning of a few attributes is the same for all makers. What is known for one maker
/// only is used for its disks, and everything else stays in the list without an interpretation.
pub fn ata_conclusions(disk: &mut DiskHealth, attributes: Vec<DiskAttribute>) {
    let find = |id: u8| attributes.iter().find(|entry| entry.id == Some(id));
    // Some makers keep other numbers in the upper bytes.
    let low = |id: u8| {
        let raw = find(id)?.raw? & 0xffff_ffff;
        (raw != 0xffff_ffff).then_some(raw)
    };
    let fill = |reading: &mut Reading<u64>, value: Option<u64>| {
        if let (None, Some(value)) = (reading.value(), value) {
            *reading = Reading::Available(value);
        }
    };
    let maker = Maker::of(&disk.name);
    // Attribute 9 can count minutes, seconds or other units. Prefer ATA
    // statistics and use a raw count of hours only with a known profile.
    if maker != Maker::Unknown {
        fill(
            &mut disk.power_on_hours,
            low(9).filter(|hours| *hours < MAX_HOURS),
        );
    }
    fill(&mut disk.power_cycles, low(12));
    fill(&mut disk.unsafe_shutdowns, low(174));
    fill(&mut disk.reallocated_sectors, low(5));
    fill(&mut disk.pending_sectors, low(197));
    fill(&mut disk.uncorrectable_sectors, low(198));
    if disk.temperature_celsius.value().is_none() {
        let heat = [194, 190].into_iter().find_map(|id| {
            let degrees = find(id)?.raw? & 0xff;
            (1..120).contains(&degrees).then_some(degrees as f32)
        });
        if let Some(heat) = heat {
            disk.temperature_celsius = Reading::Available(heat);
        }
    }
    let bytes = |(id, unit): (u8, u64)| find(id).and_then(|entry| entry.raw?.checked_mul(unit));
    fill(
        &mut disk.written_bytes,
        maker.written().iter().copied().find_map(bytes),
    );
    fill(
        &mut disk.read_bytes,
        maker.read().iter().copied().find_map(bytes),
    );
    if disk.kind != DiskKind::HardDisk && disk.life_left_percent.value().is_none() {
        let life = match maker {
            // It counts up in the second byte.
            Maker::WesternDigital => find(230)
                .and_then(|entry| 100_u64.checked_sub(entry.raw? >> 8 & 0xff))
                .and_then(|left| u8::try_from(left).ok()),
            _ => maker
                .life()
                .and_then(find)
                .and_then(|entry| entry.value)
                .filter(|left| *left <= 100),
        };
        if let Some(left) = life {
            disk.life_left_percent = Reading::Available(left);
        }
    }
    disk.attributes = attributes;
}

/// Makers whose solid-state disks count in a known way.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Maker {
    Samsung,
    Micron,
    Intel,
    Kingston,
    KingstonKc600,
    WesternDigital,
    Seagate,
    Unknown,
}

impl Maker {
    fn of(model: &str) -> Self {
        let model = model.to_uppercase();
        let starts = |names: &[&str]| names.iter().any(|name| model.starts_with(name));
        // A maker's name alone is not a unit. Do not apply SATA SSD conversions
        // to other products sold under the same brand.
        if starts(&["SAMSUNG SSD 8", "SAMSUNG SSD 7", "MZ7"]) {
            Self::Samsung
        } else if starts(&["CRUCIAL MX", "MICRON 5", "MICRON 1100"])
            || (model.starts_with("CT") && model.contains("MX500SSD"))
        {
            Self::Micron
        } else if starts(&["INTEL SSDSC"]) {
            Self::Intel
        } else if model.contains("SKC600") {
            Self::KingstonKc600
        } else if starts(&["KINGSTON SA400"]) {
            Self::Kingston
        } else if starts(&["WDC WDS", "WDC  WDS", "WD BLUE SA510"]) {
            Self::WesternDigital
        } else if starts(&["ST1000DM", "ST2000DM", "ST3000DM", "ST4000DM"]) {
            Self::Seagate
        } else {
            Self::Unknown
        }
    }

    /// The attributes that count what was written, with the bytes that one stands for.
    const fn written(self) -> &'static [(u8, u64)] {
        match self {
            Self::Samsung | Self::Seagate => &[(241, SECTOR)],
            Self::Micron => &[(246, SECTOR)],
            Self::Intel => &[(241, MIB_32), (225, MIB_32)],
            Self::KingstonKc600 => &[(241, MIB_32)],
            Self::Kingston | Self::WesternDigital => &[(241, GIB)],
            Self::Unknown => &[],
        }
    }

    const fn read(self) -> &'static [(u8, u64)] {
        match self {
            Self::Samsung | Self::Seagate => &[(242, SECTOR)],
            Self::Intel | Self::KingstonKc600 => &[(242, MIB_32)],
            Self::Kingston | Self::WesternDigital => &[(242, GIB)],
            Self::Micron | Self::Unknown => &[],
        }
    }

    /// The attribute whose rating is the life that is left in percent.
    const fn life(self) -> Option<u8> {
        match self {
            Self::Samsung => Some(177),
            Self::Micron => Some(202),
            Self::Intel => Some(233),
            Self::Kingston => Some(231),
            Self::KingstonKc600 => Some(169),
            Self::WesternDigital | Self::Seagate | Self::Unknown => None,
        }
    }
}

/// One value of the statistics that newer ATA disks keep in the same form, whoever made them.
#[cfg_attr(not(windows), allow(dead_code))]
fn statistic(page: &[u8], offset: usize, length: usize) -> Option<u64> {
    // The disk supports it, and the value is valid.
    const PRESENT: u8 = 0b1100_0000;
    let flags = *page.get(offset + 7)?;
    (flags & PRESENT == PRESENT)
        .then(|| number(page, offset, length))
        .flatten()
}

/// The pages of the statistics that [`ata_statistics`] reads.
#[cfg_attr(not(windows), allow(dead_code))]
pub const STATISTICS: [u8; 3] = [1, 5, 7];

/// Fills in one page of the statistics of an ATA disk with sectors of `sector` bytes.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ata_statistics(disk: &mut DiskHealth, number_of_page: u8, page: &[u8], sector: u64) {
    // Each page repeats its number.
    if page.get(2) != Some(&number_of_page) {
        return;
    }
    let available = |value: Option<u64>| value.map(Reading::Available);
    let set = |reading: &mut Reading<u64>, value| {
        if let Some(value) = available(value) {
            *reading = value;
        }
    };
    let bytes = |sectors: u64| (sector > 0).then_some(sector)?.checked_mul(sectors);
    let degrees = |offset| {
        let value = statistic(page, offset, 1)?;
        let value = f32::from((value as u8).cast_signed());
        (value > -60.0 && value < 126.0).then_some(value)
    };
    match number_of_page {
        1 => {
            set(&mut disk.power_cycles, statistic(page, 8, 4));
            set(&mut disk.power_on_hours, statistic(page, 16, 4));
            set(
                &mut disk.written_bytes,
                statistic(page, 24, 6).and_then(bytes),
            );
            set(&mut disk.read_bytes, statistic(page, 40, 6).and_then(bytes));
        }
        5 => {
            if let Some(heat) = degrees(8) {
                disk.temperature_celsius = Reading::Available(heat);
            }
            if let Some(limit) = degrees(88) {
                disk.temperature_limit_celsius = Reading::Available(limit);
            }
        }
        7 => {
            if let Some(used) = statistic(page, 8, 1) {
                disk.life_left_percent =
                    Reading::Available(100_u8.saturating_sub(u8::try_from(used).unwrap_or(100)));
            }
        }
        _ => {}
    }
}

/// The speed of a hard disk from the description of an ATA disk: `Some(0)` for a solid-state disk.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn ata_rotation(identify: &[u8]) -> Option<u32> {
    match number(identify, 217 * 2, 2)? {
        1 => Some(0),
        rpm @ 0x0401..=0xfffe => u32::try_from(rpm).ok(),
        _ => None,
    }
}

/// What an attribute of an ATA disk means, where makers agree well enough.
pub const fn attribute_name(id: u8) -> &'static str {
    match id {
        1 => "Read errors",
        2 => "Throughput",
        3 => "Time to spin up",
        4 => "Starts and stops",
        5 => "Replaced sectors",
        7 => "Seek errors",
        8 => "Seek speed",
        9 => "Hours switched on",
        10 => "Repeated attempts to spin up",
        11 => "Repeated calibrations",
        12 => "Times switched on",
        170 => "Reserve blocks",
        171 | 181 => "Failed writes",
        172 | 182 => "Failed erases",
        173 | 177 => "Wear of the cells",
        174 => "Sudden power losses",
        175 => "Protection against power loss",
        179 => "Reserve blocks used",
        183 => "Slowed connections",
        184 => "Errors inside the disk",
        187 => "Errors that were not corrected",
        188 => "Requests that took too long",
        189 => "Writes at the wrong height",
        190 => "Temperature of the air",
        191 => "Shocks",
        192 => "Emergency stops",
        193 => "Times the heads were parked",
        194 => "Temperature",
        195 => "Errors that were corrected",
        196 => "Attempts to replace sectors",
        197 => "Unreadable sectors",
        198 => "Uncorrectable sectors",
        199 => "Errors on the cable",
        200 => "Write errors",
        202 => "Life left",
        206 => "Write error rate",
        225 | 241 => "Data written",
        226 => "Wear in the last workload",
        230 | 231 | 233 => "Wear or life left",
        232 => "Reserve left",
        234 | 249 => "Data written to the cells",
        235 => "Power losses survived",
        240 => "Hours the heads were in use",
        242 => "Data read",
        246 => "Sectors written",
        250 => "Repeated reads",
        254 => "Falls",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::disk::DiskStatus;

    use super::*;

    fn put(report: &mut [u8], offset: usize, bytes: &[u8]) {
        report[offset..offset + bytes.len()].copy_from_slice(bytes);
    }

    fn nvme_log() -> Vec<u8> {
        let mut log = vec![0; REPORT];
        put(&mut log, 1, &(273_u16 + 45).to_le_bytes());
        put(&mut log, 3, &[100, 10, 6]);
        put(&mut log, 32, &70_000_000_u64.to_le_bytes());
        put(&mut log, 48, &40_000_000_u64.to_le_bytes());
        put(&mut log, 112, &842_u64.to_le_bytes());
        put(&mut log, 128, &3_120_u64.to_le_bytes());
        put(&mut log, 144, &17_u64.to_le_bytes());
        put(&mut log, 200, &(273_u16 + 52).to_le_bytes());
        log
    }

    #[test]
    fn reads_the_health_log_of_an_nvme_disk() {
        let mut disk = DiskHealth::default();
        assert!(nvme_health(&mut disk, &nvme_log()));
        assert_eq!(disk.life_left_percent, Reading::Available(94));
        assert_eq!(disk.written_bytes, Reading::Available(20_480_000_000_000));
        assert_eq!(disk.read_bytes, Reading::Available(35_840_000_000_000));
        assert_eq!(disk.temperature_celsius, Reading::Available(45.0));
        assert_eq!(disk.power_on_hours, Reading::Available(3_120));
        assert_eq!(disk.power_cycles, Reading::Available(842));
        assert_eq!(disk.unsafe_shutdowns, Reading::Available(17));
        assert_eq!(disk.media_errors, Reading::Available(0));
        assert_eq!(disk.verdict().status, Reading::Available(DiskStatus::Good));
        let sensor = disk.attributes.last().expect("has attributes");
        assert_eq!(
            (sensor.name.as_str(), sensor.raw),
            ("Temperature sensor 1 in °C", Some(52))
        );
    }

    #[test]
    fn warnings_and_an_endurance_over_100_percent_are_read() {
        let mut log = nvme_log();
        log[0] = 0b0000_1001;
        log[5] = 130;
        let mut disk = DiskHealth::default();
        assert!(nvme_health(&mut disk, &log));
        assert_eq!(disk.life_left_percent, Reading::Available(0));
        assert_eq!(
            disk.warnings,
            Reading::Available(vec![DiskWarning::SpareLow, DiskWarning::ReadOnly])
        );
        assert_eq!(disk.verdict().status, Reading::Available(DiskStatus::Bad));
    }

    #[test]
    fn unknown_or_overflowing_data_units_are_not_byte_totals() {
        let mut log = nvme_log();
        put(&mut log, 32, &0_u128.to_le_bytes());
        put(&mut log, 48, &u128::MAX.to_le_bytes());
        let mut disk = DiskHealth::default();
        assert!(nvme_health(&mut disk, &log));
        assert!(disk.read_bytes.value().is_none() && disk.written_bytes.value().is_none());
    }

    #[test]
    fn an_empty_or_short_log_is_not_a_healthy_disk() {
        let mut disk = DiskHealth::default();
        assert!(!nvme_health(&mut disk, &[0; REPORT]));
        assert!(!nvme_health(&mut disk, &nvme_log()[..100]));
        assert_eq!(disk, DiskHealth::default());
    }

    #[test]
    fn reads_the_temperature_limit_of_a_controller() {
        let mut identify = vec![0; 4096];
        let mut disk = DiskHealth::default();
        nvme_controller(&mut disk, &identify);
        assert_eq!(disk.temperature_limit_celsius, Reading::unsupported());
        put(&mut identify, 268, &(273_u16 + 90).to_le_bytes());
        nvme_controller(&mut disk, &identify);
        assert_eq!(disk.temperature_limit_celsius, Reading::Available(90.0));
        put(&mut identify, 266, &(273_u16 + 82).to_le_bytes());
        nvme_controller(&mut disk, &identify);
        assert_eq!(disk.temperature_limit_celsius, Reading::Available(82.0));
    }

    /// ATA health data with attributes of an id, a rating and a number.
    fn ata(entries: &[(u8, u8, u64)]) -> Vec<u8> {
        let mut data = vec![0; REPORT];
        data[0] = 16;
        for (index, (id, value, raw)) in entries.iter().enumerate() {
            let at = 2 + index * 12;
            put(&mut data, at, &[*id, 0, 0, *value, *value]);
            put(&mut data, at + 5, &raw.to_le_bytes()[..6]);
        }
        let sum = data.iter().fold(0_u8, |sum, byte| sum.wrapping_add(*byte));
        data[511] = sum.wrapping_neg();
        data
    }

    fn conclude(name: &str, kind: DiskKind, entries: &[(u8, u8, u64)]) -> DiskHealth {
        let mut disk = DiskHealth {
            name: name.to_owned(),
            kind,
            failure_predicted: Reading::Available(false),
            ..DiskHealth::default()
        };
        ata_conclusions(&mut disk, ata_attributes(&ata(entries)));
        disk
    }

    #[test]
    fn reads_a_hard_disk_with_damaged_sectors() {
        let entries = [
            (5, 100, 8),
            (9, 70, 26_400),
            (12, 99, 1_930),
            // The upper bytes hold the lowest and highest temperature.
            (194, 112, 0x0000_002d_0012_0026),
            (197, 200, 2),
            (241, 100, 1_000_000),
        ];
        let disk = conclude("ST2000DM008-2FR102", DiskKind::HardDisk, &entries);
        assert_eq!(disk.reallocated_sectors, Reading::Available(8));
        assert_eq!(disk.pending_sectors, Reading::Available(2));
        assert_eq!(disk.power_on_hours, Reading::Available(26_400));
        assert_eq!(disk.temperature_celsius, Reading::Available(38.0));
        assert_eq!(disk.written_bytes, Reading::Available(512_000_000));
        assert!(disk.life_left_percent.value().is_none());
        let verdict = disk.verdict();
        assert_eq!(verdict.status, Reading::Available(DiskStatus::Caution));
        assert_eq!(verdict.findings.len(), 2);
    }

    #[test]
    fn totals_use_the_unit_of_the_maker_and_stay_open_without_one() {
        let entries = [(177, 91, 88), (231, 80, 0), (241, 99, 2_048), (242, 99, 4)];
        let samsung = conclude("Samsung SSD 870 EVO 1TB", DiskKind::Ssd, &entries);
        assert_eq!(samsung.life_left_percent, Reading::Available(91));
        assert_eq!(samsung.written_bytes, Reading::Available(1 << 20));
        let kingston = conclude("KINGSTON SA400S37480G", DiskKind::Ssd, &entries);
        assert_eq!(kingston.life_left_percent, Reading::Available(80));
        assert_eq!(kingston.written_bytes, Reading::Available(2 << 40));
        let unknown = conclude("NoName SSD", DiskKind::Ssd, &entries);
        assert!(unknown.life_left_percent.value().is_none());
        assert!(unknown.written_bytes.value().is_none());
        assert_eq!(unknown.attributes.len(), 4, "the numbers are still listed");
    }

    #[test]
    fn an_unrecognized_model_does_not_borrow_another_models_units() {
        let disk = conclude(
            "KINGSTON unknown",
            DiskKind::Ssd,
            &[(9, 100, 1234), (241, 100, 22), (231, 100, 0)],
        );
        assert!(disk.written_bytes.value().is_none());
        assert!(disk.power_on_hours.value().is_none());
        assert!(disk.life_left_percent.value().is_none());
        assert_eq!(disk.attributes.len(), 3);
    }

    #[test]
    fn damaged_health_data_is_not_used() {
        let mut data = ata(&[(5, 100, 8)]);
        data[100] ^= 1;
        assert!(ata_attributes(&data).is_empty());
        assert!(ata_attributes(&data[..300]).is_empty());
        assert!(ata_attributes(&[0; REPORT]).is_empty());
    }

    #[test]
    fn common_statistics_come_before_the_habits_of_makers() {
        const VALID: u8 = 0b1100_0000;
        let mut general = vec![0; REPORT];
        general[2] = 1;
        put(&mut general, 16, &[200, 0, 0, 0, 0, 0, 0, VALID]);
        put(&mut general, 24, &[0, 0, 1, 0, 0, 0, 0, VALID]);
        // Supported, but without a valid value.
        put(&mut general, 40, &[9, 0, 0, 0, 0, 0, 0, 0b1000_0000]);
        let mut flash = vec![0; REPORT];
        flash[2] = 7;
        put(&mut flash, 8, &[12, 0, 0, 0, 0, 0, 0, VALID]);
        let mut disk = DiskHealth {
            name: "Samsung SSD".to_owned(),
            ..DiskHealth::default()
        };
        ata_statistics(&mut disk, 1, &general, 512);
        ata_statistics(&mut disk, 7, &flash, 512);
        ata_statistics(&mut disk, 5, &flash, 512);
        ata_conclusions(
            &mut disk,
            ata_attributes(&ata(&[(177, 50, 1), (241, 1, 1)])),
        );
        assert_eq!(disk.power_on_hours, Reading::Available(200));
        assert_eq!(disk.written_bytes, Reading::Available(65_536 * 512));
        assert_eq!(disk.life_left_percent, Reading::Available(88));
        assert!(disk.read_bytes.value().is_none());
    }

    #[test]
    fn tells_solid_state_from_spinning() {
        let mut identify = vec![0; REPORT];
        assert_eq!(ata_rotation(&identify), None);
        put(&mut identify, 434, &1_u16.to_le_bytes());
        assert_eq!(ata_rotation(&identify), Some(0));
        put(&mut identify, 434, &7_200_u16.to_le_bytes());
        assert_eq!(ata_rotation(&identify), Some(7_200));
    }
}
