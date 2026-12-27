//! Compact metric widgets.

pub mod compact;
pub mod presets;

use slothbar_core::layout::{Layout, Metric, MetricItem, Placement};
use slothbar_core::settings::Settings;
use slothbar_core::units::{RateUnit, UnitFormat};
use slothbar_core::{Reading, Snapshot, Timestamp, Topic, Unavailable, UnavailableKind};

/// The topic that measures `metric`, if one exists.
#[must_use]
pub const fn topic(metric: Metric) -> Option<Topic> {
    match metric {
        // The processor reports its temperature together with its load.
        Metric::Cpu | Metric::Temperature => Some(Topic::Cpu),
        Metric::Gpu => Some(Topic::Gpu),
        Metric::Memory => Some(Topic::Memory),
        Metric::Download | Metric::Upload => Some(Topic::Network),
        Metric::Disk => Some(Topic::DiskActivity),
        Metric::Battery => Some(Topic::Battery),
        Metric::Latency => Some(Topic::Quality),
        Metric::Quota | Metric::Clock => None,
    }
}

/// The short visible label of `metric`.
#[must_use]
pub const fn label(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "CPU",
        Metric::Gpu => "GPU",
        Metric::Memory => "RAM",
        Metric::Download => "↓",
        Metric::Upload => "↑",
        Metric::Disk => "Disk",
        Metric::Temperature => "Temp",
        Metric::Battery => "Battery",
        Metric::Latency => "Ping",
        Metric::Quota => "Quota",
        Metric::Clock => "Clock",
    }
}

/// The name of `metric` for assistive technology.
#[must_use]
pub const fn accessible_name(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "Processor use",
        Metric::Gpu => "Graphics use",
        Metric::Memory => "Memory use",
        Metric::Download => "Download speed",
        Metric::Upload => "Upload speed",
        Metric::Disk => "Disk activity",
        Metric::Temperature => "Processor temperature",
        Metric::Battery => "Battery charge",
        Metric::Latency => "Internet latency",
        Metric::Quota => "Data quota",
        Metric::Clock => "Clock",
    }
}

/// The current value of `metric` as text, or the reason there is none.
#[must_use]
pub fn value_text(
    metric: Metric,
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
) -> Reading<String> {
    item_text(
        &MetricItem::new(metric, Placement::Hidden),
        snapshot,
        now,
        settings,
    )
}

/// Like [`value_text`], with the number of decimals the user chose for this item.
#[must_use]
pub fn item_text(
    item: &MetricItem,
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
) -> Reading<String> {
    let metric = item.metric;
    let max_age = |topic| settings.sampling.max_age(topic);
    let digits = usize::from(item.decimals.unwrap_or(0).min(3));
    let percent = |value: f32| format!("{value:.digits$}%");
    let units = UnitFormat {
        precision: item.decimals.unwrap_or(settings.units.precision),
        ..settings.units
    };
    match metric {
        Metric::Cpu => match snapshot.cpu.fresh(now, max_age(Topic::Cpu)) {
            Reading::Available(cpu) => cpu.utilization.clone().map(percent),
            Reading::Unavailable(reason) => reason.into(),
        },
        Metric::Memory => match snapshot.memory.fresh(now, max_age(Topic::Memory)) {
            Reading::Available(memory) => memory.used_percent().map(percent),
            Reading::Unavailable(reason) => reason.into(),
        },
        Metric::Gpu => match snapshot.gpu.fresh(now, max_age(Topic::Gpu)) {
            Reading::Available(gpu) => {
                let busiest = gpu
                    .devices
                    .iter()
                    .filter_map(|device| device.utilization.value().copied())
                    .reduce(f32::max);
                Reading::from_option(busiest).map(percent)
            }
            Reading::Unavailable(reason) => reason.into(),
        },
        Metric::Download | Metric::Upload => {
            match snapshot.network.fresh(now, max_age(Topic::Network)) {
                Reading::Available(network) => network.selected_rate().map(|rate| {
                    units.rate(if metric == Metric::Download {
                        rate.received
                    } else {
                        rate.transmitted
                    })
                }),
                Reading::Unavailable(reason) => reason.into(),
            }
        }
        Metric::Disk => match snapshot
            .disk_activity
            .fresh(now, max_age(Topic::DiskActivity))
        {
            Reading::Available(disks) => {
                // Always in bytes, as file managers show it.
                let bytes = UnitFormat {
                    rate: RateUnit::Bytes,
                    ..units
                };
                disks
                    .total_rate()
                    .map(|rate| bytes.rate(rate.read + rate.written))
            }
            Reading::Unavailable(reason) => reason.into(),
        },
        Metric::Temperature => match snapshot.cpu.fresh(now, max_age(Topic::Cpu)) {
            Reading::Available(cpu) => cpu
                .temperature_celsius
                .clone()
                .map(|celsius| units.temperature(celsius)),
            Reading::Unavailable(reason) => reason.into(),
        },
        Metric::Battery => match snapshot.battery.fresh(now, max_age(Topic::Battery)) {
            Reading::Available(sample) => match sample.batteries.as_slice() {
                [battery] => battery.charge_percent.clone().map(percent),
                [] => Unavailable::new(UnavailableKind::Unsupported)
                    .with_detail("This computer has no battery")
                    .into(),
                _ => Unavailable::new(UnavailableKind::Unsupported)
                    .with_detail("Several batteries cannot be shown as one percentage")
                    .into(),
            },
            Reading::Unavailable(reason) => reason.into(),
        },
        Metric::Latency => match snapshot.quality.fresh(now, max_age(Topic::Quality)) {
            Reading::Available(quality) => quality
                .latency_millis
                .clone()
                .map(|millis| format!("{millis:.0} ms")),
            Reading::Unavailable(reason) => reason.into(),
        },
        // The quota needs accounting data and the clock needs the local time zone. Neither is part
        // of a snapshot.
        Metric::Quota | Metric::Clock => Reading::unsupported(),
    }
}

