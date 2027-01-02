//! What each overlay says, as plain data. Nothing here draws.

use std::sync::Arc;
use std::time::Duration;

use slothbar_core::disk::{DiskHealth, DiskHealthSample, DiskKind, DiskStatus};
use slothbar_core::overlay::{AppColumn, OverlayKind};
use slothbar_core::sample::{
    AdapterDetails, CoreKind, CpuSample, GpuClass, GpuDevice, GpuSample, InterfaceKind,
    MemoryPressure, MemorySample, NetworkSample, TransferRate,
};
use slothbar_core::settings::Settings;
use slothbar_core::speed::{SpeedTestPhase, SpeedTestStatus};
use slothbar_core::units::{RateUnit, UnitFormat};
use slothbar_core::{
    Reading, Slot, Snapshot, SourceId, Timestamp, Topic, Unavailable, UnavailableKind,
};
use slothbar_theme::{Icon, Metric};

use super::paint::{Level, Notice, age_text, duration_text, memory_text};
use super::table::{Column, engine_name};
use crate::value::disk_rate;

/// Traffic totals that come from the history database. The application loads them, because views
/// never query.
#[derive(Clone, Debug, Default)]
pub struct DataUsage {
    /// Bytes received and transmitted today.
    pub today: Reading<(u64, u64)>,
    /// Bytes in both directions this month or billing period.
    pub period: Reading<u64>,
    /// What the period is called, such as "December".
    pub period_name: String,
    /// Bytes left before the limit.
    pub quota_left: Reading<u64>,
    /// Bytes that programs read and wrote today. Disabled unless the user turned it on.
    pub disk_today: Reading<(u64, u64)>,
}

/// A small labeled value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fact {
    pub label: String,
    pub value: String,
    /// More detail, or why there is no value.
    pub hint: Option<String>,
}

impl Fact {
    fn new(label: impl Into<String>, reading: Reading<String>) -> Self {
        let (value, hint) = match reading {
            Reading::Available(value) => (value, None),
            Reading::Unavailable(reason) => (
                short_reason(reason.kind).to_owned(),
                reason.detail.map(std::borrow::Cow::into_owned),
            ),
        };
        Self {
            label: label.into(),
            value,
            hint,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint.get_or_insert(hint.into());
        self
    }
}

/// Stands for a value that this computer does not report. The tooltip says why.
pub(crate) const MISSING: &str = "–";

pub(crate) const fn short_reason(kind: UnavailableKind) -> &'static str {
    match kind {
        UnavailableKind::Pending => "…",
        UnavailableKind::Disabled => "Off",
        UnavailableKind::PermissionDenied => "No access",
        UnavailableKind::Disconnected => "Offline",
        UnavailableKind::Stale => "Old",
        UnavailableKind::Error => "Error",
        UnavailableKind::Unsupported => MISSING,
    }
}

/// The main reading, split so that the unit can be smaller.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Headline {
    pub metric: Metric,
    /// `None` when the surface's title already says it.
    pub label: Option<&'static str>,
    /// The column of the table that it is the total of. Clicking it sorts by that column.
    pub column: Option<AppColumn>,
    pub value: String,
    pub unit: String,
}

impl Headline {
    fn percent(metric: Metric, value: f32) -> Self {
        Self {
            metric,
            label: None,
            column: None,
            value: format!("{value:.0}"),
            unit: "%".to_owned(),
        }
    }
}

/// The part that only one overlay has.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Detail {
    None,
    /// Utilization of each logical processor, with its class.
    Cores(Vec<(Option<f32>, Option<CoreKind>)>),
    /// Utilization of each engine.
    Engines(Vec<(&'static str, Option<f32>)>),
    /// Parts of memory as fractions of the total. The rest is free.
    Memory {
        in_use: f32,
        compressed: Option<f32>,
        cached: Option<f32>,
    },
    /// How the disks are doing, and what was read and written in longer times.
    Disks {
        health: DisksHealth,
        text: String,
        hint: String,
        link: &'static str,
    },
    /// How the computer is connected.
    Connection {
        icon: Icon,
        address: Reading<String>,
        /// The address that others see, if the user turned the lookup on.
        public_address: Option<Reading<String>>,
        /// Whether privacy mode hides the addresses.
        hidden: bool,
        /// Type, signal, speed and uptime, the most important first.
        details: Vec<String>,
    },
}

/// How the disks are doing. They report it themselves.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DisksHealth {
    /// The disks that need attention most, at most [`DISKS_SHOWN`].
    pub rows: Vec<DiskRow>,
    /// How many disks have no row.
    pub more: usize,
    /// The most serious finding.
    pub finding: Option<(DiskStatus, String)>,
    /// Said in place of the rows: a short text and more detail.
    pub missing: Option<(String, Option<String>)>,
}

/// How many disks the overlay lists. The window lists all of them.
pub(crate) const DISKS_SHOWN: usize = 2;

/// One disk with its health.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DiskRow {
    pub id: SourceId,
    /// Where it is mounted, and its model.
    pub name: String,
    pub status: Option<DiskStatus>,
    /// Status, life left, bytes written in total, and temperature.
    pub cells: [String; 4],
    /// Said in place of the cells by a disk that reports none of them.
    pub silent: Option<String>,
    /// Everything in words.
    pub hint: String,
}

