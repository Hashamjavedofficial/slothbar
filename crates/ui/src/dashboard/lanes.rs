//! Lanes of graphs on one time axis with one cursor.

use std::time::Duration;

use egui::{Align2, EventFilter, Key, Pos2, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use slothbar_core::layout::{GraphStyle, Metric};
use slothbar_core::{Reading, Timestamp, UnavailableKind};
use slothbar_theme::tokens::{radius, space, stroke, text};
use slothbar_theme::{cursor, data_font, data_strong, focus_ring, hang_line, icon, ui_font};

use crate::controls::{explanation, label_at, metric_color, metric_icon};
use crate::timeline::{self, Points, Range, Window};
use crate::{View, value};

const AXIS_HEIGHT: f32 = 30.0;
const LABEL_WIDTH: f32 = 132.0;
const LANE_MIN: f32 = 62.0;
const LANE_MAX: f32 = 150.0;
/// The time between two points of saved history in a graph of 24 hours.
const SAVED_STEP: Duration = Duration::from_secs(60);
/// A graph of 24 hours moves on this often. One pixel is longer than that.
const DAY_STEP: Duration = Duration::from_secs(15);
/// A lane that can never show anything here does not take room from the others.
const QUIET_LANE: f32 = 30.0;

/// The time range and cursor, shared by every tab.
#[derive(Debug)]
pub struct Timeline {
    /// How much time is shown.
    pub range: Range,
    /// The moment being inspected, or `None` for now.
    pub cursor: Option<Timestamp>,
    /// The metric that the cursor was placed on. It decides the order of applications.
    pub metric: Metric,
    /// Whether the previous period is drawn behind the current one.
    pub compare: bool,
    cache: Cache,
}

impl Default for Timeline {
    fn default() -> Self {
        Self {
            range: Range::default(),
            cursor: None,
            metric: Metric::Cpu,
            compare: false,
            cache: Cache::default(),
        }
    }
}

/// Points copied from the engine once per measurement and not once per frame.
#[derive(Debug, Default)]
struct Cache {
    key: Option<(u64, u64, Range, bool)>,
    points: Vec<(Metric, Points)>,
}

impl Timeline {
    /// The part of time that is shown.
    #[must_use]
    pub fn window(&self, view: &View<'_>) -> Window {
        let edge = view.edge();
        let end = if self.range == Range::Day {
            let since_step = edge.unix_millis.rem_euclid(DAY_STEP.as_millis() as i64);
            timeline::moved_back(edge, Duration::from_millis(since_step.unsigned_abs()))
        } else {
            edge
        };
        Window {
            end,
            length: self.range.duration(),
        }
    }

    fn points(&mut self, view: &View<'_>, metric: Metric) -> &Points {
        let end = self.window(view).end;
        let version = if self.range == Range::Day {
            end.unix_millis.unsigned_abs()
        } else {
            view.snapshot.sequence
        };
        let key = (version, view.history_version, self.range, self.compare);
        if self.cache.key != Some(key) {
            self.cache.key = Some(key);
            self.cache.points.clear();
        }
        let index = self
            .cache
            .points
            .iter()
            .position(|(cached, _)| *cached == metric);
        let index = index.unwrap_or_else(|| {
            let periods = if self.compare { 2 } else { 1 };
            // A little more, so that the line can enter from outside the graph.
            let length = self.range.duration() * periods + Duration::from_secs(10);
            let since = timeline::moved_back(end, length);
            let points = (view.history)(metric, since);
            self.cache.points.push((metric, points));
            self.cache.points.len() - 1
        });
        &self.cache.points[index].1
    }
}

/// How far from a measurement a moment may be and still be described by it.
#[must_use]
pub fn tolerance(view: &View<'_>, metric: Metric, range: Range) -> Duration {
    let interval = if range == Range::Day {
        SAVED_STEP
    } else {
        value::topic(metric).map_or(Duration::from_secs(1), |topic| view.interval(topic))
    };
    interval.mul_f64(2.5)
}

struct Lane {
    metric: Metric,
    rect: Rect,
    plot: Rect,
    now: Reading<f64>,
    quiet: bool,
}

/// Draws one lane per metric into the available width and at most `height`.
pub fn show(
    ui: &mut Ui,
    view: &View<'_>,
    timeline: &mut Timeline,
    metrics: &[Metric],
    height: f32,
) {
    let window = timeline.window(view);
    let current: Vec<(Metric, Reading<f64>, bool)> = metrics
        .iter()
        .map(|&metric| {
            let now = value::current(metric, view.snapshot, view.now, view.settings);
            let never = !view.measures(metric)
                || now.reason().is_some_and(|reason| {
                    matches!(
                        reason.kind,
                        UnavailableKind::Unsupported | UnavailableKind::Disabled
                    )
                });
            let quiet = never && timeline.points(view, metric).is_empty();
            (metric, now, quiet)
        })
        .collect();
    let quiet = current.iter().filter(|(_, _, quiet)| *quiet).count();
    let loud = (current.len() - quiet).max(1) as f32;
    let left = height - AXIS_HEIGHT - stroke::BAR - quiet as f32 * QUIET_LANE;
    let lane_height = (left / loud).floor().clamp(LANE_MIN, LANE_MAX);
    let total = AXIS_HEIGHT
        + stroke::BAR
        + quiet as f32 * QUIET_LANE
        + (current.len() - quiet) as f32 * lane_height;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());

    let plots_left = area.left() + LABEL_WIDTH + space::LG;
    let plots_right = (area.right() - space::LG).max(plots_left + 1.0);
    let bar_top = area.top() + AXIS_HEIGHT;
    let mut top = bar_top + stroke::BAR;
    let lanes: Vec<Lane> = current
        .into_iter()
        .map(|(metric, now, quiet)| {
            let height = if quiet { QUIET_LANE } else { lane_height };
            let rect = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), height));
            top += height;
            let plot = Rect::from_min_max(
                pos2(plots_left, rect.top() + space::LG),
                pos2(plots_right, rect.bottom() - space::SM),
            );
            Lane {
                metric,
                rect,
                plot,
                now,
                quiet,
            }
        })
        .collect();

    let plots = Rect::from_min_max(
        pos2(plots_left, area.top()),
        pos2(plots_right, area.bottom()),
    );
    inspect(ui, view, timeline, &lanes, plots, window);

    axis(ui, view, timeline, window, plots, area);
    let accent = if view.host.paused {
        view.palette.border_strong
    } else {
        view.palette.accent
    };
    hang_line(
        ui.painter(),
        pos2(area.left(), bar_top),
        area.width(),
        accent,
    );
    for lane in &lanes {
        draw(ui, view, timeline, lane, window);
    }
    if let Some(at) = timeline.cursor {
        let position = window.position(at);
        if (0.0..=1.0).contains(&position) {
            let x = plots.left() + position * plots.width();
            cursor(ui.painter(), x, bar_top, area.bottom(), view.palette);
        }
    }
}

