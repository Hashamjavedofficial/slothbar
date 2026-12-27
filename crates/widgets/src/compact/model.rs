//! What the strip says, before any decision about where it goes.

use std::ops::Range;
use std::time::Duration;

use slothbar_core::history::History;
use slothbar_core::layout::{Layout, Metric, MetricItem, Placement};
use slothbar_core::settings::Settings;
use slothbar_core::units::{RateUnit, UnitBase, UnitFormat};
use slothbar_core::{Reading, Snapshot, Timestamp, UnavailableKind};

use crate::{accessible_name, item_text, label, missing_text, topic};

/// How much time a miniature graph covers.
const GRAPH_SPAN: Duration = Duration::from_secs(60);
/// A graph of transfer rates never magnifies less than this many bytes per second, so that
/// background chatter does not look like a busy connection.
const RATE_FLOOR: f64 = 12_500.0;

/// Where the recent values of a metric come from.
pub trait HistorySource {
    /// Calls `read` with the series for `metric`, or with `None` if there is none.
    fn with_series(&self, metric: Metric, read: &mut dyn FnMut(Option<&History<f64>>));
}

impl HistorySource for slothbar_core::Engine {
    fn with_series(&self, metric: Metric, read: &mut dyn FnMut(Option<&History<f64>>)) {
        self.with_history(|history| read(history.series(metric)));
    }
}

/// No graphs, for places that show only the current value.
impl HistorySource for () {
    fn with_series(&self, _: Metric, read: &mut dyn FnMut(Option<&History<f64>>)) {
        read(None);
    }
}

/// One point of a miniature graph. Both coordinates run from 0 to 1, with the present at 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphPoint {
    /// Position in time.
    pub x: f32,
    /// Position in value.
    pub y: f32,
    /// Whether to start a new line here because measurements were missing before this point.
    pub breaks: bool,
}

/// The content of one metric.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// The metric with the appearance the user chose.
    pub item: MetricItem,
    /// The number, or the short text for a missing value.
    pub value: String,
    /// The unit, unless it is written directly after the number, as "%" is.
    pub unit: Option<String>,
    /// The widest number and unit this metric normally shows. Their width stays reserved so that
    /// neighbors do not move when the value changes.
    pub widest: (String, Option<&'static str>),
    /// Whether there is a current value.
    pub available: bool,
    /// The recent values, or nothing if the graph is off.
    pub graph: Option<Vec<GraphPoint>>,
    /// The full sentence for assistive technology and tooltips.
    pub name: String,
}

/// Consecutive cells that share a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The place.
    pub placement: Placement,
    /// Indices into the cells.
    pub cells: Range<usize>,
}

/// The visible items of `layout`, ordered by placement and then by their order in the layout.
fn visible(layout: &Layout) -> Vec<&MetricItem> {
    let mut items: Vec<_> = layout
        .items
        .iter()
        .filter(|item| item.placement != Placement::Hidden)
        .collect();
    let mut order: Vec<Placement> = Vec::new();
    for item in &items {
        if !order.contains(&item.placement) {
            order.push(item.placement);
        }
    }
    items.sort_by_key(|item| {
        order
            .iter()
            .position(|placement| *placement == item.placement)
    });
    items
}

/// The place of each run of [`cells`] for the same layout.
#[must_use]
pub fn groups(layout: &Layout) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (index, item) in visible(layout).into_iter().enumerate() {
        match groups.last_mut() {
            Some(group) if group.placement == item.placement => group.cells.end = index + 1,
            _ => groups.push(Group {
                placement: item.placement,
                cells: index..index + 1,
            }),
        }
    }
    groups
}

/// The content of every visible metric.
#[must_use]
pub fn cells(
    layout: &Layout,
    snapshot: &Snapshot,
    history: &dyn HistorySource,
    now: Timestamp,
    settings: &Settings,
) -> Vec<Cell> {
    visible(layout)
        .into_iter()
        .map(|item| cell(item, snapshot, history, now, settings))
        .collect()
}

fn cell(
    item: &MetricItem,
    snapshot: &Snapshot,
    history: &dyn HistorySource,
    now: Timestamp,
    settings: &Settings,
) -> Cell {
    let metric = item.metric;
    let reading = item_text(item, snapshot, now, settings);
    let (text, available, explanation) = match reading {
        Reading::Available(text) => (text, true, None),
        Reading::Unavailable(reason) => (
            missing_text(reason.kind).to_owned(),
            false,
            Some(reason.detail.unwrap_or_else(|| "No reading".into())),
        ),
    };
    let name = match explanation {
        None => format!("{} {text}", accessible_name(metric)),
        Some(explanation) => format!("{}: {explanation}", accessible_name(metric)),
    };
    let (value, unit) = match text.split_once(' ') {
        Some((value, unit)) if available => (value.to_owned(), Some(unit.to_owned())),
        _ => (text, None),
    };
    Cell {
        item: item.clone(),
        value,
        unit,
        widest: widest(item, settings.units),
        available,
        graph: item.graph.then(|| graph(metric, history, now, settings)),
        name,
    }
}