/// Everything above the application table, plus the footer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Content {
    pub icon: Icon,
    pub title: &'static str,
    pub subtitle: String,
    /// Empty when there has never been a reading.
    pub headlines: Vec<Headline>,
    pub facts: Vec<Fact>,
    /// Shown above the graph, or alone if there is no headline.
    pub notice: Option<Notice>,
    pub detail: Detail,
    /// How the numbers are counted.
    pub footer: String,
    /// When the main reading was measured.
    pub measured_at: Option<Timestamp>,
}

/// The newest value of a topic, even if it is old, and what to say if it is not current.
fn newest<T>(
    slot: &Slot<T>,
    now: Timestamp,
    settings: &Settings,
    topic: Topic,
    subject: &str,
) -> (Option<(Timestamp, Arc<T>)>, Option<Notice>) {
    let last = slot.last_good.clone();
    let notice = match slot.fresh(now, settings.sampling.max_age(topic)) {
        Reading::Available(_) => None,
        Reading::Unavailable(reason) => Some(match &last {
            Some((at, _)) => {
                let title = format!("Last updated {}", age_text(now.elapsed_since(*at)));
                let mut notice = Notice::new(Level::Warning, title);
                notice.detail = Some(if reason.kind == UnavailableKind::Stale {
                    "Measuring again. The graph shows the missing time as a gap".to_owned()
                } else {
                    explain(&reason, subject).detail.unwrap_or_default()
                });
                notice.recovery = reason.recovery.map(std::borrow::Cow::into_owned);
                notice
            }
            None => explain(&reason, subject),
        }),
    };
    (last, notice)
}

/// Turns a reason into a message. `subject` completes "… does not report", such as "This GPU".
pub(crate) fn explain(reason: &Unavailable, subject: &str) -> Notice {
    let (level, title, detail) = match reason.kind {
        UnavailableKind::Pending => (
            Level::Info,
            "Measuring".to_owned(),
            "The first figure needs two measurements and arrives in a moment.",
        ),
        UnavailableKind::Disabled => (
            Level::Info,
            "Turned off".to_owned(),
            "This measurement is turned off in Settings.",
        ),
        UnavailableKind::Unsupported => (
            Level::Unsupported,
            format!("{subject} does not report this"),
            "This computer has no source for it. Other readings keep working.",
        ),
        UnavailableKind::PermissionDenied => (
            Level::Locked,
            "Permission is needed".to_owned(),
            "The operating system did not let SlothBar read this.",
        ),
        UnavailableKind::Disconnected => (
            Level::Unsupported,
            "Not connected".to_owned(),
            "The device is not connected.",
        ),
        UnavailableKind::Stale => (
            Level::Warning,
            "No recent measurement".to_owned(),
            "SlothBar is trying again.",
        ),
        UnavailableKind::Error => (
            Level::Error,
            "This could not be read".to_owned(),
            "Other readings are not affected.",
        ),
    };
    let mut notice =
        Notice::new(level, title).detail(reason.detail.as_deref().unwrap_or(detail).to_owned());
    notice.recovery = reason.recovery.as_deref().map(str::to_owned);
    notice
}

/// The table's columns, in order.
pub(crate) const fn columns(kind: OverlayKind) -> &'static [Column] {
    match kind {
        OverlayKind::Cpu => {
            const {
                &[
                    Column::always(AppColumn::Cpu),
                    Column::always(AppColumn::Memory),
                    Column::from_width(AppColumn::Threads, 400),
                    Column::from_width(AppColumn::Pid, 360),
                ]
            }
        }
        OverlayKind::Gpu => {
            const {
                &[
                    Column::always(AppColumn::Gpu),
                    Column::from_width(AppColumn::Engine, 360),
                    Column::always(AppColumn::DedicatedMemory),
                    Column::from_width(AppColumn::SharedMemory, 470),
                    Column::from_width(AppColumn::Pid, 400),
                ]
            }
        }
        OverlayKind::Memory => {
            const {
                &[
                    Column::always(AppColumn::Memory),
                    Column::always(AppColumn::MemoryShare),
                    Column::from_width(AppColumn::Children, 400),
                    Column::from_width(AppColumn::Pid, 360),
                ]
            }
        }
        OverlayKind::Network => {
            const {
                &[
                    Column::always(AppColumn::Download),
                    Column::always(AppColumn::Upload),
                    Column::from_width(AppColumn::Transferred, 400),
                    Column::from_width(AppColumn::Connections, 420),
                    Column::from_width(AppColumn::Pid, 520),
                ]
            }
        }
        OverlayKind::Disk => {
            const {
                &[
                    Column::always(AppColumn::DiskRead),
                    Column::always(AppColumn::DiskWrite),
                    Column::always(AppColumn::DiskBoth),
                    Column::from_width(AppColumn::DiskTotal, 480),
                    Column::from_width(AppColumn::Pid, 540),
                ]
            }
        }
        OverlayKind::Inspector => {
            const {
                &[
                    Column::always(AppColumn::Cpu),
                    Column::always(AppColumn::Memory),
                    Column::from_width(AppColumn::Gpu, 420),
                    Column::from_width(AppColumn::Download, 480),
                    Column::from_width(AppColumn::Upload, 540),
                    Column::always(AppColumn::Pid),
                ]
            }
        }
    }
}

/// The parts that stay the same when there is no reading.
fn empty(icon: Icon, title: &'static str, notice: Option<Notice>) -> Content {
    Content {
        icon,
        title,
        subtitle: String::new(),
        headlines: Vec::new(),
        facts: Vec::new(),
        notice,
        detail: Detail::None,
        footer: String::new(),
        measured_at: None,
    }
}

