//! History graphs with a time cursor.

use std::time::Duration;

use egui::{
    Align2, Color32, Event, EventFilter, Key, Rect, Response, Role, Sense, Stroke, WidgetInfo, pos2,
};
use slothbar_core::Timestamp;
use slothbar_core::overlay::HistoryRange;
use slothbar_theme::tokens::{space, stroke, text};
use slothbar_theme::{data_font, data_strong, focus_ring, plot};

use super::paint::{Canvas, duration_text};

/// A history with one value per step of its range. `None` means nothing was measured then.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Series {
    pub values: Vec<Option<f32>>,
    /// Monotonic time at the end of the last step.
    pub end: Duration,
    pub step: Duration,
}

impl Series {
    /// The value at `at`, or `None` if there was no measurement or it is outside the range.
    pub fn at(&self, at: Duration) -> Option<f32> {
        self.values.get(self.index(at)?).copied().flatten()
    }

    fn index(&self, at: Duration) -> Option<usize> {
        // The step that ends at `end` is the last one. A step includes its end, not its start.
        let back = self.end.checked_sub(at)?.as_nanos() / self.step.as_nanos();
        self.values
            .len()
            .checked_sub(1 + usize::try_from(back).ok()?)
    }

    /// The middle of the last step with a measurement.
    fn latest(&self) -> Option<Duration> {
        let index = self.values.iter().rposition(Option::is_some)?;
        let steps = (self.values.len() - index) as f32 - 0.5;
        self.end.checked_sub(self.step.mul_f32(steps))
    }

    pub fn max(&self) -> f32 {
        self.values.iter().flatten().copied().fold(0.0, f32::max)
    }
}

/// Puts measurements on an even time axis that ends at `now`.
///
/// A measurement describes the time since the previous one, up to `tolerance`. Anything longer is
/// a gap, of which the measurement then covers only `interval`. If a step is longer than the
/// interval, its value is the average over the measured part of the step.
pub(crate) fn resample(
    points: &[(Timestamp, f64)],
    now: Timestamp,
    range: HistoryRange,
    interval: Duration,
    tolerance: Duration,
) -> Series {
    let step = range.resolution();
    let count = (range.duration().as_nanos() / step.as_nanos()) as usize;
    let step_secs = step.as_secs_f64();
    // Align steps to the clock so that the graph moves one whole step at a time.
    let end = (now.monotonic.as_secs_f64() / step_secs).ceil() * step_secs;
    let start = end - count as f64 * step_secs;
    let average = step > interval;

    let mut sums = vec![(0.0_f64, 0.0_f64); count];
    let mut previous: Option<f64> = None;
    let first = points.partition_point(|(at, _)| at.monotonic.as_secs_f64() <= start);
    for (at, value) in &points[first.saturating_sub(1)..] {
        let to = at.monotonic.as_secs_f64();
        let from = match previous {
            Some(previous) if to - previous <= tolerance.as_secs_f64() => previous,
            _ => to - interval.as_secs_f64(),
        };
        previous = Some(to);
        let (from, to) = (from - start, to - start);
        if to <= 0.0 {
            continue;
        }
        let first = (from.max(0.0) / step_secs) as usize;
        let last = ((to / step_secs) as usize).min(count - 1);
        for (index, slot) in sums.iter_mut().enumerate().take(last + 1).skip(first) {
            let (left, right) = (index as f64 * step_secs, (index + 1) as f64 * step_secs);
            if average {
                let overlap = to.min(right) - from.max(left);
                if overlap > 0.0 {
                    slot.0 += value * overlap;
                    slot.1 += overlap;
                }
            } else if from < right && to > left {
                // Steps no longer than the interval show measured values, never a blend.
                *slot = (*value, 1.0);
            }
        }
    }
    Series {
        values: sums
            .into_iter()
            .map(|(sum, weight)| (weight > 0.0).then(|| (sum / weight) as f32))
            .collect(),
        end: Duration::from_secs_f64(end),
        step,
    }
}

/// The next round number for the top of an axis.
pub(crate) fn round_up(value: f64) -> f64 {
    if value <= 0.0 || !value.is_finite() {
        return 1.0;
    }
    let magnitude = 10_f64.powf(value.log10().floor());
    [1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0]
        .into_iter()
        .map(|step| step * magnitude)
        .find(|top| *top >= value * 0.999_999)
        .unwrap_or(10.0 * magnitude)
}

pub(crate) const fn range_label(range: HistoryRange) -> &'static str {
    match range {
        HistoryRange::Minute => "60 s",
        HistoryRange::FiveMinutes => "5 min",
        HistoryRange::FifteenMinutes => "15 min",
        HistoryRange::Hour => "1 h",
        HistoryRange::Day => "24 h",
    }
}

