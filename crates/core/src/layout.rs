//! What appears on the taskbar strip and where.

use serde::{Deserialize, Serialize};

/// A metric that can be shown compactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Metric {
    /// Processor utilization.
    Cpu,
    /// Graphics utilization.
    Gpu,
    /// Memory in use.
    Memory,
    /// Download rate.
    Download,
    /// Upload rate.
    Upload,
    /// Disk throughput.
    Disk,
    /// Temperature.
    Temperature,
    /// Battery charge.
    Battery,
    /// Internet latency.
    Latency,
    /// Data quota.
    Quota,
    /// Clock.
    Clock,
}

/// Where a metric is placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    /// At the far left of the taskbar.
    FarLeft,
    /// Immediately left of the application icons.
    LeftOfApps,
    /// Immediately right of the application icons.
    RightOfApps,
    /// Next to the notification area.
    NearNotifications,
    /// In a floating widget on the desktop.
    Floating,
    /// On a secondary monitor.
    SecondaryMonitor,
    /// Not shown.
    Hidden,
}

/// One metric's place and appearance.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricItem {
    /// The metric.
    pub metric: Metric,
    /// Its position. Items that share a position appear in list order.
    pub placement: Placement,
    /// Whether to show a label such as "CPU".
    #[serde(default = "yes")]
    pub label: bool,
    /// Whether to show a miniature graph.
    #[serde(default)]
    pub graph: bool,
}

const fn yes() -> bool {
    true
}

/// The layout of the whole strip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// Items in display order.
    pub items: Vec<MetricItem>,
}

impl Default for Layout {
    /// CPU, GPU and RAM on the left, transfer rates beside the notification area.
    fn default() -> Self {
        let item = |metric, placement| MetricItem {
            metric,
            placement,
            label: true,
            graph: false,
        };
        Self {
            items: vec![
                item(Metric::Cpu, Placement::FarLeft),
                item(Metric::Gpu, Placement::FarLeft),
                item(Metric::Memory, Placement::FarLeft),
                item(Metric::Download, Placement::NearNotifications),
                item(Metric::Upload, Placement::NearNotifications),
            ],
        }
    }
}