pub(crate) fn cpu(snapshot: &Snapshot, now: Timestamp, settings: &Settings) -> Content {
    let (last, notice) = newest(&snapshot.cpu, now, settings, Topic::Cpu, "This processor");
    let mut content = empty(Icon::Cpu, "CPU", notice);
    let Some((at, cpu)) = last else {
        return content;
    };
    content.measured_at = Some(at);
    content.subtitle = cpu.model.value().cloned().unwrap_or_default();
    match &cpu.utilization {
        Reading::Available(value) => {
            content.headlines = vec![Headline::percent(Metric::Cpu, *value)];
        }
        Reading::Unavailable(reason) => {
            content
                .notice
                .get_or_insert(explain(reason, "This processor"));
        }
    }
    content.facts = vec![
        clock_fact(&cpu),
        Fact::new(
            "Temp",
            cpu.temperature_celsius
                .clone()
                .map(|celsius| settings.units.temperature(celsius)),
        ),
        cores_fact(&cpu),
    ];
    if let Reading::Available(watts) = cpu.power_watts {
        content.facts.push(Fact::new(
            "Power",
            Reading::Available(format!("{watts:.0} W")),
        ));
    }
    content.detail = Detail::Cores(
        cpu.logical
            .iter()
            .map(|cpu| (cpu.utilization.value().copied(), cpu.kind.value().copied()))
            .collect(),
    );
    content.footer = format!("CPU % is the share of all {} threads", cpu.logical.len());
    content
}

fn clock_fact(cpu: &CpuSample) -> Fact {
    let clocks: Vec<u64> = cpu
        .logical
        .iter()
        .filter_map(|cpu| cpu.frequency_mhz.value().copied())
        .filter(|mhz| *mhz > 0)
        .collect();
    if clocks.is_empty() {
        let reason = cpu
            .logical
            .iter()
            .find_map(|cpu| cpu.frequency_mhz.reason().cloned())
            .unwrap_or_else(|| Unavailable::new(UnavailableKind::Unsupported));
        return Fact::new("Clock", reason.into());
    }
    let average = clocks.iter().sum::<u64>() as f64 / clocks.len() as f64;
    Fact::new(
        "Clock",
        Reading::Available(format!("{:.2} GHz", average / 1000.0)),
    )
    .hint("Average of all threads")
}

fn cores_fact(cpu: &CpuSample) -> Fact {
    let threads = cpu.logical.len();
    let of_kind = |kind| {
        cpu.logical
            .iter()
            .filter(|cpu| cpu.kind.value() == Some(&kind))
            .count()
    };
    let (performance, efficiency) = (
        of_kind(CoreKind::Performance),
        of_kind(CoreKind::Efficiency),
    );
    let text = match cpu.physical_cores.value() {
        Some(cores) => format!("{cores} / {threads} threads"),
        None => format!("{threads} threads"),
    };
    let fact = Fact::new("Cores", Reading::Available(text));
    if performance > 0 && efficiency > 0 {
        fact.hint(format!(
            "{performance} threads on performance cores, {efficiency} on efficiency cores"
        ))
    } else {
        fact
    }
}

/// The device to show: the chosen one if it is present, and otherwise the one that `held`
/// remembers, the busiest one, or the first one.
///
/// Automatic selection matches the taskbar, which shows the busiest device. It is held while the
/// overlay is open, because a view that switches devices by itself cannot be read.
pub(crate) fn choose_gpu<'a>(
    gpu: &'a GpuSample,
    chosen: Option<&SourceId>,
    held: Option<&SourceId>,
) -> Option<&'a GpuDevice> {
    let find = |id: Option<&SourceId>| {
        id.and_then(|id| gpu.devices.iter().find(|device| device.id == *id))
    };
    find(chosen).or_else(|| find(held)).or_else(|| {
        let mut best = gpu.devices.first()?;
        for device in &gpu.devices {
            if device.utilization.value().copied().unwrap_or(-1.0)
                > best.utilization.value().copied().unwrap_or(-1.0)
            {
                best = device;
            }
        }
        Some(best)
    })
}

