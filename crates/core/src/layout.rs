//! What appears on the taskbar strip and in floating widgets, and where.
//!
//! This module holds the data only. The named presets are in `slothbar-widgets`.

use std::fmt;
use std::ops::RangeInclusive;
use std::str::FromStr;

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

impl Metric {
    /// Every metric, in the order used for a new layout.
    pub const ALL: [Self; 11] = [
        Self::Cpu,
        Self::Gpu,
        Self::Memory,
        Self::Disk,
        Self::Temperature,
        Self::Battery,
        Self::Latency,
        Self::Quota,
        Self::Clock,
        Self::Download,
        Self::Upload,
    ];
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

impl Placement {
    /// Every position, in the order offered to the user.
    pub const ALL: [Self; 7] = [
        Self::FarLeft,
        Self::LeftOfApps,
        Self::RightOfApps,
        Self::NearNotifications,
        Self::Floating,
        Self::SecondaryMonitor,
        Self::Hidden,
    ];
}

/// A color the user picked, written as `#rrggbb`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Rgb(pub [u8; 3]);

impl fmt::Display for Rgb {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [red, green, blue] = self.0;
        write!(formatter, "#{red:02x}{green:02x}{blue:02x}")
    }
}

/// The text is not a color such as `#1f6b5c`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a color must look like #1f6b5c")]
pub struct InvalidColor;

impl FromStr for Rgb {
    type Err = InvalidColor;

    fn from_str(text: &str) -> Result<Self, InvalidColor> {
        let digits = text.trim().strip_prefix('#').unwrap_or(text.trim());
        if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(InvalidColor);
        }
        let value = u32::from_str_radix(digits, 16).map_err(|_| InvalidColor)?;
        let [_, red, green, blue] = value.to_be_bytes();
        Ok(Self([red, green, blue]))
    }
}

impl TryFrom<String> for Rgb {
    type Error = InvalidColor;

    fn try_from(text: String) -> Result<Self, InvalidColor> {
        text.parse()
    }
}

impl From<Rgb> for String {
    fn from(color: Rgb) -> Self {
        color.to_string()
    }
}

/// Typeface of a value. Digits have equal width in both, so changing values do not shift.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontFace {
    /// Narrow, for a crowded taskbar.
    #[default]
    Condensed,
    /// Regular width.
    Sans,
}

/// Weight of a value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontWeight {
    /// Regular.
    Regular,
    /// The heavier weight of the typeface.
    #[default]
    Strong,
}

/// How a miniature graph is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphStyle {
    /// A line over a light fill.
    #[default]
    Area,
    /// A line only.
    Line,
    /// One bar per sample.
    Bars,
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
    /// Whether to show the number.
    #[serde(default = "yes")]
    pub value: bool,
    /// Whether to show the metric's icon.
    #[serde(default)]
    pub icon: bool,
    /// Whether to show a miniature graph.
    #[serde(default)]
    pub graph: bool,
    /// How the graph is drawn.
    #[serde(default)]
    pub graph_style: GraphStyle,
    /// Width of the graph in logical pixels, within [`MetricItem::GRAPH_WIDTH`].
    #[serde(default = "default_graph_width")]
    pub graph_width: u16,
    /// Digits after the decimal point, up to 3. `None` uses whole percentages and the general
    /// precision for everything else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    /// Replaces the metric's own color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Rgb>,
    /// Typeface of the value.
    #[serde(default)]
    pub font: FontFace,
    /// Size of the value in logical pixels, within [`MetricItem::FONT_SIZE`].
    #[serde(default = "default_font_size")]
    pub font_size: u8,
    /// Weight of the value.
    #[serde(default)]
    pub font_weight: FontWeight,
    /// The shortest time between two changes of the shown value, in milliseconds. `None` shows
    /// every measurement. How often the metric is measured is a separate setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_millis: Option<u32>,
}

impl MetricItem {
    /// Allowed graph widths.
    pub const GRAPH_WIDTH: RangeInclusive<u16> = 24..=120;
    /// Allowed font sizes.
    pub const FONT_SIZE: RangeInclusive<u8> = 10..=20;
    /// The longest refresh interval, in milliseconds.
    pub const MAX_REFRESH_MILLIS: u32 = 60_000;

    /// An item with the default appearance: label and value, no icon or graph.
    #[must_use]
    pub const fn new(metric: Metric, placement: Placement) -> Self {
        Self {
            metric,
            placement,
            label: true,
            value: true,
            icon: false,
            graph: false,
            graph_style: GraphStyle::Area,
            graph_width: default_graph_width(),
            decimals: None,
            color: None,
            font: FontFace::Condensed,
            font_size: default_font_size(),
            font_weight: FontWeight::Strong,
            refresh_millis: None,
        }
    }
}

const fn yes() -> bool {
    true
}

const fn default_graph_width() -> u16 {
    38
}

const fn default_font_size() -> u8 {
    14
}

/// The direction in which a strip or floating widget grows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrangement {
    /// Side by side, with the label above the value.
    #[default]
    Horizontal,
    /// One below the other, for a side taskbar or a floating widget.
    Vertical,
    /// Side by side on one line, as small as possible.
    Compact,
}

/// How the floating widget behaves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Floating {
    /// Whether to show it at all. It holds the metrics placed on the desktop, and those whose
    /// place on the taskbar does not exist on this system.
    pub visible: bool,
    /// Whether it stays above other windows.
    pub always_on_top: bool,
    /// The direction in which its metrics are placed.
    pub arrangement: Arrangement,
    /// Opacity as a percentage, within [`Floating::OPACITY`].
    pub opacity: u8,
    /// Its top left corner on the virtual desktop, once it has been moved. It is in logical pixels
    /// as the system counts them. Windows has no such unit for several displays, so there it is
    /// physical pixels divided by the scale of the primary display.
    pub position: Option<[i32; 2]>,
}