/// Places and moves the cursor by pointer and keyboard.
fn inspect(
    ui: &Ui,
    view: &View<'_>,
    timeline: &mut Timeline,
    lanes: &[Lane],
    plots: Rect,
    window: Window,
) {
    let id = ui.scope_id().with("timeline");
    let response = ui
        .interact(plots, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::Crosshair);
    if let Some(pointer) = response.interact_pointer_pos()
        && (response.clicked() || response.dragged() || response.drag_started())
    {
        response.request_focus();
        if !response.dragged() || response.drag_started() {
            let under = lanes
                .iter()
                .find(|lane| !lane.quiet && lane.rect.y_range().contains(pointer.y));
            if let Some(lane) = under {
                timeline.metric = lane.metric;
            }
        }
        let moment = window.moment((pointer.x - plots.left()) / plots.width());
        let metric = timeline.metric;
        let reach = tolerance(view, metric, timeline.range);
        let snapped = timeline::nearest(timeline.points(view, metric), moment, reach);
        timeline.cursor = Some(snapped.map_or(moment, |point| point.0));
    }
    if response.has_focus() {
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: timeline.cursor.is_some(),
                    ..EventFilter::default()
                },
            );
        });
        keyboard(ui, view, timeline, lanes, window);
        focus_ring(ui.painter(), plots.shrink(1.0), view.palette);
    }
    response.widget_info(|| {
        let moment = timeline.cursor.map_or_else(
            || "now".to_owned(),
            |at| value::time_of_day(at.unix_millis, &view.host.time_zone, true),
        );
        let name = value::name(timeline.metric);
        WidgetInfo::labeled(
            Role::Slider,
            true,
            format!("Timeline, {name} at {moment}. Arrow keys move the cursor"),
        )
    });
}