pub(crate) fn gpu(
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
    chosen: Option<&SourceId>,
    held: Option<&SourceId>,
) -> Content {
    let (last, notice) = newest(
        &snapshot.gpu,
        now,
        settings,
        Topic::Gpu,
        "This computer's GPU",
    );
    let mut content = empty(Icon::Gpu, "GPU", notice);
    let Some((at, sample)) = last else {
        return content;
    };
    let Some(device) = choose_gpu(&sample, chosen, held) else {
        content.notice.get_or_insert(
            Notice::new(Level::Unsupported, "No graphics processor was found")
                .detail("CPU, RAM and network readings keep working."),
        );
        return content;
    };
    let units = settings.units;
    content.measured_at = Some(at);
    content.subtitle.clone_from(&device.name);
    match &device.utilization {
        Reading::Available(value) => {
            content.headlines = vec![Headline::percent(Metric::Gpu, *value)];
        }
        Reading::Unavailable(reason) => {
            content.notice.get_or_insert(explain(reason, "This GPU"));
        }
    }
    let integrated = device.class.value() == Some(&GpuClass::Integrated);
    let used = device
        .dedicated_used
        .clone()
        .map(|bytes| match device.dedicated_total.value() {
            Some(total) => format!(
                "{} / {}",
                memory_text(units, bytes),
                memory_text(units, *total)
            ),
            None => memory_text(units, bytes),
        });
    content.facts = vec![
        Fact::new("VRAM", used),
        Fact::new(
            if integrated { "System RAM" } else { "Shared" },
            device
                .shared_used
                .clone()
                .map(|bytes| memory_text(units, bytes)),
        )
        .hint(if integrated {
            "This GPU has no memory of its own and uses the computer's RAM"
        } else {
            "Computer memory that the GPU is using"
        }),
        Fact::new(
            "Temp",
            device
                .temperature_celsius
                .clone()
                .map(|celsius| units.temperature(celsius)),
        ),
        Fact::new(
            "Clock",
            device.clock_mhz.clone().map(|mhz| format!("{mhz} MHz")),
        ),
        Fact::new(
            "Power",
            device
                .power_watts
                .clone()
                .map(|watts| format!("{watts:.0} W")),
        ),
        Fact::new(
            "Fan",
            device.fan_rpm.clone().map(|rpm| format!("{rpm} rpm")),
        ),
    ];
    if !device.engines.is_empty() {
        content.detail = Detail::Engines(
            device
                .engines
                .iter()
                .map(|engine| {
                    (
                        engine_name(engine.kind),
                        engine.utilization.value().copied(),
                    )
                })
                .collect(),
        );
    }
    content.footer = "GPU % is the busiest engine. Engines are never added together".to_owned();
    content
}

pub(crate) fn memory(snapshot: &Snapshot, now: Timestamp, settings: &Settings) -> Content {
    let (last, notice) = newest(
        &snapshot.memory,
        now,
        settings,
        Topic::Memory,
        "This computer",
    );
    let mut content = empty(Icon::Ram, "RAM", notice);
    let Some((at, memory)) = last else {
        return content;
    };
    let units = settings.units;
    content.measured_at = Some(at);
    content.subtitle = match memory.installed.value() {
        Some(installed) => format!("{} installed", memory_text(units, *installed)),
        None => format!("{} usable", memory_text(units, memory.total)),
    };
    if let Reading::Available(value) = memory.used_percent() {
        content.headlines = vec![Headline::percent(Metric::Ram, value)];
    }
    let bytes = |reading: &Reading<u64>| reading.clone().map(|bytes| memory_text(units, bytes));
    content.facts = vec![
        Fact::new(
            "In use",
            Reading::Available(memory_text(units, memory.used)),
        ),
        Fact::new(
            "Available",
            Reading::Available(memory_text(units, memory.available)),
        )
        .hint("What programs can still get, including reusable file cache"),
        Fact::new(
            "Swap",
            Reading::Available(if memory.swap_total == 0 {
                "None".to_owned()
            } else {
                memory_text(units, memory.swap_used)
            }),
        )
        .hint(format!(
            "{} of swap or page file set up",
            memory_text(units, memory.swap_total)
        )),
        Fact::new("Cached", bytes(&memory.cached)),
        Fact::new("Compressed", bytes(&memory.compressed)),
        Fact::new(
            "Pressure",
            memory.pressure.clone().map(|pressure| {
                match pressure {
                    MemoryPressure::Normal => "Normal",
                    MemoryPressure::Elevated => "Elevated",
                    MemoryPressure::High => "High",
                }
                .to_owned()
            }),
        ),
    ];
    content.detail = memory_parts(&memory);
    content
}

fn memory_parts(memory: &MemorySample) -> Detail {
    if memory.total == 0 {
        return Detail::None;
    }
    let part = |bytes: u64| (bytes as f64 / memory.total as f64) as f32;
    let compressed = memory
        .compressed
        .value()
        .map(|bytes| (*bytes).min(memory.used));
    Detail::Memory {
        in_use: part(memory.used - compressed.unwrap_or(0)),
        compressed: compressed.map(part),
        // Only cache that counts as available is separate from memory in use.
        cached: memory
            .cached
            .value()
            .map(|bytes| part((*bytes).min(memory.available))),
    }
}

/// Splits formatted text such as `32.4 Mbps` into its number and its unit.
fn split_unit(text: &str) -> (String, String) {
    text.split_once(' ').map_or_else(
        || (text.to_owned(), String::new()),
        |(value, unit)| (value.to_owned(), unit.to_owned()),
    )
}