impl Floating {
    /// Allowed opacity. Below the lower limit, text is hard to read on a busy desktop.
    pub const OPACITY: RangeInclusive<u8> = 40..=100;
}

impl Default for Floating {
    fn default() -> Self {
        Self {
            visible: true,
            always_on_top: true,
            arrangement: Arrangement::Vertical,
            opacity: 100,
            position: None,
        }
    }
}

/// The layout of the strip and the floating widget.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// The direction in which metrics are placed.
    pub arrangement: Arrangement,
    /// Space between two metrics in logical pixels, up to [`Layout::MAX_SPACING`].
    pub spacing: u8,
    /// Background opacity as a percentage. 0 shows the taskbar through the strip.
    pub background_opacity: u8,
    /// The display used by [`Placement::SecondaryMonitor`]. `None` uses the first one that is not
    /// the primary display.
    pub secondary_monitor: Option<String>,
    /// The floating widget.
    pub floating: Floating,
    /// Items in display order.
    pub items: Vec<MetricItem>,
}

impl Layout {
    /// The largest space between two metrics.
    pub const MAX_SPACING: u8 = 32;

    /// Brings a layout from a file or an import into its allowed ranges.
    ///
    /// A repeated metric keeps its first entry, and a missing one is added as hidden, so the
    /// editor can always list every metric.
    pub fn normalize(&mut self) {
        self.spacing = self.spacing.min(Self::MAX_SPACING);
        self.background_opacity = self.background_opacity.min(100);
        let opacity = Floating::OPACITY;
        self.floating.opacity = self
            .floating
            .opacity
            .clamp(*opacity.start(), *opacity.end());
        let mut seen = Vec::with_capacity(Metric::ALL.len());
        self.items.retain(|item| {
            let first = !seen.contains(&item.metric);
            seen.push(item.metric);
            first
        });
        for item in &mut self.items {
            let (width, size) = (MetricItem::GRAPH_WIDTH, MetricItem::FONT_SIZE);
            item.graph_width = item.graph_width.clamp(*width.start(), *width.end());
            item.font_size = item.font_size.clamp(*size.start(), *size.end());
            item.decimals = item.decimals.map(|digits| digits.min(3));
            item.refresh_millis = item
                .refresh_millis
                .map(|millis| millis.min(MetricItem::MAX_REFRESH_MILLIS));
        }
        for metric in Metric::ALL {
            if !seen.contains(&metric) {
                self.items.push(MetricItem::new(metric, Placement::Hidden));
            }
        }
    }

    /// Removes what is tied to the displays of one computer.
    pub(crate) fn forget_displays(&mut self) {
        self.secondary_monitor = None;
        self.floating.position = None;
    }

    /// The items in one position, in display order.
    pub fn at(&self, placement: Placement) -> impl Iterator<Item = &MetricItem> {
        self.items
            .iter()
            .filter(move |item| item.placement == placement)
    }
}

impl Default for Layout {
    /// CPU, GPU and RAM on the left, transfer rates beside the notification area.
    fn default() -> Self {
        Self {
            arrangement: Arrangement::Horizontal,
            spacing: 8,
            background_opacity: 0,
            secondary_monitor: None,
            floating: Floating::default(),
            items: vec![
                MetricItem::new(Metric::Cpu, Placement::FarLeft),
                MetricItem::new(Metric::Gpu, Placement::FarLeft),
                MetricItem::new(Metric::Memory, Placement::FarLeft),
                MetricItem::new(Metric::Download, Placement::NearNotifications),
                MetricItem::new(Metric::Upload, Placement::NearNotifications),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_from_the_first_version_still_loads() {
        let text = r#"
            [[items]]
            metric = "cpu"
            placement = "far_left"
            label = false
            graph = true
        "#;
        let layout: Layout = toml::from_str(text).expect("parses");
        let expected = MetricItem {
            label: false,
            graph: true,
            ..MetricItem::new(Metric::Cpu, Placement::FarLeft)
        };
        assert_eq!(layout.items, [expected]);
        assert_eq!(layout.spacing, Layout::default().spacing);
    }

    #[test]
    fn normalizing_repairs_a_hand_edited_layout() {
        let mut layout = Layout {
            spacing: 255,
            background_opacity: 200,
            items: vec![
                MetricItem {
                    graph_width: 9000,
                    font_size: 1,
                    decimals: Some(40),
                    ..MetricItem::new(Metric::Upload, Placement::Floating)
                },
                MetricItem::new(Metric::Upload, Placement::Hidden),
            ],
            ..Layout::default()
        };
        layout.normalize();
        assert_eq!((layout.spacing, layout.background_opacity), (32, 100));
        assert_eq!(layout.items.len(), Metric::ALL.len());
        let upload = &layout.items[0];
        assert_eq!(upload.placement, Placement::Floating);
        assert_eq!((upload.graph_width, upload.font_size), (120, 10));
        assert_eq!(upload.decimals, Some(3));

        let once = layout.clone();
        layout.normalize();
        assert_eq!(layout, once);
    }

    #[test]
    fn colors_are_validated() {
        let color: Rgb = "#9363CD".parse().expect("is a color");
        assert_eq!(color, Rgb([0x93, 0x63, 0xcd]));
        assert_eq!(color.to_string(), "#9363cd");
        for wrong in ["", "#12345", "#1234567", "#+12345", "#zzzzzz", "é12345"] {
            assert_eq!(wrong.parse::<Rgb>(), Err(InvalidColor), "{wrong}");
        }
    }
}