fn widest(item: &MetricItem, units: UnitFormat) -> (String, Option<&'static str>) {
    let digits = |decimals: u8| match decimals.min(3) {
        0 => "888".to_owned(),
        decimals => format!("888.{}", "8".repeat(usize::from(decimals))),
    };
    let number = digits(item.decimals.unwrap_or(units.precision));
    let bytes = match units.base {
        UnitBase::Decimal => "MB/s",
        UnitBase::Binary => "MiB/s",
    };
    match item.metric {
        Metric::Cpu | Metric::Gpu | Metric::Memory | Metric::Battery | Metric::Quota => {
            (format!("{}%", digits(item.decimals.unwrap_or(0))), None)
        }
        Metric::Download | Metric::Upload => {
            let unit = match (units.rate, units.base) {
                (RateUnit::Bits, UnitBase::Decimal) => "Mbps",
                (RateUnit::Bits, UnitBase::Binary) => "Mibps",
                (RateUnit::Bytes, _) => bytes,
            };
            (number, Some(unit))
        }
        Metric::Disk => (number, Some(bytes)),
        Metric::Temperature => ("888".to_owned(), Some("°C")),
        Metric::Latency => ("888".to_owned(), Some("ms")),
        Metric::Clock => ("88:88".to_owned(), None),
    }
}

/// Keeps each shown value for as long as its item asks, while measurement goes on underneath.
#[derive(Debug, Default)]
pub struct Throttle {
    shown: Vec<(Timestamp, Cell)>,
}

impl Throttle {
    /// Replaces cells that changed too soon with what is already shown.
    pub fn apply(&mut self, cells: &mut [Cell], now: Timestamp) {
        let previous = std::mem::take(&mut self.shown);
        for cell in cells {
            let held = previous.iter().find(|(since, shown)| {
                let wait = Duration::from_millis(cell.item.refresh_millis.unwrap_or(0).into());
                // Measurements arrive a little early or late. Without some slack, a value due
                // every 5 seconds would often wait for a sixth.
                let wait = wait.saturating_sub(Duration::from_millis(100));
                shown.item == cell.item
                    && shown.available == cell.available
                    && now.elapsed_since(*since) < wait
            });
            match held {
                Some((since, shown)) => {
                    *cell = shown.clone();
                    self.shown.push((*since, shown.clone()));
                }
                None => self.shown.push((now, cell.clone())),
            }
        }
    }
}

impl Cell {
    /// Replaces the value, because measuring is paused and the last one is no longer current.
    pub fn pause(&mut self) {
        "–".clone_into(&mut self.value);
        self.unit = None;
        self.available = false;
        self.name = format!("{}: paused", accessible_name(self.item.metric));
    }

    /// Replaces the value, because nothing measures this metric here.
    pub fn unsupported(&mut self, reason: &str) {
        missing_text(UnavailableKind::Unsupported).clone_into(&mut self.value);
        self.unit = None;
        self.available = false;
        self.name = format!("{}: {reason}", accessible_name(self.item.metric));
    }

    /// The visible label, or nothing if the user turned it off.
    #[must_use]
    pub fn label(&self) -> Option<&'static str> {
        self.item.label.then(|| label(self.item.metric))
    }
}

fn graph(
    metric: Metric,
    history: &dyn HistorySource,
    now: Timestamp,
    settings: &Settings,
) -> Vec<GraphPoint> {
    // Nothing was measured in a pause this long, so the graph shows a gap.
    let gap = topic(metric).map_or(Duration::MAX, |topic| settings.sampling.max_age(topic));
    let mut points = Vec::new();
    history.with_series(metric, &mut |series| {
        let Some(series) = series else { return };
        let recent: Vec<_> = series
            .iter()
            .rev()
            .take_while(|(at, _)| now.elapsed_since(*at) <= GRAPH_SPAN)
            .collect();
        let top = match metric {
            Metric::Cpu | Metric::Gpu | Metric::Memory | Metric::Battery | Metric::Temperature => {
                100.0
            }
            Metric::Latency => recent.iter().map(|(_, value)| *value).fold(50.0, f64::max),
            _ => recent
                .iter()
                .map(|(_, value)| *value)
                .fold(RATE_FLOOR, f64::max),
        };
        let mut previous: Option<Timestamp> = None;
        points = recent
            .into_iter()
            .rev()
            .map(|(at, value)| {
                let age = now.elapsed_since(*at).as_secs_f32();
                let breaks = previous.is_some_and(|last| at.elapsed_since(last) > gap);
                previous = Some(*at);
                GraphPoint {
                    x: 1.0 - age / GRAPH_SPAN.as_secs_f32(),
                    y: (value / top).clamp(0.0, 1.0) as f32,
                    breaks,
                }
            })
            .collect();
    });
    points
}