fn keyboard(ui: &Ui, view: &View<'_>, timeline: &mut Timeline, lanes: &[Lane], window: Window) {
    let pressed = |key| ui.input(|input| input.key_pressed(key));
    if pressed(Key::Escape) {
        timeline.cursor = None;
        return;
    }
    let vertical = i32::from(pressed(Key::ArrowDown)) - i32::from(pressed(Key::ArrowUp));
    if vertical != 0 {
        let metrics: Vec<Metric> = lanes
            .iter()
            .filter(|lane| !lane.quiet)
            .map(|lane| lane.metric)
            .collect();
        let at = metrics
            .iter()
            .position(|metric| *metric == timeline.metric)
            .unwrap_or(0);
        let next = at.saturating_add_signed(vertical as isize);
        if let Some(metric) = metrics.get(next) {
            timeline.metric = *metric;
        }
    }
    let horizontal = i32::from(pressed(Key::ArrowRight)) - i32::from(pressed(Key::ArrowLeft));
    if horizontal == 0 && !pressed(Key::Home) && !pressed(Key::End) {
        return;
    }
    let (metric, cursor) = (timeline.metric, timeline.cursor);
    let start = window.start().monotonic;
    let points = timeline.points(view, metric);
    let shown = &points[points.partition_point(|point| point.0.monotonic < start)..];
    let next = if pressed(Key::Home) {
        shown.first()
    } else if pressed(Key::End) {
        shown.last()
    } else {
        let at = cursor.map_or(shown.len(), |cursor| {
            shown.partition_point(|point| point.0.monotonic < cursor.monotonic)
        });
        if horizontal < 0 {
            at.checked_sub(1).and_then(|index| shown.get(index))
        } else {
            let on_a_point = shown.get(at).is_some_and(|point| Some(point.0) == cursor);
            shown.get(at + usize::from(on_a_point))
        }
    };
    if let Some(point) = next {
        timeline.cursor = Some(point.0);
    }
}

fn axis(ui: &Ui, view: &View<'_>, timeline: &Timeline, window: Window, plots: Rect, area: Rect) {
    let (painter, palette, zone) = (ui.painter(), view.palette, &view.host.time_zone);
    let baseline = area.top() + AXIS_HEIGHT - space::MD;
    let font = data_font(text::CAPTION);
    let now = painter.text(
        pos2(plots.right(), baseline),
        Align2::RIGHT_BOTTOM,
        "now",
        font.clone(),
        palette.text_tertiary,
    );
    let mut taken = vec![now];
    if let Some(at) = timeline.cursor
        && (0.0..=1.0).contains(&window.position(at))
    {
        let label = value::time_of_day(at.unix_millis, zone, true);
        let galley = painter.layout_no_wrap(label, data_strong(text::TABLE), palette.window);
        let size = galley.size() + vec2(space::LG, space::XS);
        let half = size.x / 2.0;
        let x = (plots.left() + window.position(at) * plots.width())
            .clamp(area.left() + half, area.right() - half);
        let rect = Rect::from_center_size(pos2(x, baseline - size.y / 2.0 - 1.0), size);
        painter.rect_filled(rect, radius::CONTROL, palette.text);
        painter.galley(rect.center() - galley.size() / 2.0, galley, palette.window);
        taken.push(rect);
    }
    let step_millis = 1000
        * match timeline.range {
            Range::Minute => 15,
            Range::FiveMinutes => 60,
            Range::QuarterHour => 180,
            Range::Hour => 600,
            Range::Day => 10_800,
        };
    let start = window.end.unix_millis - window.length.as_millis() as i64;
    // Counted in local time, so that three-hour steps fall on midnight and noon.
    let offset = value::offset_millis(start, zone);
    let mut tick = (start + offset).div_euclid(step_millis) * step_millis + step_millis - offset;
    while tick < window.end.unix_millis {
        let position = (tick - start) as f32 / window.length.as_millis() as f32;
        let label = value::time_of_day(tick, zone, timeline.range == Range::Minute);
        let galley = painter.layout_no_wrap(label, font.clone(), palette.text_tertiary);
        let at = pos2(plots.left() + position * plots.width(), baseline);
        let rect = Align2::CENTER_BOTTOM.anchor_size(at, galley.size());
        let free = !taken
            .iter()
            .any(|other| other.expand(space::MD).intersects(rect));
        if free && rect.left() >= plots.left() - space::XL {
            painter.galley(rect.min, galley, palette.text_tertiary);
            taken.push(rect);
        }
        tick += step_millis;
    }
}

