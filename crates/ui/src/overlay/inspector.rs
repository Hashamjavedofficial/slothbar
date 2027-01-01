//! One application on one time axis: every resource it uses, its processes, and what else was
//! running at an earlier moment.

use std::time::Duration;

use egui::{Align2, Rect, Sense, Vec2, WidgetInfo, pos2, vec2};
use slothbar_core::applications::{Application, Usage};
use slothbar_core::overlay::{HistoryRange, OverlayKind};
use slothbar_core::sample::ProcessKey;
use slothbar_core::units::UnitFormat;
use slothbar_core::{Timestamp, Topic};
use slothbar_theme::tokens::{space, stroke, text};
use slothbar_theme::{
    Metric, cursor, data_font, data_strong, focus_ring, hang_line, plot, ui_medium,
};

use super::content::columns;
use super::ending::{self, EndQuestion};
use super::graph::{Axis, Series, range_buttons, range_label, resample, round_up};
use super::paint::{Canvas, Level, Notice, duration_text, memory_text};
use super::table::{RowId, TableView, Totals, member_name, table};
use super::window::Window;
use super::{Action, Inputs, Shared, past};

pub(crate) const SIZE: Vec2 = vec2(555.0, 628.0);

const HEADER_HEIGHT: f32 = 52.0;
const AXIS_HEIGHT: f32 = 34.0;
const FOOTER_HEIGHT: f32 = 26.0;
const LANE_HEIGHT: f32 = 41.0;
/// A lane this low still fits its name and value on one line.
const MIN_LANE_HEIGHT: f32 = 21.0;
/// Less than this cuts off its text.
const LEAST_LANE_HEIGHT: f32 = 16.0;
/// Room for the table's search box, its header and three rows.
const MIN_TABLE_HEIGHT: f32 = 134.0;
/// Narrower than this, the ranges get a row of their own.
const WIDE: f32 = 480.0;
/// Longer ranges need recorded history, which holds one hour.
const RANGES: [HistoryRange; 4] = [
    HistoryRange::Minute,
    HistoryRange::FiveMinutes,
    HistoryRange::FifteenMinutes,
    HistoryRange::Hour,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lane {
    Cpu,
    Gpu,
    Memory,
    VideoMemory,
    DiskRead,
    DiskWrite,
    Download,
    Upload,
}

impl Lane {
    const ALL: [Self; 8] = [
        Self::Cpu,
        Self::Gpu,
        Self::Memory,
        Self::VideoMemory,
        Self::DiskRead,
        Self::DiskWrite,
        Self::Download,
        Self::Upload,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
            Self::Memory => "Memory",
            Self::VideoMemory => "VRAM",
            Self::DiskRead => "Disk read",
            Self::DiskWrite => "Disk write",
            Self::Download => "Download",
            Self::Upload => "Upload",
        }
    }

    const fn metric(self) -> Metric {
        match self {
            Self::Cpu => Metric::Cpu,
            Self::Gpu | Self::VideoMemory => Metric::Gpu,
            Self::Memory => Metric::Ram,
            Self::DiskRead | Self::DiskWrite => Metric::Disk,
            Self::Download => Metric::Download,
            Self::Upload => Metric::Upload,
        }
    }

    fn value(self, usage: &Usage) -> Option<f64> {
        let gpu = usage.gpu.value();
        let rate = || usage.network.value()?.rate.value().copied();
        match self {
            Self::Cpu => usage.cpu.value().copied().map(f64::from),
            Self::Gpu => gpu?.percent.value().copied().map(f64::from),
            Self::Memory => Some(usage.memory as f64),
            Self::VideoMemory => gpu?.dedicated.value().map(|bytes| *bytes as f64),
            Self::DiskRead => usage.disk_read.value().copied(),
            Self::DiskWrite => usage.disk_write.value().copied(),
            Self::Download => Some(rate()?.received),
            Self::Upload => Some(rate()?.transmitted),
        }
    }

    /// The value of an application whose processes are in several groups.
    fn total(self, apps: &[Application]) -> Option<f64> {
        let values = apps.iter().filter_map(|app| self.value(&app.usage));
        if self == Self::Gpu {
            // Engines run at the same time, so they are never added together.
            values.reduce(f64::max)
        } else {
            values.reduce(|sum, value| sum + value)
        }
    }

    fn text(self, value: f64, units: UnitFormat) -> String {
        match self {
            Self::Cpu | Self::Gpu => format!("{value:.1}%"),
            Self::Memory | Self::VideoMemory => memory_text(units, value as u64),
            Self::DiskRead | Self::DiskWrite => format!("{}/s", units.bytes(value as u64)),
            Self::Download | Self::Upload => units.rate(value),
        }
    }

    /// The least that the full height stands for, so that a nearly idle program looks idle.
    const fn least_scale(self) -> f64 {
        match self {
            Self::Cpu | Self::Gpu => 5.0,
            Self::Memory | Self::VideoMemory => 16.0 * 1024.0 * 1024.0,
            Self::DiskRead | Self::DiskWrite => 100_000.0,
            Self::Download | Self::Upload => 12_500.0,
        }
    }
}

