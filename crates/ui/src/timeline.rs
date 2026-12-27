//! Turning recorded points into lines on a shared time axis.

use std::time::Duration;

use egui::epaint::Mesh;
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, pos2};
use slothbar_core::Timestamp;
use slothbar_core::layout::{GraphStyle, Metric};
use slothbar_core::units::{RateUnit, UnitBase, UnitFormat};
use slothbar_theme::tokens::stroke;

/// Measured values from oldest to newest.
pub type Points = Vec<(Timestamp, f64)>;

/// How much time a graph shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Range {
    /// 60 seconds.
    Minute,
    /// 5 minutes.
    #[default]
    FiveMinutes,
    /// 15 minutes.
    QuarterHour,
    /// 1 hour, which is all that is kept in memory.
    Hour,
    /// 24 hours, from saved averages per minute.
    Day,
}

impl Range {
    /// Every range, shortest first.
    pub const ALL: [Self; 5] = [
        Self::Minute,
        Self::FiveMinutes,
        Self::QuarterHour,
        Self::Hour,
        Self::Day,
    ];

    /// The length of the range.
    #[must_use]
    pub const fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::Minute => 60,
            Self::FiveMinutes => 300,
            Self::QuarterHour => 900,
            Self::Hour => 3600,
            Self::Day => 86_400,
        })
    }

    /// A short label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Minute => "60 s",
            Self::FiveMinutes => "5 min",
            Self::QuarterHour => "15 min",
            Self::Hour => "1 h",
            Self::Day => "24 h",
        }
    }
}

/// The time at the right edge of a graph, and how far back it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
    /// The right edge.
    pub end: Timestamp,
    /// The time between both edges.
    pub length: Duration,
}

impl Window {
    /// The left edge.
    #[must_use]
    pub fn start(self) -> Timestamp {
        moved_back(self.end, self.length)
    }

    /// The position of `at`, where 0 is the left edge and 1 the right one.
    #[must_use]
    pub fn position(self, at: Timestamp) -> f32 {
        let from_end = self.end.monotonic.as_secs_f64() - at.monotonic.as_secs_f64();
        (1.0 - from_end / self.length.as_secs_f64()) as f32
    }

    /// The moment at a position from 0 to 1.
    #[must_use]
    pub fn moment(self, position: f32) -> Timestamp {
        let back = f64::from(1.0 - position.clamp(0.0, 1.0)) * self.length.as_secs_f64();
        moved_back(self.end, Duration::from_secs_f64(back))
    }
}

/// `at` moved into the past on both clocks.
#[must_use]
pub fn moved_back(at: Timestamp, by: Duration) -> Timestamp {
    Timestamp {
        unix_millis: at
            .unix_millis
            .saturating_sub(i64::try_from(by.as_millis()).unwrap_or(i64::MAX)),
        // Saturating at the start of the program keeps the wall clock right, which is what labels
        // are made from.
        monotonic: at.monotonic.saturating_sub(by),
    }
}

/// The measured point closest to `at`, unless none was taken within `tolerance`.
#[must_use]
pub fn nearest(
    points: &[(Timestamp, f64)],
    at: Timestamp,
    tolerance: Duration,
) -> Option<(Timestamp, f64)> {
    let distance = |point: &(Timestamp, f64)| point.0.monotonic.abs_diff(at.monotonic);
    let after = points.partition_point(|point| point.0.monotonic < at.monotonic);
    [after.checked_sub(1), Some(after)]
        .into_iter()
        .flatten()
        .filter_map(|index| points.get(index))
        .min_by_key(|point| distance(point))
        .filter(|point| distance(point) <= tolerance)
        .copied()
}

/// Splits `points` into unbroken lines, as positions from 0 to 1 and values.
///
/// A line breaks where measurements are missing: at a step of more than two and a half times both
/// `interval` and the steps next to it. Comparing with the neighbors keeps a stretch that was
/// sampled more slowly in one piece. When there are more points than `columns`, only the lowest
/// and highest point of each column remain, so a short spike stays visible at any range.
#[must_use]
pub fn lines(
    points: &[(Timestamp, f64)],
    window: Window,
    interval: Duration,
    columns: usize,
) -> Vec<Vec<(f32, f64)>> {
    let start = window.start().monotonic;
    // Include the point before the left edge, so that the line enters the graph from outside.
    let first = points
        .partition_point(|point| point.0.monotonic < start)
        .saturating_sub(1);
    let last = points.partition_point(|point| point.0.monotonic <= window.end.monotonic);
    let points = &points[first.min(last)..last];
    let step = |index: usize| {
        let (earlier, later) = (points.get(index.checked_sub(1)?)?, points.get(index)?);
        Some(later.0.elapsed_since(earlier.0))
    };
    let mut lines: Vec<Vec<(f32, f64)>> = Vec::new();
    for (index, (at, value)) in points.iter().enumerate() {
        let continues = step(index).is_some_and(|length| {
            let neighbors = [index.checked_sub(1).and_then(step), step(index + 1)];
            let usual = neighbors.into_iter().flatten().min().unwrap_or(interval);
            length <= usual.max(interval).mul_f64(2.5)
        });
        let point = (window.position(*at), *value);
        match lines.last_mut() {
            Some(line) if continues => line.push(point),
            _ => lines.push(vec![point]),
        }
    }
    let total: usize = lines.iter().map(Vec::len).sum();
    if total > columns.saturating_mul(2) {
        for line in &mut lines {
            *line = extremes(line, columns.max(1));
        }
    }
    lines
}