pub(crate) fn network(
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
    usage: &DataUsage,
) -> Content {
    let (last, notice) = newest(
        &snapshot.network,
        now,
        settings,
        Topic::Network,
        "This computer",
    );
    let mut content = empty(Icon::Ethernet, "Network", notice);
    let Some((at, network)) = last else {
        return content;
    };
    let units = settings.units;
    content.measured_at = Some(at);
    content.subtitle = adapter_names(&network);
    match network.selected_rate() {
        Reading::Available(rate) => content.headlines = rate_headlines(rate, units),
        Reading::Unavailable(reason) => {
            let mut notice = explain(&reason, "This adapter");
            if reason.kind == UnavailableKind::Disconnected
                && let Reading::Available((received, transmitted)) = usage.today
            {
                notice.detail = Some(format!(
                    "{}. Today's total stays at {}.",
                    notice.detail.unwrap_or_default().trim_end_matches('.'),
                    units.bytes(received.saturating_add(transmitted))
                ));
            }
            content.notice.get_or_insert(notice);
        }
    }

    let quality = match snapshot
        .quality
        .fresh(now, settings.sampling.max_age(Topic::Quality))
    {
        _ if !settings.quality.enabled => Err(Unavailable::new(UnavailableKind::Disabled)
            .with_detail("Internet quality checks are off. You can turn them on in Settings")),
        Reading::Available(quality) => Ok(quality),
        Reading::Unavailable(reason) => Err(reason),
    };
    let (ping, loss) = match quality {
        Ok(quality) => (
            quality
                .latency_millis
                .clone()
                .map(|ms| format!("{ms:.0} ms")),
            quality
                .loss_percent
                .clone()
                .map(|loss| format!("{loss:.0}%")),
        ),
        Err(reason) => (reason.clone().into(), reason.into()),
    };
    let period = if usage.period_name.is_empty() {
        "This month"
    } else {
        &usage.period_name
    };
    // Related facts share a column, because a narrow window leaves out whole columns.
    content.facts = vec![
        Fact::new(
            "Today ↓",
            usage
                .today
                .clone()
                .map(|(received, _)| units.bytes(received)),
        ),
        Fact::new(period, usage.period.clone().map(|bytes| units.bytes(bytes))),
        Fact::new("Ping", ping),
        Fact::new(
            "Today ↑",
            usage
                .today
                .clone()
                .map(|(_, transmitted)| units.bytes(transmitted)),
        ),
        Fact::new(
            "Quota left",
            usage.quota_left.clone().map(|bytes| units.bytes(bytes)),
        ),
        Fact::new("Loss", loss),
    ];
    let (detail, icon) = connection(snapshot, &network, now, settings);
    content.detail = detail;
    content.icon = icon;
    content.footer = format!(
        "{}. Includes local transfers",
        network.selection.explanation
    );
    content
}

pub(crate) fn rate_headlines(rate: TransferRate, units: UnitFormat) -> Vec<Headline> {
    [
        (
            Metric::Download,
            "Download",
            AppColumn::Download,
            rate.received,
        ),
        (
            Metric::Upload,
            "Upload",
            AppColumn::Upload,
            rate.transmitted,
        ),
    ]
    .map(|(metric, label, column, rate)| {
        let (value, unit) = split_unit(&units.rate(rate));
        Headline {
            metric,
            label: Some(label),
            column: Some(column),
            value,
            unit,
        }
    })
    .into()
}

/// One rate of all disks. Disks are counted in bytes, whatever is chosen for the network.
pub(crate) fn disk_headline(
    label: &'static str,
    column: Option<AppColumn>,
    rate: f64,
    units: UnitFormat,
) -> Headline {
    let (value, unit) = split_unit(&disk_rate(rate, units));
    Headline {
        metric: Metric::Disk,
        label: Some(label),
        column,
        value,
        unit,
    }
}

pub(crate) fn disk(
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
    usage: &DataUsage,
) -> Content {
    let (last, notice) = newest(
        &snapshot.disk_activity,
        now,
        settings,
        Topic::DiskActivity,
        "This computer",
    );
    let mut content = empty(Icon::Disk, "Disk", notice);
    let Some((at, disks)) = last else {
        return content;
    };
    let units = settings.units;
    content.measured_at = Some(at);
    let names: Vec<&str> = disks
        .devices
        .iter()
        .map(|disk| disk.name.as_str())
        .collect();
    content.subtitle = names.join(", ");
    match disks.total_rate() {
        Reading::Available(rate) => {
            content.headlines = vec![
                disk_headline("Read", Some(AppColumn::DiskRead), rate.read, units),
                disk_headline("Write", Some(AppColumn::DiskWrite), rate.written, units),
            ];
        }
        Reading::Unavailable(reason) => {
            content
                .notice
                .get_or_insert(explain(&reason, "This computer"));
        }
    }

    // Disks work at the same time, so their shares are never added together.
    let busiest = disks
        .devices
        .iter()
        .filter_map(|disk| Some((*disk.busy_percent.value()?, disk)))
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let busy = match (&busiest, disks.devices.first()) {
        (Some((percent, _)), _) => Reading::Available(format!("{percent:.0}%")),
        (None, Some(disk)) => disk.busy_percent.clone().map(|_| String::new()),
        (None, None) => Reading::unsupported(),
    };
    let mut busy = Fact::new("Busy", busy);
    if let Some((_, disk)) = busiest {
        busy = busy.hint(format!("The busiest disk, {}", disk.name));
    }
    let age = settings.sampling.max_age(Topic::StorageCapacity);
    let storage = snapshot.storage_capacity.fresh(now, age);
    let free = storage.clone().map(|storage| {
        let free = storage.volumes.iter().map(|volume| volume.available);
        units.bytes(free.fold(0, u64::saturating_add))
    });
    let mut free = Fact::new("Free", free);
    if let Reading::Available(storage) = storage {
        let each = storage.volumes.iter().map(|volume| {
            format!(
                "{}: {} free of {}",
                volume.mount.trim_end_matches('\\').trim_end_matches(':'),
                units.bytes(volume.available),
                units.bytes(volume.total)
            )
        });
        free = free.hint(each.collect::<Vec<_>>().join("\n"));
    }
    content.facts = vec![busy, free];
    content.detail = disk_detail(snapshot, settings, usage);
    content.footer = if cfg!(windows) {
        "Programs: all files they use, also on the network and in memory"
    } else {
        "Programs: what really came from or went to a disk"
    }
    .to_owned();
    content
}