/// What one point of the graph stands for, for tooltips.
fn resolution_text(range: HistoryRange) -> String {
    let step = range.resolution();
    if step <= Duration::from_secs(1) {
        "Each point is one measurement".to_owned()
    } else {
        format!("Each point averages {}", duration_text(step))
    }
}

/// Range buttons starting at `left`. Returns whether the range changed.
pub(crate) fn range_buttons(
    canvas: &Canvas<'_>,
    left: f32,
    center: f32,
    ranges: &[HistoryRange],
    selected: &mut HistoryRange,
) -> bool {
    let mut x = left;
    let mut changed = false;
    for range in ranges.iter().copied() {
        let on = range == *selected;
        let (font, color) = if on {
            (data_strong(text::TABLE), canvas.p.text)
        } else {
            (data_font(text::TABLE), canvas.p.text_secondary)
        };
        let galley = canvas.galley(range_label(range), font, color);
        let cell = Rect::from_center_size(
            pos2(x + galley.size().x / 2.0 + space::MD, center),
            egui::vec2(galley.size().x + 2.0 * space::MD, 24.0),
        );
        let response = canvas
            .button_base(cell, range_label(range), Some(on))
            .on_hover_text(resolution_text(range));
        canvas
            .ui
            .painter()
            .galley(cell.center() - galley.size() / 2.0, galley, color);
        if response.clicked() && !on {
            *selected = range;
            changed = true;
        }
        x = cell.right() + space::HAIR;
    }
    changed
}

/// Maps time to positions in a graph.
#[derive(Clone, Copy)]
pub(crate) struct Axis {
    rect: Rect,
    /// Seconds at the right edge.
    end: f64,
    span: f64,
    step: f64,
}

impl Axis {
    pub fn new(rect: Rect, series: &Series) -> Self {
        let step = series.step.as_secs_f64();
        Self {
            rect,
            end: series.end.as_secs_f64(),
            span: step * series.values.len() as f64,
            step,
        }
    }

    pub fn time_at(self, x: f32) -> Duration {
        let part = f64::from(((x - self.rect.left()) / self.rect.width()).clamp(0.0, 1.0));
        Duration::from_secs_f64((self.end - self.span * (1.0 - part)).max(self.earliest()))
    }

    /// The middle of the first step, because its start belongs to the step before.
    fn earliest(self) -> f64 {
        (self.end - self.span + self.step / 2.0).max(0.0)
    }

    /// The position of `at`, or `None` if it is outside the range.
    pub fn x_of(self, at: Duration) -> Option<f32> {
        let back = (self.end - at.as_secs_f64()) / self.span;
        (0.0..=1.0)
            .contains(&back)
            .then(|| self.rect.left() + self.rect.width() * (1.0 - back as f32))
    }

    /// Moves `cursor` by pointer and arrow keys.
    pub fn place_cursor(self, ui: &egui::Ui, response: &Response, cursor: &mut Option<Duration>) {
        if (response.clicked() || response.dragged())
            && let Some(pointer) = response.interact_pointer_pos()
        {
            response.request_focus();
            *cursor = Some(self.time_at(pointer.x));
        }
        if response.has_focus() {
            keep_arrow_keys(ui, response.id, false);
            let steps = ui.input(|input| {
                input.num_presses(Key::ArrowRight) as f64 - input.num_presses(Key::ArrowLeft) as f64
            });
            if steps != 0.0 {
                let from = cursor.map_or(self.end, |at| at.as_secs_f64());
                let to = (from + steps * self.step).clamp(self.earliest(), self.end);
                *cursor = Some(Duration::from_secs_f64(to));
            }
        }
    }
}

/// One line of a graph.
pub(crate) struct Line<'a> {
    pub series: &'a Series,
    pub color: Color32,
}

/// Lines on one scale from zero to `max`.
pub(crate) struct Graph<'a> {
    pub name: &'a str,
    pub lines: &'a [Line<'a>],
    pub max: f32,
    /// Labels for the top, the middle and zero, or `None` for a graph without an axis.
    pub axis: Option<[String; 3]>,
    /// Describes the values at a moment, for the tooltip and for assistive technology.
    pub describe: &'a dyn Fn(Duration) -> String,
}

