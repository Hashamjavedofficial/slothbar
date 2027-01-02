//! How often things are measured.

use egui::Ui;
use slothbar_core::Topic;
use slothbar_core::sampling::{SamplingMode, SamplingPolicy};
use slothbar_theme::tokens::space;

use crate::View;
use crate::controls::{choice, field, note_below, option_row, show_focus};

const MODES: [(SamplingMode, &str, &str); 4] = [
    (
        SamplingMode::MaximumEfficiency,
        "Maximum efficiency",
        "Measures least often. Network totals stay complete, but short spikes can be missed.",
    ),
    (
        SamplingMode::Balanced,
        "Balanced",
        "Measures speeds and use every second, and slower things less often.",
    ),
    (
        SamplingMode::RealTime,
        "Real-time monitoring",
        "Measures more often, and uses more processor time.",
    ),
    (
        SamplingMode::Custom,
        "Custom",
        "Choose how often each thing is measured.",
    ),
];

/// Intervals that are offered, in milliseconds.
const INTERVALS: [u64; 10] = [
    500, 1_000, 2_000, 3_000, 5_000, 10_000, 30_000, 60_000, 300_000, 900_000,
];

pub(super) fn show(ui: &mut Ui, view: &View<'_>, sampling: &mut SamplingPolicy) {
    let palette = view.palette;
    for (mode, name, note) in MODES {
        let response = ui.radio(sampling.mode == mode, name);
        show_focus(ui, &response, palette);
        if response.clicked() && sampling.mode != mode {
            if mode == SamplingMode::Custom && sampling.custom_millis.is_empty() {
                // Start from what is in use, so that "Custom" changes nothing by itself.
                sampling.custom_millis = Topic::ALL
                    .iter()
                    .map(|&topic| (topic, millis(sampling, topic)))
                    .collect();
            }
            sampling.mode = mode;
        }
        note_below(ui, palette, note);
        ui.add_space(space::SM);
    }
    ui.add_space(space::SM);
    if sampling.mode == SamplingMode::Custom {
        intervals(ui, view, sampling);
    } else {
        option_row(
            ui,
            palette,
            "Measure less often on battery",
            "Uses maximum efficiency while the computer runs on its battery.",
            &mut sampling.save_on_battery,
        );
    }
}

fn millis(sampling: &SamplingPolicy, topic: Topic) -> u64 {
    u64::try_from(sampling.interval(topic, false).as_millis()).unwrap_or(u64::MAX)
}

fn intervals(ui: &mut Ui, view: &View<'_>, sampling: &mut SamplingPolicy) {
    for &topic in Topic::ALL {
        if !view.host.topics.contains(&topic) {
            continue;
        }
        let current = millis(sampling, topic);
        let mut chosen = current;
        // Some topics have a longest interval, beyond which their readings would be wrong.
        let allowed = |millis: u64| {
            let mut trial = sampling.clone();
            trial.custom_millis.insert(topic, millis);
            self::millis(&trial, topic) == millis
        };
        let mut options: Vec<u64> = INTERVALS.into_iter().filter(|&m| allowed(m)).collect();
        if !options.contains(&current) {
            options.push(current);
            options.sort_unstable();
        }
        let options: Vec<(u64, String)> = options
            .into_iter()
            .map(|millis| (millis, interval_name(millis)))
            .collect();
        let name = topic_name(topic);
        field(ui, view.palette, name, |ui| {
            choice(ui, view.palette, name, &options, &mut chosen);
        });
        if chosen != current {
            sampling.custom_millis.insert(topic, chosen);
        }
    }
}

const fn topic_name(topic: Topic) -> &'static str {
    match topic {
        Topic::Cpu => "CPU",
        Topic::Memory => "RAM",
        Topic::Network => "Network speed",
        Topic::Gpu => "GPU",
        Topic::DiskActivity => "Disk activity",
        Topic::DiskHealth => "Disk health",
        Topic::StorageCapacity => "Disk space",
        Topic::Sensors => "Sensors",
        Topic::Battery => "Battery",
        Topic::Processes => "Applications",
        Topic::ProcessGpu => "GPU by application",
        Topic::ProcessNetwork => "Network by application",
        Topic::Quality => "Internet quality",
        Topic::PublicAddress => "Public address",
        Topic::Connections => "Connections",
        Topic::AdapterDetails => "Adapter details",
    }
}

fn interval_name(millis: u64) -> String {
    match millis {
        1_000 => "Every second".to_owned(),
        60_000 => "Every minute".to_owned(),
        _ if millis.is_multiple_of(60_000) => format!("Every {} minutes", millis / 60_000),
        _ => format!("Every {} s", millis as f64 / 1000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_read_naturally() {
        assert_eq!(interval_name(500), "Every 0.5 s");
        assert_eq!(interval_name(1_000), "Every second");
        assert_eq!(interval_name(2_000), "Every 2 s");
        assert_eq!(interval_name(300_000), "Every 5 minutes");
    }
}