/// The application in view and what was measured of it while it was in view.
#[derive(Default)]
pub(crate) struct Inspector {
    process: Option<ProcessKey>,
    /// The application as it was last seen, which outlives the application itself.
    app: Option<Application>,
    seen_at: Option<Timestamp>,
    recorded: [Vec<(Timestamp, f64)>; Lane::ALL.len()],
    /// The newest process sample that was looked at.
    looked_at: Option<Timestamp>,
    running: bool,
    /// When and for which range `series` was made.
    drawn: Option<(HistoryRange, u64, Option<Timestamp>)>,
    series: Vec<Series>,
}

impl Inspector {
    pub fn new(process: ProcessKey) -> Self {
        Self {
            process: Some(process),
            ..Self::default()
        }
    }

    /// Takes in the latest sample.
    pub fn update(&mut self, inputs: &Inputs<'_>, apps: &[Application]) {
        let Some(process) = self.process else {
            return;
        };
        let measured = inputs
            .snapshot
            .processes
            .last_good
            .as_ref()
            .map(|(at, _)| *at);
        if measured.is_none() || measured == self.looked_at {
            return;
        }
        let first_look = self.looked_at.is_none();
        self.looked_at = measured;
        let current = apps
            .iter()
            .find(|app| app.contains(process))
            .filter(|app| !self.has_ended(app));
        self.running = current.is_some();
        if let (Some(app), Some(at)) = (current, measured) {
            if first_look {
                self.recall(inputs, app);
            }
            for lane in Lane::ALL {
                self.record(at, std::slice::from_ref(app), lane);
            }
            self.app = Some(app.clone());
            self.seen_at = Some(at);
        } else if first_look
            && let Some((at, app)) = inputs
                .activity
                .and_then(|log| past::find(log, inputs.now, process))
        {
            self.recall(inputs, &app);
            self.app = Some(app);
            self.seen_at = Some(at);
        }
    }

    /// Linux lists a program that has ended until its parent asks for the result. Its memory is
    /// already gone then.
    fn has_ended(&self, now: &Application) -> bool {
        let before = self.app.as_ref().map_or(0, |app| app.usage.memory);
        now.usage.memory == 0 && before > 0
    }

    /// Fills the graphs from the record of the last hour.
    fn recall(&mut self, inputs: &Inputs<'_>, app: &Application) {
        let Some(log) = inputs.activity else { return };
        let is_private = |app: &Application| app.usage.private_memory.value().is_some();
        past::each_sample(
            log,
            inputs.now,
            |key| app.contains(key),
            |at, groups| {
                // Private and resident memory on one line would look like a jump.
                let comparable = groups
                    .iter()
                    .all(|group| is_private(group) == is_private(app));
                for lane in Lane::ALL {
                    if lane != Lane::Memory || comparable {
                        self.record(at, groups, lane);
                    }
                }
            },
        );
    }