/// The lowest and highest point of each column, in time order.
fn extremes(line: &[(f32, f64)], columns: usize) -> Vec<(f32, f64)> {
    let column = |position: f32| (position * columns as f32).floor();
    line.chunk_by(|a, b| column(a.0) == column(b.0))
        .flat_map(|chunk| {
            let by_value = |a: &&(f32, f64), b: &&(f32, f64)| a.1.total_cmp(&b.1);
            let low = chunk.iter().min_by(by_value);
            let high = chunk.iter().max_by(by_value);
            let (mut first, mut second) = (low.copied(), high.copied());
            if first.map(|point| point.0) > second.map(|point| point.0) {
                std::mem::swap(&mut first, &mut second);
            }
            if first == second {
                second = None;
            }
            [first, second].into_iter().flatten()
        })
        .collect()
}

/// The top of the scale for `highest`, in the units of the metric history.
///
/// Percentages always end at 100. Rates end at a round number in the units shown, and never below
/// 100 k, so that background noise does not fill the graph.
#[must_use]
pub fn ceiling(metric: Metric, highest: f64, units: UnitFormat) -> f64 {
    match metric {
        Metric::Cpu | Metric::Gpu | Metric::Memory | Metric::Battery | Metric::Quota => 100.0,
        Metric::Temperature => 100.0_f64.max(round_up(highest, 10.0)),
        Metric::Latency | Metric::Clock => 50.0_f64.max(round_up(highest, 1000.0)),
        Metric::Download | Metric::Upload | Metric::Disk => {
            let factor = match (metric, units.rate) {
                (Metric::Disk, _) | (_, RateUnit::Bytes) => 1.0,
                _ => 8.0,
            };
            let step: f64 = match units.base {
                UnitBase::Decimal => 1000.0,
                UnitBase::Binary => 1024.0,
            };
            let shown = (highest * factor).max(100.0 * step);
            let mut scale = 1.0;
            while shown / scale >= step {
                scale *= step;
            }
            round_up(shown / scale, step) * scale / factor
        }
    }
}