/// Short text for a missing value. It never looks like a measurement.
#[must_use]
pub const fn missing_text(kind: UnavailableKind) -> &'static str {
    match kind {
        UnavailableKind::Pending => "…",
        UnavailableKind::Disconnected => "offline",
        UnavailableKind::PermissionDenied => "no access",
        UnavailableKind::Unsupported | UnavailableKind::Disabled => "n/a",
        UnavailableKind::Stale | UnavailableKind::Error => "error",
    }
}

/// Draws the visible metrics in a row and returns the one that was activated by pointer or
/// keyboard.
pub fn strip(
    ui: &mut egui::Ui,
    layout: &Layout,
    snapshot: &Snapshot,
    now: Timestamp,
    settings: &Settings,
) -> Option<Metric> {
    let mut activated = None;
    ui.horizontal_wrapped(|ui| {
        for item in layout
            .items
            .iter()
            .filter(|item| item.placement != Placement::Hidden)
        {
            let reading = value_text(item.metric, snapshot, now, settings);
            let (value, explanation) = match &reading {
                Reading::Available(text) => (text.as_str(), None),
                Reading::Unavailable(reason) => (missing_text(reason.kind), reason.detail.clone()),
            };
            let text = if item.label {
                format!("{} {value}", label(item.metric))
            } else {
                value.to_owned()
            };
            let mut response = ui.button(egui::RichText::new(text).monospace());
            if let Some(explanation) = explanation {
                response = response.on_hover_text(explanation.into_owned());
            }
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    format!("{}: {value}", accessible_name(item.metric)),
                )
            });
            if response.clicked() {
                activated = Some(item.metric);
            }
        }
    });
    activated
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use slothbar_core::sample::MemorySample;
    use slothbar_core::{Clock, ManualClock, Update};

    use super::*;

    #[test]
    fn missing_values_never_look_like_zero() {
        let clock = ManualClock::new(0);
        let mut snapshot = Snapshot::default();
        let text = |snapshot: &Snapshot, now| {
            value_text(Metric::Memory, snapshot, now, &Settings::default())
        };
        assert!(text(&snapshot, clock.now()).value().is_none());

        snapshot.apply(&Update {
            topic: Topic::Memory,
            at: clock.now(),
            took: Duration::ZERO,
            result: Ok(MemorySample {
                total: 200,
                used: 76,
                available: 124,
                ..MemorySample::default()
            }
            .into()),
        });
        assert_eq!(
            text(&snapshot, clock.now()),
            Reading::Available("38%".to_owned())
        );

        clock.advance(Settings::default().sampling.max_age(Topic::Memory) * 2);
        assert_eq!(
            text(&snapshot, clock.now())
                .reason()
                .map(|reason| reason.kind),
            Some(UnavailableKind::Stale)
        );
    }
}