    fn record(&mut self, at: Timestamp, apps: &[Application], lane: Lane) {
        let points = &mut self.recorded[lane as usize];
        if points
            .last()
            .is_some_and(|(last, _)| last.monotonic >= at.monotonic)
        {
            return;
        }
        let had_memory = points.last().is_some_and(|(_, value)| *value > 0.0);
        if let Some(value) = lane.total(apps)
            && !(lane == Lane::Memory && value == 0.0 && had_memory)
        {
            points.push((at, value));
        }
        let expired = points.partition_point(|(then, _)| {
            at.elapsed_since(*then) > HistoryRange::Hour.duration() + Duration::from_secs(60)
        });
        // Moving every point on every sample would be wasteful.
        if expired > 256 {
            points.drain(..expired);
        }
    }

    fn resample(&mut self, range: HistoryRange, inputs: &Inputs<'_>) {
        let key = (range, inputs.now.monotonic.as_secs(), self.looked_at);
        if self.drawn == Some(key) {
            return;
        }
        self.drawn = Some(key);
        let sampling = &inputs.settings.sampling;
        self.series = self
            .recorded
            .iter()
            .map(|points| {
                resample(
                    points,
                    inputs.now,
                    range,
                    sampling.interval(Topic::Processes, false),
                    sampling.interval(Topic::Processes, true).mul_f32(2.5),
                )
            })
            .collect();
    }

    /// Whether the application is known to have closed. An old process list proves nothing.
    fn closed(&self) -> bool {
        !self.running && self.looked_at.is_some() && self.app.is_some()
    }
}

pub(crate) fn show(window: &mut Window, canvas: &mut Canvas<'_>, shared: &mut Shared<'_>) {
    let inputs = shared.inputs;
    window.inspector.update(inputs, shared.all_devices);
    if !RANGES.contains(&window.range) {
        window.range = HistoryRange::Hour;
    }
    window.inspector.resample(window.range, inputs);

    header(window, canvas, shared);
    let Some(app) = window.inspector.app.clone() else {
        canvas.y += AXIS_HEIGHT - space::LG;
        hang_line(
            canvas.ui.painter(),
            pos2(canvas.rect.left(), canvas.y),
            canvas.rect.width(),
            canvas.p.border_strong,
        );
        canvas.y += stroke::BAR + space::LG;
        canvas.notice_block(&if window.inspector.looked_at.is_none() {
            Notice::new(Level::Info, "Measuring this application")
        } else {
            Notice::new(Level::History, "This application has closed")
                .detail("Nothing was recorded about it while it was running.")
        });
        return;
    };
    if window.inspector.closed() {
        closed_notice(window, canvas, &app, shared);
    }

    let bottom = canvas.rect.bottom() - FOOTER_HEIGHT;
    let foot = ending::show(window, canvas, bottom, shared);
    let room = foot - canvas.y - AXIS_HEIGHT - stroke::BAR;
    let lanes = Lane::ALL.len() as f32;
    let beside_table = (room - MIN_TABLE_HEIGHT) / lanes;
    // The graphs are the point of this view, so the table is the first to go.
    let lane_height = if beside_table >= MIN_LANE_HEIGHT {
        beside_table.min(LANE_HEIGHT)
    } else {
        (room / lanes).min(LANE_HEIGHT)
    }
    .floor();
    // In the smallest window, a question leaves no room for them.
    if lane_height >= LEAST_LANE_HEIGHT {
        draw_lanes(window, canvas, lane_height, &app, inputs);
    }
    let footer = if foot - canvas.y >= MIN_TABLE_HEIGHT - 1.0 {
        processes(window, canvas, foot, &app, shared)
    } else {
        None
    };
    draw_footer(canvas, bottom, footer, shared);
}