/// The next number with one of a few leading digits, at most `limit`.
fn round_up(value: f64, limit: f64) -> f64 {
    if value <= 0.0 || !value.is_finite() {
        return 0.0;
    }
    let magnitude = 10_f64.powf(value.log10().floor());
    [1.0, 1.2, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
        .into_iter()
        .map(|lead| lead * magnitude)
        .find(|candidate| *candidate >= value * (1.0 - 1e-9))
        .unwrap_or(value)
        .min(limit.max(value))
}

/// Paints lines made by [`lines`] into `rect`, from zero at the bottom to `ceiling` at the top.
pub fn paint(
    painter: &Painter,
    rect: Rect,
    lines: &[Vec<(f32, f64)>],
    ceiling: f64,
    color: Color32,
    style: GraphStyle,
) {
    if ceiling <= 0.0 || !rect.is_positive() {
        return;
    }
    let painter = painter.with_clip_rect(
        rect.expand2(egui::vec2(0.0, stroke::LINE))
            .intersect(painter.clip_rect()),
    );
    let place = |&(position, value): &(f32, f64)| {
        pos2(
            rect.left() + position * rect.width(),
            rect.bottom() - (value / ceiling).clamp(0.0, 1.0) as f32 * rect.height(),
        )
    };
    for line in lines {
        let points: Vec<Pos2> = line.iter().map(place).collect();
        if style == GraphStyle::Bars {
            bars(&painter, rect, &points, color);
            continue;
        }
        if let [only] = points.as_slice() {
            painter.circle_filled(*only, stroke::LINE, color);
            continue;
        }
        if style == GraphStyle::Area {
            painter.add(Shape::mesh(wash(&points, rect.bottom(), color)));
        }
        painter.line(points, Stroke::new(stroke::LINE, color));
    }
}

fn bars(painter: &Painter, rect: Rect, points: &[Pos2], color: Color32) {
    let step = points
        .windows(2)
        .map(|pair| pair[1].x - pair[0].x)
        .fold(rect.width() / 12.0, f32::min);
    let width = (step - 1.0).max(1.0);
    for point in points {
        let bar = Rect::from_min_max(
            pos2(point.x - width, point.y.min(rect.bottom() - 1.0)),
            pos2(point.x, rect.bottom()),
        );
        painter.rect_filled(bar, 0.0, color);
    }
}

fn wash(points: &[Pos2], bottom: f32, color: Color32) -> Mesh {
    let fill = color.gamma_multiply(0.12);
    let mut mesh = Mesh::default();
    for point in points {
        let index = mesh.vertices.len() as u32;
        mesh.colored_vertex(*point, fill);
        mesh.colored_vertex(pos2(point.x, bottom), fill);
        if index > 0 {
            mesh.add_triangle(index - 2, index - 1, index);
            mesh.add_triangle(index - 1, index + 1, index);
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: f64) -> Timestamp {
        Timestamp {
            unix_millis: (seconds * 1000.0) as i64,
            monotonic: Duration::from_secs_f64(seconds),
        }
    }

    fn window(end: f64, length: u64) -> Window {
        Window {
            end: at(end),
            length: Duration::from_secs(length),
        }
    }

    const SECOND: Duration = Duration::from_secs(1);

    #[test]
    fn a_missing_stretch_breaks_the_line_and_slower_sampling_does_not() {
        let mut points: Points = (0..10).map(|n| (at(f64::from(n)), 1.0)).collect();
        points.extend((0..5).map(|n| (at(30.0 + f64::from(n)), 1.0)));
        assert_eq!(lines(&points, window(40.0, 60), SECOND, 500).len(), 2);

        // Measured every three seconds before the user chose one second.
        let mut points: Points = (0..10).map(|n| (at(f64::from(n) * 3.0), 1.0)).collect();
        points.extend((1..5).map(|n| (at(27.0 + f64::from(n)), 1.0)));
        // The step where the rate changed cannot be told from a gap, but the rest stays whole.
        assert_eq!(lines(&points, window(40.0, 60), SECOND, 500).len(), 2);
        assert_eq!(lines(&points, window(40.0, 60), SECOND * 3, 500).len(), 1);
    }

    #[test]
    fn a_short_spike_survives_a_long_range() {
        let mut points: Points = (0..3600).map(|n| (at(f64::from(n)), 5.0)).collect();
        points[1234].1 = 97.0;
        let lines = lines(&points, window(3599.0, 3600), SECOND, 200);
        let shown: Vec<_> = lines.iter().flatten().collect();
        assert!(shown.len() <= 402, "{}", shown.len());
        assert!(shown.iter().any(|point| point.1 == 97.0));
        assert!(shown.windows(2).all(|pair| pair[0].0 <= pair[1].0));
    }

    #[test]
    fn positions_and_moments_are_inverse() {
        let window = window(1000.0, 300);
        for position in [0.0, 0.25, 1.0] {
            let moment = window.moment(position);
            assert!((window.position(moment) - position).abs() < 1e-4);
        }
        assert_eq!(window.start(), at(700.0));
    }

    #[test]
    fn a_moment_without_a_measurement_has_no_value() {
        let points = vec![(at(10.0), 1.0), (at(11.0), 2.0), (at(60.0), 3.0)];
        let value = |seconds| nearest(&points, at(seconds), SECOND * 2).map(|point| point.1);
        assert_eq!(value(10.9), Some(2.0));
        assert_eq!(value(30.0), None);
        assert_eq!(value(61.5), Some(3.0));
        assert_eq!(nearest(&[], at(0.0), SECOND), None);
    }

    #[test]
    fn scales_are_round_in_the_units_shown() {
        let units = UnitFormat::default();
        let top = |metric, value, units: UnitFormat| {
            let value = ceiling(metric, value, units);
            crate::value::figure(metric, value, units, Some(0)).text()
        };
        assert_eq!(top(Metric::Cpu, 3.0, units), "100%");
        assert_eq!(top(Metric::Download, 14e6, units), "120 Mbps");
        assert_eq!(top(Metric::Download, 0.0, units), "100 kbps");
        assert_eq!(top(Metric::Disk, 214e6, units), "250 MB/s");
        assert_eq!(top(Metric::Disk, 990e6, units), "1 GB/s");
        let binary = UnitFormat {
            base: UnitBase::Binary,
            ..units
        };
        assert_eq!(top(Metric::Disk, 200.0 * 1_048_576.0, binary), "200 MiB/s");
        for exponent in 0..12 {
            let value = 1.37 * 10_f64.powi(exponent);
            assert!(ceiling(Metric::Upload, value, binary) >= value);
        }
    }
}