/// What the disks say about their health. It changes slowly, so the last reading counts even if it
/// is not quite new, as in the window.
fn disks_health(sample: &Reading<Arc<DiskHealthSample>>, units: UnitFormat) -> DisksHealth {
    let sample = match sample {
        Reading::Available(sample) => sample,
        Reading::Unavailable(reason) => {
            return DisksHealth {
                missing: Some((
                    no_health(reason.kind).to_owned(),
                    reason.detail.as_deref().map(str::to_owned),
                )),
                ..DisksHealth::default()
            };
        }
    };
    // Virtual disks have no health, so they only count if there is nothing else.
    let real = |disk: &&DiskHealth| disk.kind != DiskKind::Virtual;
    let mut disks: Vec<_> = sample.disks.iter().filter(real).collect();
    if disks.is_empty() {
        let text = match sample.disks.len() {
            0 => "No disk reports its health",
            1 => "This is a virtual disk, so it has no health of its own",
            _ => "These are virtual disks, so they have no health of their own",
        };
        return DisksHealth {
            missing: Some((text.to_owned(), None)),
            ..DisksHealth::default()
        };
    }
    // Stable, so disks that do equally well keep their order.
    disks.sort_by_key(|disk| std::cmp::Reverse(disk.verdict().status.value().copied()));
    let several = disks.len() > 1;
    DisksHealth {
        rows: disks
            .iter()
            .take(DISKS_SHOWN)
            .map(|disk| disk_row(disk, units))
            .collect(),
        more: disks.len().saturating_sub(DISKS_SHOWN),
        finding: disks[0].verdict().findings.into_iter().next().map(|found| {
            let of = if several {
                format!("{} ", short_disk_name(disks[0]))
            } else {
                String::new()
            };
            (found.status, format!("{of}{}", found.text))
        }),
        missing: None,
    }
}

const fn no_health(kind: UnavailableKind) -> &'static str {
    match kind {
        UnavailableKind::Pending => "Reading the health",
        UnavailableKind::Disabled => "Health is not measured",
        UnavailableKind::PermissionDenied => "No permission to read the health",
        UnavailableKind::Unsupported => "Health is not reported",
        UnavailableKind::Disconnected | UnavailableKind::Stale | UnavailableKind::Error => {
            "Health could not be read"
        }
    }
}

/// Its volumes, which people know better than the model.
fn short_disk_name(disk: &DiskHealth) -> String {
    if disk.volumes.is_empty() {
        format!("{}:", disk.name)
    } else {
        disk.volumes.join(" ")
    }
}

fn disk_row(disk: &DiskHealth, units: UnitFormat) -> DiskRow {
    let name = if disk.volumes.is_empty() {
        disk.name.clone()
    } else {
        format!("{} {}", disk.volumes.join(" "), disk.name)
    };
    let verdict = disk.verdict();
    let status = verdict.status.value().copied();
    let life = disk.life_left_percent.value();
    let written = disk.written_bytes.value();
    let heat = disk.temperature_celsius.value();
    let name = if disk.cached {
        format!("Last reading · {name}")
    } else {
        name
    };
    let mut hint = vec![name.clone()];
    if disk.cached {
        hint.push("Sleeping or power state unknown".to_owned());
    }
    match (&verdict.status, status) {
        (_, Some(status)) => hint.push(format!("Health: {}", status.name())),
        (Reading::Unavailable(reason), _) => {
            hint.push(no_health(reason.kind).to_owned());
            hint.extend(reason.detail.as_deref().map(str::to_owned));
        }
        (Reading::Available(_), None) => {}
    }
    hint.extend(verdict.findings.into_iter().map(|found| found.text));
    hint.extend(life.map(|left| format!("{left}% of its rated life left")));
    hint.extend(written.map(|n| format!("{} written in total (TBW)", units.bytes(*n))));
    let read = disk.read_bytes.value();
    hint.extend(read.map(|n| format!("{} read in total", units.bytes(*n))));
    hint.extend(heat.map(|heat| units.temperature(*heat)));
    let hours = disk.power_on_hours.value();
    hint.extend(hours.map(|hours| format!("Switched on for {hours} hours")));
    if status.is_some() {
        for (name, missing) in [
            ("Life left", disk.life_left_percent.reason()),
            ("TBW", disk.written_bytes.reason()),
            ("Temperature", disk.temperature_celsius.reason()),
        ] {
            if let Some(reason) = missing {
                let why = reason
                    .detail
                    .as_deref()
                    .unwrap_or("not reported by the drive or its driver");
                hint.push(format!("{name} unavailable ({why})"));
            }
        }
    }
    let silent = match &verdict.status {
        Reading::Unavailable(reason) if life.is_none() && written.is_none() && heat.is_none() => {
            Some(no_health(reason.kind).to_owned())
        }
        _ => None,
    };
    let or_missing = |text: Option<String>| text.unwrap_or_else(|| MISSING.to_owned());
    DiskRow {
        id: disk.id.clone(),
        name,
        status,
        cells: [
            or_missing(status.map(|status| status.name().to_owned())),
            or_missing(life.map(|left| format!("{left}%"))),
            or_missing(written.map(|n| units.bytes(*n))),
            or_missing(heat.map(|heat| units.temperature(*heat))),
        ],
        silent,
        hint: hint.join("\n"),
    }
}