fn header(window: &mut Window, canvas: &mut Canvas<'_>, shared: &mut Shared<'_>) {
    let p = canvas.p;
    let top = canvas.rect.top();
    window.drag_area(canvas, HEADER_HEIGHT, shared.inputs.now);
    let (buttons_left, _, _) = window.title_buttons(canvas, shared.actions, &[]);
    let wide = canvas.rect.width() >= WIDE;
    let mut text_right = buttons_left - space::SM;
    if wide {
        let width: f32 = RANGES
            .iter()
            .map(|range| {
                canvas.width_of(range_label(*range), data_strong(text::TABLE))
                    + 2.0 * space::MD
                    + space::HAIR
            })
            .sum();
        let left = buttons_left - space::MD - width;
        range_buttons(canvas, left, top + 18.0, &RANGES, &mut window.range);
        text_right = left - space::SM;
    }

    let left = canvas.left() + 38.0;
    let mut name = "Application".to_owned();
    let mut detail = String::new();
    if let Some(app) = &window.inspector.app {
        let tile = Rect::from_min_size(pos2(canvas.left(), top + 11.0), vec2(28.0, 28.0));
        shared
            .names
            .draw_icon(canvas, shared.inputs.catalog, app, tile);
        name = shared.names.name(app);
        detail = subtitle(app, &window.inspector, shared.inputs.now);
    }
    let title = canvas.clipped(
        pos2(left, top + 18.0),
        text_right - left,
        &name,
        ui_medium(text::TITLE),
        p.text,
    );
    let mut below_right = canvas.right();
    if let Some(app) = &window.inspector.app
        && !window.inspector.closed()
        && (shared.inputs.may_end)(app.root, &app.name)
    {
        let link = canvas.link(pos2(below_right, top + 38.0), "Close program…");
        if link.clicked() {
            let row = RowId {
                app: app.root,
                member: None,
            };
            window.question = EndQuestion::new(row, shared);
        }
        below_right = link.rect.left() - space::SM;
    }
    let below = canvas.clipped(
        pos2(left, top + 36.0),
        below_right - left,
        &detail,
        data_font(text::TABLE),
        p.text_secondary,
    );
    canvas.describe(title.union(below), "title", &format!("{name}, {detail}"));
    canvas.y = top + HEADER_HEIGHT;
    if !wide {
        range_buttons(
            canvas,
            canvas.left(),
            canvas.y + 12.0,
            &RANGES,
            &mut window.range,
        );
        canvas.y += 26.0;
    }
}

fn subtitle(app: &Application, inspector: &Inspector, now: Timestamp) -> String {
    let started = app
        .started_at
        .and_then(|seconds| i64::try_from(seconds).ok())
        .unwrap_or(0)
        * 1000;
    let lasted = |until: Timestamp| {
        let millis = u64::try_from(until.unix_millis - started).ok()?;
        (started > 0).then(|| duration_text(Duration::from_millis(millis)))
    };
    let children = match app.child_count() {
        0 => "1 process".to_owned(),
        1 => "1 child process".to_owned(),
        count => format!("{count} child processes"),
    };
    if inspector.closed() {
        let ran = inspector.seen_at.and_then(lasted);
        return ran.map_or_else(|| "Closed".to_owned(), |ran| format!("Ran for {ran}"));
    }
    match lasted(now) {
        Some(up) => format!("{children}, up {up}"),
        None => children,
    }
}

/// Says when it closed. A program of the same name that runs now is a different one, so it is
/// offered and never swapped in.
fn closed_notice(
    window: &mut Window,
    canvas: &mut Canvas<'_>,
    app: &Application,
    shared: &mut Shared<'_>,
) {
    let ago = window
        .inspector
        .seen_at
        .map(|at| duration_text(shared.inputs.now.elapsed_since(at)))
        .unwrap_or_default();
    let successor = shared
        .all_devices
        .iter()
        .filter(|other| other.name == app.name)
        .max_by_key(|other| other.root.start);
    let center = canvas.y + 10.0;
    let mut row = Canvas {
        ui: &mut *canvas.ui,
        p: canvas.p,
        rect: canvas.rect,
        y: canvas.y,
    };
    let clicked = successor.is_some()
        && row
            .link(pos2(row.right(), center), "Show the running one")
            .clicked();
    if successor.is_some() {
        row.rect.max.x -= 130.0;
    }
    row.notice_line(
        &Notice::new(Level::History, format!("Closed {ago} ago")),
        None,
    );
    canvas.y = row.y;
    if clicked && let Some(successor) = successor {
        shared.inspect = Some(successor.root);
    }
}