/// Draws a graph in `rect` and moves `cursor`, a monotonic time, by pointer and arrow keys.
pub(crate) fn graph(
    canvas: &Canvas<'_>,
    rect: Rect,
    graph: &Graph<'_>,
    cursor: &mut Option<Duration>,
) -> Response {
    let (ui, p) = (&*canvas.ui, canvas.p);
    let id = ui.scope_id().with(("graph", graph.name));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let Some(first) = graph.lines.first().map(|line| line.series) else {
        return response;
    };
    let axis = Axis::new(rect, first);
    axis.place_cursor(ui, &response, cursor);

    let painter = ui.painter().with_clip_rect(rect.expand(2.0));
    if let Some(labels) = &graph.axis {
        for (part, label) in [0.0, 0.5, 1.0].into_iter().zip(labels) {
            let y = (rect.top() + rect.height() * part).round() + 0.5;
            if part < 1.0 {
                painter.hline(rect.x_range(), y, Stroke::new(stroke::HAIRLINE, p.grid));
            }
            canvas.text(
                pos2(
                    canvas.right(),
                    y.clamp(rect.top() + 5.0, rect.bottom() - 5.0),
                ),
                Align2::RIGHT_CENTER,
                label,
                data_font(text::AXIS),
                p.text_tertiary,
            );
        }
    }
    for line in graph.lines {
        plot(&painter, rect, &line.series.values, graph.max, line.color);
    }
    if let Some(x) = cursor.and_then(|at| axis.x_of(at)) {
        painter.vline(x, rect.y_range(), Stroke::new(stroke::HAIRLINE, p.text));
    }
    if response.has_focus() {
        focus_ring(ui.painter(), rect, p);
    }
    let spoken = format!(
        "{}, {}",
        graph.name,
        (graph.describe)(cursor.or_else(|| first.latest()).unwrap_or(first.end))
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Slider, true, &spoken));
    match response.hover_pos() {
        Some(pointer) if !response.dragged() => {
            painter.vline(
                pointer.x,
                rect.y_range(),
                Stroke::new(stroke::HAIRLINE, p.border_strong),
            );
            let hovered = axis.time_at(pointer.x);
            response.on_hover_ui_at_pointer(|ui| {
                ui.label((graph.describe)(hovered));
            })
        }
        _ => response,
    }
}

/// Stops arrow keys from moving the focus away from the widget with this id.
pub(crate) fn keep_arrow_keys(ui: &egui::Ui, id: egui::Id, vertical: bool) {
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            id,
            EventFilter {
                horizontal_arrows: true,
                vertical_arrows: vertical,
                ..EventFilter::default()
            },
        );
    });
}

/// Text typed during this frame.
pub(crate) fn typed_text(ui: &egui::Ui) -> String {
    ui.input(|input| {
        input
            .events
            .iter()
            .filter_map(|event| match event {
                Event::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    fn at(seconds: f64) -> Timestamp {
        Timestamp {
            unix_millis: 0,
            monotonic: Duration::from_secs_f64(seconds),
        }
    }

    fn last(series: &Series, count: usize) -> &[Option<f32>] {
        &series.values[series.values.len() - count..]
    }

    fn minute(points: &[(Timestamp, f64)], now: f64) -> Series {
        resample(points, at(now), HistoryRange::Minute, SECOND, SECOND * 3)
    }

    #[test]
    fn uneven_sampling_leaves_no_false_gap() {
        let points: Vec<_> = [990.1, 991.25, 992.1, 993.3, 994.1, 995.2]
            .map(|seconds| (at(seconds), 7.0))
            .into();
        let series = minute(&points, 995.5);
        assert_eq!(series.values.len(), 60);
        assert_eq!(last(&series, 6), [Some(7.0); 6]);
        assert_eq!(series.values[0], None);
    }

    #[test]
    fn a_pause_is_a_gap_and_not_zero() {
        let series = minute(&[(at(980.0), 5.0), (at(990.0), 9.0)], 990.0);
        assert_eq!(last(&series, 2), [None, Some(9.0)]);
        assert_eq!(last(&series, 11)[0], Some(5.0));
    }

    #[test]
    fn a_single_spike_keeps_its_height() {
        let points: Vec<_> = (0..20_i32)
            .map(|index| {
                let value = if index == 10 { 100.0 } else { 0.0 };
                (at(980.4 + f64::from(index)), value)
            })
            .collect();
        assert_eq!(minute(&points, 1000.0).max(), 100.0);
    }

    #[test]
    fn long_ranges_average_only_measured_time() {
        // Fifteen seconds per step. The first ten seconds are at 30, and nothing follows.
        let points: Vec<_> = (0..=10_i32)
            .map(|second| (at(3600.0 + f64::from(second)), 30.0))
            .collect();
        let series = resample(&points, at(3615.0), HistoryRange::Hour, SECOND, SECOND * 3);
        assert_eq!(last(&series, 1), [Some(30.0)]);
    }

    #[test]
    fn the_cursor_reads_the_step_it_points_at() {
        let series = minute(&[(at(989.0), 1.0), (at(990.0), 2.0)], 990.0);
        assert_eq!(series.at(Duration::from_secs(990)), Some(2.0));
        assert_eq!(series.at(Duration::from_secs(989)), Some(1.0));
        assert_eq!(series.at(Duration::from_secs(991)), None);
        assert_eq!(series.at(Duration::from_secs(5)), None);
    }

    #[test]
    fn axis_tops_are_round() {
        assert_eq!(round_up(0.0), 1.0);
        assert_eq!(round_up(112.0), 150.0);
        assert_eq!(round_up(1000.0), 1000.0);
    }
}