fn draw(ui: &Ui, view: &View<'_>, timeline: &mut Timeline, lane: &Lane, window: Window) {
    let (painter, palette) = (ui.painter(), view.palette);
    let metric = lane.metric;
    let selected = timeline.metric == metric && !lane.quiet;
    let head = Rect::from_min_size(lane.rect.min, vec2(LABEL_WIDTH, lane.rect.height()));
    let units = view.settings.units;

    if !lane.quiet {
        let response = ui.interact(head, ui.scope_id().with(("lane", metric)), Sense::click());
        response.widget_info(|| {
            let reading = match &lane.now {
                Reading::Available(now) => value::figure(metric, *now, units, None).text(),
                Reading::Unavailable(_) => "no reading".to_owned(),
            };
            let name = value::name(metric);
            WidgetInfo::selected(
                Role::RadioButton,
                true,
                selected,
                format!("{name}, {reading}"),
            )
        });
        if response.clicked() {
            timeline.metric = metric;
        }
        if response.hovered() {
            painter.rect_filled(head, 0.0, palette.hover);
        }
        if response.has_focus() {
            focus_ring(painter, head.shrink(2.0), palette);
        }
    }
    if selected {
        let mark = Rect::from_min_size(lane.rect.min, vec2(stroke::BAR, lane.rect.height()));
        painter.rect_filled(
            mark.shrink2(vec2(0.0, space::MD)),
            0.0,
            metric_color(metric, palette),
        );
    }

    let left = lane.rect.left() + space::LG;
    let title_y = if lane.quiet {
        lane.rect.center().y
    } else {
        lane.rect.top() + space::XL
    };
    let color = metric_color(metric, palette);
    icon(
        painter,
        metric_icon(metric),
        pos2(left, title_y - 7.0),
        14.0,
        color,
    );
    painter.text(
        pos2(left + 19.0, title_y),
        Align2::LEFT_CENTER,
        value::name(metric),
        ui_font(text::BODY),
        palette.text_secondary,
    );
    let rule = Stroke::new(stroke::HAIRLINE, palette.border);
    painter.hline(lane.rect.x_range(), lane.rect.bottom(), rule);

    if lane.quiet {
        let reason = match (&lane.now, view.measures(metric)) {
            (Reading::Unavailable(reason), true) => {
                let explanation = explanation(value::name(metric), reason);
                explanation.detail.unwrap_or(explanation.title)
            }
            _ => "Not measured on this computer".to_owned(),
        };
        label_at(
            painter,
            pos2(lane.plot.left(), title_y),
            Align2::LEFT_CENTER,
            &format!("No reading. {reason}"),
            ui_font(text::CAPTION),
            palette.text_tertiary,
            lane.plot.width(),
        );
        return;
    }

    let compare = timeline.compare;
    let at_cursor = timeline.cursor;
    let reach = tolerance(view, metric, timeline.range);
    let interval =
        value::topic(metric).map_or(Duration::from_secs(1), |topic| view.interval(topic));
    let points = timeline.points(view, metric);

    let start = window.start().monotonic;
    let shown = &points[points.partition_point(|point| point.0.monotonic < start)..];
    let relevant = if compare { points.as_slice() } else { shown };
    let highest = relevant.iter().map(|point| point.1).fold(0.0, f64::max);
    let ceiling = timeline::ceiling(metric, highest, units);
    let columns = lane.plot.width().max(1.0) as usize;
    painter.hline(
        lane.plot.x_range(),
        lane.plot.top(),
        Stroke::new(stroke::HAIRLINE, palette.grid),
    );
    if compare {
        let earlier = Window {
            end: window.start(),
            ..window
        };
        let lines = timeline::lines(points, earlier, interval, columns);
        timeline::paint(
            painter,
            lane.plot,
            &lines,
            ceiling,
            palette.border_strong,
            GraphStyle::Line,
        );
    }
    let lines = timeline::lines(points, window, interval, columns);
    timeline::paint(painter, lane.plot, &lines, ceiling, color, GraphStyle::Area);
    painter.text(
        pos2(lane.plot.right(), lane.plot.top() + space::HAIR),
        Align2::RIGHT_TOP,
        value::figure(metric, ceiling, units, Some(0)).text(),
        data_font(text::AXIS),
        palette.text_tertiary,
    );

    let inspected = at_cursor.map(|at| timeline::nearest(points, at, reach));
    if let Some(Some((at, value))) = inspected {
        let position = window.position(at);
        if (0.0..=1.0).contains(&position) {
            let height = (value / ceiling).clamp(0.0, 1.0) as f32 * lane.plot.height();
            let dot = pos2(
                lane.plot.left() + position * lane.plot.width(),
                lane.plot.bottom() - height,
            );
            painter.circle_filled(dot, 3.0, color);
        }
    }
    let reading = match (&inspected, &lane.now) {
        (Some(point), _) => point.map(|(_, value)| value),
        (None, Reading::Available(now)) => Some(*now),
        (None, Reading::Unavailable(_)) => None,
    };
    figures(
        ui,
        view,
        lane,
        pos2(left, title_y + space::MD),
        reading,
        inspected.is_some(),
    );
}