fn draw_lanes(
    window: &mut Window,
    canvas: &mut Canvas<'_>,
    height: f32,
    app: &Application,
    inputs: &Inputs<'_>,
) {
    let p = canvas.p;
    let units = inputs.settings.units;
    let inspector = &window.inspector;
    let bar_top = canvas.y + AXIS_HEIGHT;
    let top = bar_top + stroke::BAR;
    let bottom = top + height * Lane::ALL.len() as f32;
    let one_line = height < 34.0;
    let label_width = if one_line { 150.0 } else { 116.0 };
    let plots = Rect::from_min_max(
        pos2(canvas.left() + label_width, top),
        pos2(canvas.right(), bottom),
    );
    let axis = Axis::new(plots, &inspector.series[0]);

    // All lanes share one cursor, so they are one control.
    let id = canvas.ui.scope_id().with("lanes");
    let area = plots.with_min_y(canvas.y);
    let response = canvas.ui.interact(area, id, Sense::click_and_drag());
    axis.place_cursor(canvas.ui, &response, &mut window.cursor);
    let placed = window.cursor.and_then(|at| Some((at, axis.x_of(at)?)));

    let label = |x: f32, align: Align2, text: String| {
        canvas.text(
            pos2(x, bar_top - 4.0),
            align,
            text,
            data_font(text::CAPTION),
            p.text_tertiary,
        )
    };
    let from = format!("{} ago", duration_text(window.range.duration()));
    let start = label(plots.left(), Align2::LEFT_BOTTOM, from);
    let now_label = label(plots.right(), Align2::RIGHT_BOTTOM, "now".to_owned());
    hang_line(
        canvas.ui.painter(),
        pos2(canvas.rect.left(), bar_top),
        canvas.rect.width(),
        p.accent,
    );

    let mut spoken = String::new();
    for (index, lane) in Lane::ALL.into_iter().enumerate() {
        let series = &inspector.series[index];
        let color = lane.metric().color(p);
        let row = Rect::from_min_size(
            pos2(canvas.rect.left(), top + height * index as f32),
            vec2(canvas.rect.width(), height),
        );
        let current = inspector
            .running
            .then(|| lane.value(&app.usage))
            .flatten()
            .map(|value| lane.text(value, units));
        let shown = match placed {
            Some((at, _)) => series
                .at(at)
                .map(|value| lane.text(f64::from(value), units)),
            None => current.clone(),
        };
        let max = round_scale(f64::from(series.max()).max(lane.least_scale()), lane);
        let plot_rect = Rect::from_min_max(
            pos2(plots.left(), row.top() + if one_line { 3.0 } else { 8.0 }),
            pos2(
                plots.right(),
                row.bottom() - if one_line { 3.0 } else { 5.0 },
            ),
        );
        plot(
            canvas.ui.painter(),
            plot_rect,
            &series.values,
            max as f32,
            color,
        );

        let name_y = if one_line {
            row.center().y
        } else {
            row.top() + 11.0
        };
        let swatch = Rect::from_min_size(pos2(canvas.left(), name_y - 1.5), vec2(10.0, 3.0));
        canvas.ui.painter().rect_filled(swatch, 0.0, color);
        canvas.text(
            pos2(canvas.left() + 14.0, name_y),
            Align2::LEFT_CENTER,
            lane.name(),
            data_font(text::TABLE),
            p.text_secondary,
        );
        let missing = shown.is_none();
        let value = shown.unwrap_or_else(|| {
            if placed.is_some() {
                "Not measured".to_owned()
            } else if inspector.running {
                "Not reported".to_owned()
            } else {
                "Closed".to_owned()
            }
        });
        let (font, value_color) = if missing {
            (data_font(text::TABLE), p.text_tertiary)
        } else {
            (data_strong(text::BODY), p.text)
        };
        let (at, align) = if one_line {
            (pos2(plots.left() - space::SM, name_y), Align2::RIGHT_CENTER)
        } else {
            (pos2(canvas.left(), row.top() + 28.0), Align2::LEFT_CENTER)
        };
        canvas.text(at, align, &value, font, value_color);
        if let (Some(_), Some(current), false) = (placed, &current, one_line) {
            let label = format!("now {current}");
            let width = canvas.width_of(&label, data_font(text::CAPTION));
            // The graph runs underneath, so the text brings its own background.
            let back = Rect::from_min_size(
                pos2(plots.right() - width - 2.0, row.top() + 3.0),
                vec2(width + 2.0, 13.0),
            );
            canvas
                .ui
                .painter()
                .rect_filled(back, 0.0, p.panel.gamma_multiply(0.85));
            canvas.text(
                pos2(plots.right(), row.top() + 3.0),
                Align2::RIGHT_TOP,
                label,
                data_font(text::CAPTION),
                p.text_secondary,
            );
        }
        canvas.rule(row.bottom() - 1.0, p.grid);
        let sentence = format!("{} {value}", lane.name());
        let labels = row.with_max_x(plots.left());
        canvas
            .describe(labels, ("lane", lane.name()), &sentence)
            .on_hover_text(format!(
                "Full height is {}. {}",
                lane.text(max, units),
                about(lane, app)
            ));
        spoken.push_str(", ");
        spoken.push_str(&sentence);
    }

    let moment = placed.map_or_else(
        || "Now".to_owned(),
        |(at, _)| {
            format!(
                "{} ago",
                duration_text(inputs.now.monotonic.saturating_sub(at))
            )
        },
    );
    if let Some((_, x)) = placed {
        cursor(canvas.ui.painter(), x, bar_top, bottom, p);
        let galley = canvas.galley(&moment, data_strong(text::CAPTION), p.panel);
        let width = galley.size().x + 2.0 * space::SM;
        let left = (x - width / 2.0).clamp(plots.left() - width / 2.0, plots.right() - width);
        let flag = Rect::from_min_size(pos2(left, bar_top - 24.0), vec2(width, 16.0));
        for covered in [start, now_label] {
            if covered.intersects(flag) {
                canvas
                    .ui
                    .painter()
                    .rect_filled(covered.expand(1.0), 0.0, p.panel);
                hang_line(
                    canvas.ui.painter(),
                    pos2(covered.left() - 1.0, bar_top),
                    covered.width() + 2.0,
                    p.accent,
                );
            }
        }
        canvas.ui.painter().rect_filled(flag, 2.0, p.text);
        canvas
            .ui
            .painter()
            .galley(flag.center() - galley.size() / 2.0, galley, p.panel);
    } else if let Some(pointer) = response.hover_pos() {
        canvas.ui.painter().vline(
            pointer.x,
            top..=bottom,
            egui::Stroke::new(stroke::HAIRLINE, p.border_strong),
        );
    }
    if response.has_focus() {
        focus_ring(canvas.ui.painter(), plots.expand(1.0), p);
    }
    response.widget_info(|| {
        WidgetInfo::labeled(egui::Role::Slider, true, format!("Time, {moment}{spoken}"))
    });
    canvas.y = bottom;
}

