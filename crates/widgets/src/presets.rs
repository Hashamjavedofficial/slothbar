//! The named layouts.

use slothbar_core::layout::{
    Arrangement, FontWeight, GraphStyle, Layout, Metric, MetricItem, Placement,
};
use slothbar_core::sampling::SamplingMode;

/// A ready-made layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    /// Processor and memory only, as small as possible.
    Minimal,
    /// The default.
    Balanced,
    /// Everything a build or a test run uses, with graphs.
    Developer,
    /// Graphics first, with temperature and latency.
    Gaming,
    /// Transfer rates with graphs, latency and the data quota.
    NetworkMonitoring,
    /// Few numbers that change rarely.
    BatterySaver,
}

impl Preset {
    /// Every preset, in the order offered to the user.
    pub const ALL: [Self; 6] = [
        Self::Minimal,
        Self::Balanced,
        Self::Developer,
        Self::Gaming,
        Self::NetworkMonitoring,
        Self::BatterySaver,
    ];

    /// The name shown to the user.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Minimal => "Minimal",
            Self::Balanced => "Balanced",
            Self::Developer => "Developer",
            Self::Gaming => "Gaming",
            Self::NetworkMonitoring => "Network monitoring",
            Self::BatterySaver => "Battery saver",
        }
    }

    /// The sampling mode that suits the preset, if it needs a particular one.
    #[must_use]
    pub const fn sampling(self) -> Option<SamplingMode> {
        match self {
            Self::BatterySaver => Some(SamplingMode::MaximumEfficiency),
            _ => None,
        }
    }

    /// The layout. Every metric is present, and those not shown are hidden.
    #[must_use]
    pub fn layout(self) -> Layout {
        use Metric::{
            Battery, Cpu, Disk, Download, Gpu, Latency, Memory, Quota, Temperature, Upload,
        };
        let left = |metric| MetricItem::new(metric, Placement::FarLeft);
        let right = |metric| MetricItem::new(metric, Placement::NearNotifications);
        let graph = |item: MetricItem| MetricItem {
            graph: true,
            ..item
        };
        let mut layout = Layout {
            items: match self {
                Self::Minimal => vec![left(Cpu), left(Memory)],
                Self::Balanced => Layout::default().items,
                Self::Developer => vec![
                    graph(left(Cpu)),
                    graph(left(Memory)),
                    graph(left(Disk)),
                    left(Gpu),
                    right(Download),
                    right(Upload),
                ],
                Self::Gaming => vec![
                    graph(left(Gpu)),
                    graph(left(Cpu)),
                    left(Temperature),
                    left(Memory),
                    right(Latency),
                    right(Download),
                    right(Upload),
                ],
                Self::NetworkMonitoring => vec![
                    graph(right(Download)),
                    graph(right(Upload)),
                    right(Latency),
                    right(Quota),
                ],
                Self::BatterySaver => vec![left(Battery), left(Cpu)],
            },
            ..Layout::default()
        };
        match self {
            Self::Minimal => layout.arrangement = Arrangement::Compact,
            Self::NetworkMonitoring => {
                for item in &mut layout.items {
                    item.graph_width = 56;
                    item.graph_style = GraphStyle::Bars;
                }
            }
            Self::BatterySaver => {
                layout.arrangement = Arrangement::Compact;
                for item in &mut layout.items {
                    item.font_weight = FontWeight::Regular;
                    item.refresh_millis = Some(10_000);
                }
            }
            _ => {}
        }
        layout.normalize();
        layout
    }

    /// The preset that `layout` is equal to. `None` means that the user changed it.
    ///
    /// The floating widget's position and the chosen display are not part of a preset.
    #[must_use]
    pub fn of(layout: &Layout) -> Option<Self> {
        Self::ALL.into_iter().find(|preset| {
            let mut other = layout.clone();
            other.normalize();
            preset.layout_on(layout) == other
        })
    }

    /// The preset's layout with the display choices of `current`.
    #[must_use]
    pub fn layout_on(self, current: &Layout) -> Layout {
        Layout {
            secondary_monitor: current.secondary_monitor.clone(),
            floating: current.floating.clone(),
            ..self.layout()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_distinct_complete_and_recognized() {
        for preset in Preset::ALL {
            let mut layout = preset.layout();
            assert_eq!(layout.items.len(), Metric::ALL.len(), "{preset:?}");
            assert_eq!(Preset::of(&layout), Some(preset));
            layout.floating.position = Some([5, 5]);
            assert_eq!(Preset::of(&layout), Some(preset));
            layout.items[0].label = false;
            assert_eq!(Preset::of(&layout), None);
        }
        assert_eq!(Preset::of(&Layout::default()), Some(Preset::Balanced));
    }
}
