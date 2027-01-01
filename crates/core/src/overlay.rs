//! How the overlays and the application inspector remember their last state.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::layout::Metric;
use crate::source::SourceId;

/// A view that opens beside the taskbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayKind {
    /// Processor.
    Cpu,
    /// Graphics.
    Gpu,
    /// Memory.
    Memory,
    /// Download and upload.
    Network,
    /// Reading from and writing to disks.
    Disk,
    /// One application across all metrics.
    Inspector,
}

impl OverlayKind {
    /// The overlay that explains `metric`, if there is one.
    #[must_use]
    pub const fn for_metric(metric: Metric) -> Option<Self> {
        match metric {
            Metric::Cpu => Some(Self::Cpu),
            Metric::Gpu => Some(Self::Gpu),
            Metric::Memory => Some(Self::Memory),
            Metric::Download | Metric::Upload => Some(Self::Network),
            Metric::Disk => Some(Self::Disk),
            _ => None,
        }
    }
}

/// How far back a graph reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryRange {
    /// 60 seconds.
    Minute,
    /// 5 minutes.
    #[default]
    FiveMinutes,
    /// 15 minutes.
    FifteenMinutes,
    /// 1 hour.
    Hour,
    /// 24 hours.
    Day,
}

impl HistoryRange {
    /// Every range, shortest first.
    pub const ALL: [Self; 5] = [
        Self::Minute,
        Self::FiveMinutes,
        Self::FifteenMinutes,
        Self::Hour,
        Self::Day,
    ];

    /// The length of the range.
    #[must_use]
    pub const fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::Minute => 60,
            Self::FiveMinutes => 5 * 60,
            Self::FifteenMinutes => 15 * 60,
            Self::Hour => 60 * 60,
            Self::Day => 24 * 60 * 60,
        })
    }

    /// The time that one point of the graph averages.
    #[must_use]
    pub const fn resolution(self) -> Duration {
        Duration::from_secs(match self {
            Self::Minute | Self::FiveMinutes => 1,
            Self::FifteenMinutes => 5,
            Self::Hour => 15,
            Self::Day => 5 * 60,
        })
    }
}

/// A column of an application table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppColumn {
    /// Application name.
    Name,
    /// Processor use.
    Cpu,
    /// Memory in bytes.
    Memory,
    /// Memory as a share of the total.
    MemoryShare,
    /// Threads.
    Threads,
    /// Processes below the main one.
    Children,
    /// Use of the busiest GPU engine.
    Gpu,
    /// The busiest GPU engine.
    Engine,
    /// Dedicated video memory.
    DedicatedMemory,
    /// Shared video memory.
    SharedMemory,
    /// Download rate.
    Download,
    /// Upload rate.
    Upload,
    /// Bytes in both directions.
    Transferred,
    /// Open connections.
    Connections,
    /// Bytes per second read from disks.
    DiskRead,
    /// Bytes per second written to disks.
    DiskWrite,
    /// Bytes per second read and written together.
    DiskBoth,
    /// Bytes read and written since the program started.
    DiskTotal,
    /// Process id.
    Pid,
}

/// What one view remembers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayPreferences {
    /// The sorted column.
    pub sort: AppColumn,
    /// Whether the largest value comes first.
    pub descending: bool,
    /// The graph's range.
    #[serde(default)]
    pub range: HistoryRange,
    /// Width and height in points, once the user has resized it.
    #[serde(default)]
    pub size: Option<[u32; 2]>,
}

/// What every view remembers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverlaySettings {
    /// The chosen GPU. `None` picks one automatically.
    pub gpu: Option<SourceId>,
    /// Views that were changed.
    pub views: BTreeMap<OverlayKind, OverlayPreferences>,
}

impl OverlaySettings {
    /// Brings remembered sizes into a range that stays usable on any screen.
    pub(crate) fn normalize(&mut self) {
        for view in self.views.values_mut() {
            if let Some([width, height]) = &mut view.size {
                *width = (*width).clamp(240, 4096);
                *height = (*height).clamp(160, 4096);
            }
        }
    }

    /// The remembered state of `kind`, or its defaults.
    #[must_use]
    pub fn view(&self, kind: OverlayKind) -> OverlayPreferences {
        self.views
            .get(&kind)
            .copied()
            .unwrap_or(OverlayPreferences {
                sort: match kind {
                    OverlayKind::Cpu | OverlayKind::Inspector => AppColumn::Cpu,
                    OverlayKind::Gpu => AppColumn::Gpu,
                    OverlayKind::Memory => AppColumn::Memory,
                    OverlayKind::Network => AppColumn::Download,
                    OverlayKind::Disk => AppColumn::DiskBoth,
                },
                descending: true,
                range: HistoryRange::default(),
                size: None,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_survive_a_round_trip() {
        let mut settings = OverlaySettings::default();
        let mut network = settings.view(OverlayKind::Network);
        network.sort = AppColumn::Upload;
        network.size = Some([500, 600]);
        settings.views.insert(OverlayKind::Network, network);
        let text = toml::to_string(&settings).expect("serializes");
        let loaded: OverlaySettings = toml::from_str(&text).expect("parses");
        assert_eq!(loaded, settings);
        assert_eq!(loaded.view(OverlayKind::Cpu).sort, AppColumn::Cpu);
    }

    #[test]
    fn a_size_from_an_edited_file_stays_usable() {
        let mut settings = OverlaySettings::default();
        let mut cpu = settings.view(OverlayKind::Cpu);
        cpu.size = Some([0, u32::MAX]);
        settings.views.insert(OverlayKind::Cpu, cpu);
        settings.normalize();
        assert_eq!(settings.view(OverlayKind::Cpu).size, Some([240, 4096]));
    }
}