/// A round top for a lane, in the steps its unit counts in.
fn round_scale(value: f64, lane: Lane) -> f64 {
    let step: f64 = match lane {
        Lane::Memory | Lane::VideoMemory => 1024.0,
        _ => 1000.0,
    };
    let unit = step.powf(value.log(step).floor().max(0.0));
    round_up(value / unit) * unit
}

/// How a lane is counted.
fn about(lane: Lane, app: &Application) -> &'static str {
    match lane {
        Lane::Cpu => "100% is every core of this computer.",
        Lane::Gpu => "The busiest engine. Engines are not added together.",
        Lane::Memory if app.usage.private_memory.value().is_some() => {
            "Private memory. Memory shared with others is left out."
        }
        Lane::Memory => "Shared memory counts once for each process.",
        Lane::VideoMemory => "Dedicated memory on the graphics processor.",
        Lane::DiskRead | Lane::DiskWrite => {
            "Everything the application reads or writes, which can include network drives."
        }
        Lane::Download | Lane::Upload => "Includes traffic inside your local network.",
    }
}

/// Lists the application's processes, or with the cursor placed, the applications that were
/// running then. Returns a line on what is listed.
fn processes(
    window: &mut Window,
    canvas: &mut Canvas<'_>,
    foot: f32,
    app: &Application,
    shared: &mut Shared<'_>,
) -> Option<String> {
    let inputs = shared.inputs;
    let (rows, footer, live) = match window.cursor {
        Some(at) => match past::at(
            inputs.activity,
            at,
            window.range.resolution(),
            inputs.settings,
        ) {
            Ok(past) => {
                let footer = past.footer();
                (past.apps, footer, false)
            }
            Err(notice) => {
                past::explain(canvas, &notice, shared.actions);
                return None;
            }
        },
        None if !window.inspector.running => {
            canvas.y += space::MD;
            canvas.notice_block(
                &Notice::new(Level::History, "Its processes have closed")
                    .detail("Click a moment above to see what was running then."),
            );
            return None;
        }
        None => {
            // A search belongs to the list of applications, not to this one.
            window.table.search.clear();
            let rows = app
                .members
                .iter()
                .map(|member| Application {
                    root: member.key,
                    started_at: member.started_at,
                    name: member_name(app, member).into(),
                    usage: member.usage.clone(),
                    members: Vec::new(),
                })
                .collect();
            (rows, String::new(), true)
        }
    };
    // The rows are called by what they do.
    let may_end = |process, _: &str| (inputs.may_end)(process, &app.name);
    // Room for the mark over the sorted column.
    canvas.y += space::XS;
    let output = table(
        canvas,
        foot,
        &mut window.table,
        TableView {
            apps: &rows,
            columns: columns(OverlayKind::Inspector),
            totals: Totals {
                units: inputs.settings.units,
                memory: None,
            },
            names: shared.names,
            catalog: inputs.catalog,
            row_height: inputs.density.row_height(),
            last_row: None,
            growth: &|_| None,
            empty: "No processes",
            processes: live,
            may_end: if live { &may_end } else { &|_, _| false },
        },
    );
    if let Some(row) = output.end {
        let row = RowId {
            app: app.root,
            member: Some(row.app),
        };
        window.question = EndQuestion::new(row, shared);
    }
    shared.inspect = output.open.or(shared.inspect);
    (!footer.is_empty()).then_some(footer)
}

fn draw_footer(canvas: &Canvas<'_>, top: f32, line: Option<String>, shared: &mut Shared<'_>) {
    let recording = shared.inputs.settings.application_history;
    let line = line.unwrap_or_else(|| {
        if recording {
            "Readings follow the cursor. Recorded on this computer only".to_owned()
        } else {
            "Readings follow the cursor. Recording starts when this opens".to_owned()
        }
    });
    canvas.rule(top, canvas.p.border);
    let center = top + FOOTER_HEIGHT / 2.0;
    let link = canvas.link(pos2(canvas.right(), center), "History settings");
    if link.clicked() {
        shared.actions.push(Action::OpenHistorySettings);
    }
    let area = canvas.clipped(
        pos2(canvas.left(), center),
        link.rect.left() - canvas.left() - space::MD,
        &line,
        data_font(text::CAPTION),
        canvas.p.text_tertiary,
    );
    canvas.describe(area, "footer", &line).on_hover_text(line);
}