fn disk_detail(snapshot: &Snapshot, settings: &Settings, usage: &DataUsage) -> Detail {
    let units = settings.units;
    let health = disks_health(&snapshot.disk_health.reading, units);
    if !settings.usage.record_disk_use {
        return Detail::Disks {
            health,
            text: "Totals by day and month are off".to_owned(),
            hint: "SlothBar can add up what each program reads and writes".to_owned(),
            link: "Set up",
        };
    }
    let text = match &usage.disk_today {
        Reading::Available((read, written)) => format!(
            "Today {} read, {} written",
            units.bytes(*read),
            units.bytes(*written)
        ),
        Reading::Unavailable(reason) if reason.kind == UnavailableKind::Pending => {
            "Adding up today".to_owned()
        }
        Reading::Unavailable(_) => "Today's total is not available".to_owned(),
    };
    Detail::Disks {
        health,
        text,
        hint: "What all programs together read and wrote".to_owned(),
        link: "By program",
    }
}

fn adapter_names(network: &NetworkSample) -> String {
    network
        .interfaces
        .iter()
        .filter(|interface| network.selection.ids.contains(&interface.id))
        .map(|interface| interface.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

const fn adapter_icon(kind: InterfaceKind) -> Icon {
    match kind {
        InterfaceKind::WiFi | InterfaceKind::Mobile => Icon::Wifi,
        InterfaceKind::Vpn => Icon::Vpn,
        _ => Icon::Ethernet,
    }
}

const fn adapter_kind(kind: InterfaceKind) -> &'static str {
    match kind {
        InterfaceKind::Ethernet => "Ethernet",
        InterfaceKind::WiFi => "Wi-Fi",
        InterfaceKind::Mobile => "Mobile",
        InterfaceKind::Vpn => "VPN",
        InterfaceKind::Virtual => "Virtual",
        InterfaceKind::Loopback => "Loopback",
        InterfaceKind::Unknown => "Adapter",
    }
}

fn connection(
    snapshot: &Snapshot,
    network: &NetworkSample,
    now: Timestamp,
    settings: &Settings,
) -> (Detail, Icon) {
    let Some(interface) = network
        .interfaces
        .iter()
        .find(|interface| network.selection.ids.contains(&interface.id))
    else {
        return (Detail::None, Icon::Ethernet);
    };
    let measured = snapshot
        .adapter_details
        .fresh(now, settings.sampling.max_age(Topic::AdapterDetails));
    let adapter: Reading<&AdapterDetails> = match &measured {
        Reading::Available(sample) => Reading::from_option(
            sample
                .adapters
                .iter()
                .find(|adapter| adapter.id == interface.id),
        ),
        Reading::Unavailable(reason) => reason.clone().into(),
    };
    let address = match adapter.value() {
        Some(adapter) => match &adapter.addresses {
            Reading::Available(addresses) => Reading::from_option(
                addresses
                    .iter()
                    .find(|address| address.address.is_ipv4())
                    .or_else(|| addresses.first())
                    .map(|address| address.address.to_string()),
            ),
            Reading::Unavailable(reason) => reason.clone().into(),
        },
        None => adapter
            .reason()
            .cloned()
            .map_or_else(Reading::unsupported, Into::into),
    };
    let mut details = vec![adapter_kind(interface.kind).to_owned()];
    if let Some(adapter) = adapter.value() {
        if let Reading::Available(signal) = adapter.wifi_signal_percent {
            details.push(format!("Signal {signal}%"));
        }
        if let Reading::Available(speed) = adapter.link_speed {
            details.push(link_speed(speed.receive));
        }
    }
    if let Reading::Available(since) = interface.connected_since {
        let up = u64::try_from(now.unix_millis.saturating_sub(since)).unwrap_or(0);
        details.push(format!("Up {}", duration_text(Duration::from_millis(up))));
    }
    (
        Detail::Connection {
            icon: adapter_icon(interface.kind),
            address,
            public_address: public_address(snapshot, now, settings),
            hidden: settings.privacy_mode,
            details,
        },
        adapter_icon(interface.kind),
    )
}

/// The IPv4 address, or the IPv6 address of a connection that has only that.
fn public_address(
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
) -> Option<Reading<String>> {
    if !settings.public_address.enabled {
        return None;
    }
    let max_age = settings.sampling.max_age(Topic::PublicAddress);
    Some(match snapshot.public_address.fresh(now, max_age) {
        Reading::Available(sample) => match (&sample.v4, &sample.v6) {
            (Reading::Unavailable(_), Reading::Available(v6)) => Reading::Available(v6.to_string()),
            (v4, _) => v4.clone().map(|v4| v4.to_string()),
        },
        Reading::Unavailable(reason) => reason.into(),
    })
}

/// What to say about speed tests: the running one, why the last one failed, or a recent result.
/// The second text is its age.
pub(crate) fn speed_test(
    status: &SpeedTestStatus,
    now: Timestamp,
    units: UnitFormat,
) -> Option<(String, String)> {
    const RECENT: Duration = Duration::from_secs(60 * 60);
    let rate = |bits_per_second: f64| units.rate(bits_per_second / 8.0);
    if let Some(running) = &status.running {
        let step = match running.phase {
            SpeedTestPhase::Connecting => "Connecting",
            SpeedTestPhase::Download => "Download",
            SpeedTestPhase::Upload => "Upload",
        };
        let speed = running.bits_per_second.map(rate).unwrap_or_default();
        return Some((
            format!("{step} {speed}").trim_end().to_owned(),
            String::new(),
        ));
    }
    if let Some(problem) = &status.problem {
        let detail = problem.detail.as_deref().unwrap_or("No result");
        return Some((detail.to_owned(), String::new()));
    }
    let latest = status.latest.as_ref()?;
    let age = u64::try_from(now.unix_millis.saturating_sub(latest.finished_at)).unwrap_or(0);
    let age = Duration::from_millis(age);
    if age > RECENT {
        return None;
    }
    let mut parts = Vec::new();
    for (arrow, speed) in [("↓", &latest.download), ("↑", &latest.upload)] {
        if let Reading::Available(speed) = speed {
            parts.push(format!("{arrow} {}", rate(*speed)));
        }
    }
    if let Reading::Available(latency) = latest.latency_millis {
        parts.push(format!("{latency:.0} ms"));
    }
    if parts.is_empty() {
        return None;
    }
    // The data limit ended it before the speed had settled.
    let rough = if latest.limited { "Roughly " } else { "" };
    Some((format!("{rough}{}", parts.join("  ")), age_text(age)))
}

/// Link speed in the units that adapters are sold with, whatever the user chose for transfers.
fn link_speed(bits_per_second: u64) -> String {
    UnitFormat {
        rate: RateUnit::Bits,
        precision: 0,
        ..UnitFormat::default()
    }
    .rate(bits_per_second as f64 / 8.0)
}

#[cfg(test)]
mod tests {
    use slothbar_core::sample::{GpuEngine, GpuEngineKind};
    use slothbar_core::{Clock, ManualClock, Update};

    use super::*;

    fn apply(
        snapshot: &mut Snapshot,
        clock: &ManualClock,
        topic: Topic,
        result: Result<slothbar_core::Payload, Unavailable>,
    ) {
        snapshot.apply(&Update {
            topic,
            at: clock.now(),
            took: Duration::ZERO,
            result,
        });
    }

    fn device(id: &str, utilization: Option<f32>) -> GpuDevice {
        GpuDevice {
            id: SourceId::new(id),
            name: format!("GPU {id}"),
            class: Reading::unsupported(),
            utilization: Reading::from_option(utilization),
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

    #[test]
    fn a_topic_without_a_sample_is_measuring_and_has_no_number() {
        let clock = ManualClock::new(0);
        let content = cpu(&Snapshot::default(), clock.now(), &Settings::default());
        assert!(content.headlines.is_empty());
        assert_eq!(content.notice.expect("explains").title, "Measuring");
    }

    #[test]
    fn a_failure_keeps_the_last_value_and_says_how_old_it_is() {
        let clock = ManualClock::new(0);
        let mut snapshot = Snapshot::default();
        let sample = MemorySample {
            total: 200,
            used: 76,
            available: 124,
            ..MemorySample::default()
        };
        apply(&mut snapshot, &clock, Topic::Memory, Ok(sample.into()));
        clock.advance(Duration::from_secs(14));
        let reason = Unavailable::new(UnavailableKind::Error).with_detail("The counter failed");
        apply(&mut snapshot, &clock, Topic::Memory, Err(reason));

        let content = memory(&snapshot, clock.now(), &Settings::default());
        assert_eq!(content.headlines[0].value, "38");
        let notice = content.notice.expect("warns");
        assert_eq!(notice.title, "Last updated 14 s ago");
        assert_eq!(notice.detail.as_deref(), Some("The counter failed"));
    }

    #[test]
    fn automatic_gpu_selection_starts_at_the_busiest_and_then_stays() {
        let sample = GpuSample {
            devices: vec![
                device("a", None),
                device("b", Some(4.0)),
                device("c", Some(9.0)),
            ],
        };
        let (a, b) = (SourceId::new("a"), SourceId::new("b"));
        let name = |chosen, held| choose_gpu(&sample, chosen, held).map(|gpu| gpu.name.as_str());
        assert_eq!(name(None, None), Some("GPU c"));
        assert_eq!(name(None, Some(&b)), Some("GPU b"));
        assert_eq!(name(Some(&a), Some(&b)), Some("GPU a"));
        // A chosen device that is gone falls back instead of showing nothing.
        assert_eq!(name(Some(&SourceId::new("gone")), None), Some("GPU c"));
        assert!(choose_gpu(&GpuSample::default(), None, None).is_none());
    }

    #[test]
    fn a_gpu_without_a_driver_counter_is_not_idle() {
        let clock = ManualClock::new(0);
        let mut snapshot = Snapshot::default();
        let mut silent = device("a", None);
        silent.engines.push(GpuEngine {
            kind: GpuEngineKind::ThreeD,
            utilization: Reading::unsupported(),
        });
        let sample = GpuSample {
            devices: vec![silent],
        };
        apply(&mut snapshot, &clock, Topic::Gpu, Ok(sample.into()));
        let content = gpu(&snapshot, clock.now(), &Settings::default(), None, None);
        assert!(content.headlines.is_empty());
        assert_eq!(content.detail, Detail::Engines(vec![("3D", None)]));
        assert_eq!(
            content.notice.expect("explains").title,
            "This GPU does not report this"
        );
    }

    #[test]
    fn memory_parts_never_exceed_the_total() {
        let parts = memory_parts(&MemorySample {
            total: 100,
            used: 60,
            available: 40,
            cached: Reading::Available(90),
            compressed: Reading::Available(10),
            ..MemorySample::default()
        });
        assert_eq!(
            parts,
            Detail::Memory {
                in_use: 0.5,
                compressed: Some(0.1),
                cached: Some(0.4)
            }
        );
    }
}