/// The large figure, and the current one beneath while the cursor is placed.
fn figures(
    ui: &Ui,
    view: &View<'_>,
    lane: &Lane,
    at: Pos2,
    reading: Option<f64>,
    inspecting: bool,
) {
    let (painter, palette, units) = (ui.painter(), view.palette, view.settings.units);
    let below = if let Some(reading) = reading {
        let figure = value::figure(lane.metric, reading, units, None);
        let number = painter.text(
            at,
            Align2::LEFT_TOP,
            figure.number,
            data_strong(text::READING),
            palette.text,
        );
        painter.text(
            number.right_bottom() + vec2(space::HAIR, -space::XS),
            Align2::LEFT_BOTTOM,
            figure.unit,
            data_font(text::TABLE),
            palette.text_secondary,
        );
        number.bottom()
    } else {
        let rect = painter.text(
            at + vec2(0.0, space::XS),
            Align2::LEFT_TOP,
            "No reading",
            ui_font(text::BODY),
            palette.text_secondary,
        );
        rect.bottom()
    };
    let note = match &lane.now {
        Reading::Available(now) if inspecting => {
            format!(
                "now {}",
                value::figure(lane.metric, *now, units, None).text()
            )
        }
        Reading::Unavailable(reason) if !inspecting => {
            explanation(value::name(lane.metric), reason).title
        }
        _ => return,
    };
    if below + text::CAPTION < lane.rect.bottom() {
        label_at(
            painter,
            pos2(at.x, below),
            Align2::LEFT_TOP,
            &note,
            data_font(text::CAPTION),
            palette.text_tertiary,
            LABEL_WIDTH,
        );
    }
}
