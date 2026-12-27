//! Data plans, and usage per day, week, month and year.

use egui::{
    Align2, Color32, Frame, Margin, Panel, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui,
    WidgetInfo, pos2, vec2,
};
use jiff::civil::Date;
use slothbar_analytics::TimeRange;
use slothbar_analytics::calendar::Period;
use slothbar_analytics::quota::{LimitStatus, NoForecast, PlanStatus};
use slothbar_analytics::usage::{Comparison, Direction, RangeUsage};
use slothbar_core::layout::Metric;
use slothbar_core::sample::OutageEnd;
use slothbar_core::usage::{Cycle, DataPlan, PlanScope, ReportFormat};
use slothbar_theme::tokens::{space, stroke, text};
use slothbar_theme::{Icon, data_font, data_strong, icon, ui_font, ui_medium};

use super::network::state_text;
use crate::controls::{
    Explanation, button, caption, choice, explain, heading, label_at, link, rule, segmented,
    show_focus,
};
use crate::records::{Periods, Question, UsedIn};
use crate::table::{self, Column, RowStyle, column};
use crate::window::{Page, Section};
use crate::{Action, View, timeline, value};

const CHART_HEIGHT: f32 = 176.0;
/// Room for the scale beside the bars.
const SCALE_WIDTH: f32 = 60.0;
const BAR_MAX: f32 = 24.0;
/// How many of the latest outages are listed.
const OUTAGES: usize = 5;

/// How usage is divided.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Span {
    #[default]
    Days,
    Weeks,
    Months,
    Years,
    /// The billing periods of the chosen plan.
    Billing,
    /// Dates that the user chose.
    Dates,
}

/// What the page remembers while the window is open.
#[derive(Debug, Default)]
pub struct Reports {
    /// The chosen data plan, or `None` for all physical adapters.
    plan: Option<String>,
    span: Span,
    from: String,
    to: String,
    /// The first day of the period in the side panel, or `None` for the latest.
    chosen: Option<Date>,
    /// The first day of the period it is compared with, or `None` for the one before.
    against: Option<Date>,
    /// The time that the side panel describes.
    shown: Option<TimeRange>,
}

impl Reports {
    /// Which periods are shown.
    fn question(&self, plans: &[DataPlan]) -> Option<Question> {
        let plan = self.plan(plans);
        let scope = plan.map_or(PlanScope::Automatic, |plan| plan.scope.clone());
        let (cycle, count) = match self.span {
            Span::Days => (Cycle::Day, 30),
            Span::Weeks => (Cycle::Week, 13),
            Span::Months => (Cycle::Month { day: 1 }, 12),
            Span::Years => (Cycle::Year, 5),
            Span::Billing => (plan.map_or(Cycle::Month { day: 1 }, |plan| plan.cycle), 12),
            Span::Dates => {
                let (first_day, last_day) = self.dates()?;
                return Some(Question::Dates {
                    scope,
                    first_day,
                    last_day,
                });
            }
        };
        Some(Question::Periods {
            scope,
            cycle,
            count,
        })
    }

    /// What the page wants to know.
    #[must_use]
    pub fn questions(&self, plans: &[DataPlan]) -> Vec<Question> {
        let connection = self.shown.map(Question::Connection);
        self.question(plans).into_iter().chain(connection).collect()
    }

    fn plan<'a>(&self, plans: &'a [DataPlan]) -> Option<&'a DataPlan> {
        let chosen = self.plan.as_ref()?;
        plans.iter().find(|plan| plan.id == *chosen)
    }

    /// The dates in the two fields, if both can be read and are in order.
    fn dates(&self) -> Option<(Date, Date)> {
        let date = |text: &str| text.trim().parse::<Date>().ok();
        let (from, to) = (date(&self.from)?, date(&self.to)?);
        (from <= to).then_some((from, to))
    }

    fn forget_choice(&mut self) {
        self.chosen = None;
        self.against = None;
    }
}

/// Draws the page. Returns actions, and another page to open.
pub fn show(ui: &mut Ui, view: &View<'_>, state: &mut Reports) -> (Vec<Action>, Option<Page>) {
    let (mut actions, mut open) = (Vec::new(), None);
    let plans = &view.settings.usage.plans;
    if state.plan(plans).is_none() {
        state.plan = None;
        if state.span == Span::Billing {
            state.span = Span::default();
        }
    }
    let question = state.question(plans);
    let answer = question.and_then(|question| view.records.usage(&question));
    // Inside the scrolled area, so that its bar does not cover the numbers at the right.
    let padding = Frame::new().inner_margin(Margin::same(space::LG as i8));
    let wide = ui.available_width() >= 760.0;
    if wide {
        Panel::right("period")
            .default_size(300.0)
            .size_range(260.0..=420.0)
            .frame(Frame::new().fill(view.palette.window))
            .show(ui, |ui| {
                let area = ScrollArea::vertical().id_salt("period").auto_shrink(false);
                area.show(ui, |ui| {
                    if let Some(Ok(periods)) = answer {
                        padding.show(ui, |ui| {
                            side(ui, view, state, periods, &mut actions, &mut open);
                        });
                    }
                });
            });
    }
    let frame = Frame::new().fill(view.palette.panel);
    egui::CentralPanel::no_frame().frame(frame).show(ui, |ui| {
        let area = ScrollArea::vertical().id_salt("usage").auto_shrink(false);
        area.show(ui, |ui| {
            padding.show(ui, |ui| {
                data_plans(ui, view, state, &mut open);
                ui.add_space(space::MD);
                rule(ui, view.palette);
                ui.add_space(space::MD);
                choose(ui, view, state);
                ui.add_space(space::MD);
                match answer {
                    Some(Ok(periods)) => {
                        usage(ui, view, state, periods);
                        if !wide {
                            ui.add_space(space::LG);
                            side(ui, view, state, periods, &mut actions, &mut open);
                        }
                    }
                    Some(Err(error)) => explain(
                        ui,
                        view.palette,
                        &Explanation {
                            icon: Icon::Warning,
                            title: "Saved usage is not available".to_owned(),
                            detail: Some(error.to_owned()),
                            recovery: None,
                        },
                    ),
                    None if state.span == Span::Dates && state.dates().is_none() => {}
                    None => {
                        ui.label(caption("Adding it up", view.palette));
                    }
                }
            })
        });
    });
    (actions, open)
}

fn data_plans(ui: &mut Ui, view: &View<'_>, state: &mut Reports, open: &mut Option<Page>) {
    let palette = view.palette;
    let statuses = view.usage.map_or(&[][..], |usage| usage.plans.as_slice());
    ui.horizontal(|ui| {
        heading(ui, palette, "Data plans");
        if !view.settings.usage.plans.is_empty() && link(ui, palette, "Change").clicked() {
            *open = Some(Page::Settings(Section::Plans));
        }
    });
    if view.settings.usage.plans.is_empty() {
        let note = "Tell SlothBar what your data plan includes, to see what is left and to be told before it runs out.";
        ui.add(egui::Label::new(RichText::new(note).color(palette.text_secondary)).wrap());
        ui.add_space(space::SM);
        if button(ui, palette, "Set up a data plan").clicked() {
            *open = Some(Page::Settings(Section::Plans));
        }
    } else if statuses.is_empty() {
        ui.label(caption("Adding it up", palette));
    }
    for status in statuses {
        ui.add_space(space::SM);
        let shown = state.plan.as_ref() == Some(&status.id) && state.span == Span::Billing;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&status.name).font(ui_medium(text::BODY)));
            let left = match status.days_left {
                1 => "last day".to_owned(),
                days => format!("{days} days left"),
            };
            let period = dates_name(&status.period, view);
            ui.label(caption(format!("{period}, {left}"), palette));
            if !shown {
                let show = link(ui, palette, "Show periods");
                let name = format!("Show the periods of {}", status.name);
                if show.accessible_name(name).clicked() {
                    state.plan = Some(status.id.clone());
                    state.span = Span::Billing;
                    state.forget_choice();
                }
            }
        });
        plan(ui, view, status);
    }
}

/// The limits of one plan, what is left and what to expect.
fn plan(ui: &mut Ui, view: &View<'_>, status: &PlanStatus) {
    let (palette, units) = (view.palette, view.settings.units);
    if status.tightest().is_none() {
        let used = units.bytes(status.used.total());
        ui.label(format!("{used} used. There is no limit."));
    }
    for limit in &status.limits {
        let (Some(allowed), Some(percent)) = (limit.limit, limit.percent()) else {
            continue;
        };
        meter(ui, view, limit, allowed, percent);
    }
    let Some(tightest) = status.tightest() else {
        return;
    };
    let line = outlook(view, status, tightest);
    ui.add(egui::Label::new(caption(line, palette)).wrap());
}

fn meter(ui: &mut Ui, view: &View<'_>, limit: &LimitStatus, allowed: u64, percent: f64) {
    let (palette, units) = (view.palette, view.settings.units);
    let (color, symbol) = if limit.reached(100) {
        (palette.critical, Some(Icon::Warning))
    } else if limit.reached(90) {
        (palette.warning, Some(Icon::Warning))
    } else {
        (palette.accent, None)
    };
    let figures = format!(
        "{} of {}, {}%",
        units.bytes(limit.used),
        units.bytes(allowed),
        // Rounding up would claim that a limit is reached before it is.
        percent.floor()
    );
    let name = match limit.direction {
        Direction::Download => "Download",
        Direction::Upload => "Upload",
        Direction::Combined => "Down and up",
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    response
        .widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, format!("{name}, {figures}")));
    let painter = ui.painter();
    label_at(
        painter,
        rect.left_top(),
        Align2::LEFT_TOP,
        name,
        ui_font(text::TABLE),
        palette.text_secondary,
        rect.width() / 2.0,
    );
    let number = label_at(
        painter,
        rect.right_top(),
        Align2::RIGHT_TOP,
        &figures,
        data_font(text::TABLE),
        palette.text,
        rect.width() * 0.7,
    );
    if let Some(symbol) = symbol {
        icon(
            painter,
            symbol,
            number.left_top() - vec2(18.0, 0.0),
            14.0,
            color,
        );
    }
    let bar = Rect::from_min_size(
        pos2(rect.left(), rect.top() + 18.0),
        vec2(rect.width(), 5.0),
    );
    painter.rect_filled(bar, 0.0, palette.grid);
    let filled = (percent / 100.0).clamp(0.0, 1.0) as f32 * bar.width();
    painter.rect_filled(
        Rect::from_min_size(bar.min, vec2(filled, bar.height())),
        0.0,
        color,
    );
}

/// What can still be used, and what to expect. It names what the forecast is based on, or why
/// there is none.
fn outlook(view: &View<'_>, status: &PlanStatus, limit: &LimitStatus) -> String {
    let units = view.settings.units;
    let advice = match limit.daily_allowance {
        Some(0) | None => "Nothing is left in this period.".to_owned(),
        Some(_) if status.days_left <= 1 => {
            let left = units.bytes(limit.remaining().unwrap_or(0));
            format!("{left} left for today.")
        }
        Some(allowance) => format!(
            "Up to {} a day keeps you within the limit.",
            units.bytes(allowance)
        ),
    };
    let forecast = match limit.forecast {
        Ok(forecast) => {
            let expected = format!(
                "At the average so far, {} a day, it will be {} at the end",
                units.bytes(forecast.average_per_day),
                units.bytes(forecast.projected)
            );
            match forecast.runs_out_at {
                Some(at) => format!("{expected}, and the limit is reached on {}.", day(at, view)),
                None => format!("{expected}."),
            }
        }
        Err(NoForecast::TooEarly) => "It is too early for a forecast.".to_owned(),
        Err(NoForecast::TooManyGaps) => {
            let known = status.coverage.known_share().unwrap_or(0.0) * 100.0;
            format!(
                "There is no forecast, because traffic is known for only {}% of the time.",
                known.floor()
            )
        }
    };
    format!("{advice} {forecast}")
}

/// Whose usage is shown, and how it is divided.
fn choose(ui: &mut Ui, view: &View<'_>, state: &mut Reports) {
    let palette = view.palette;
    let plans = &view.settings.usage.plans;
    let before = (state.plan.clone(), state.span);
    ui.horizontal_wrapped(|ui| {
        heading(ui, palette, "Used data");
        if !plans.is_empty() {
            let mut options = vec![(None, "All physical adapters".to_owned())];
            options.extend(
                plans
                    .iter()
                    .map(|plan| (Some(plan.id.clone()), plan.name.clone())),
            );
            choice(ui, palette, "Counted for", &options, &mut state.plan);
        }
    });
    if state.plan.is_none() && state.span == Span::Billing {
        state.span = Span::Months;
    }
    let mut spans = vec![
        (Span::Days, "Days"),
        (Span::Weeks, "Weeks"),
        (Span::Months, "Months"),
        (Span::Years, "Years"),
        (Span::Dates, "Own dates"),
    ];
    if state.plan.is_some() {
        spans.insert(0, (Span::Billing, "Plan periods"));
    }
    segmented(ui, palette, "Divide by", &spans, &mut state.span);
    if state.span == Span::Dates {
        dates(ui, view, state);
    }
    if before != (state.plan.clone(), state.span) {
        state.forget_choice();
    }
}

fn dates(ui: &mut Ui, view: &View<'_>, state: &mut Reports) {
    let palette = view.palette;
    if state.to.is_empty() && state.from.is_empty() {
        let today = date_of(view.now.unix_millis, view);
        state.to = today.to_string();
        state.from = today.first_of_month().to_string();
    }
    let before = state.dates();
    ui.horizontal_wrapped(|ui| {
        for (name, text) in [("From", &mut state.from), ("To", &mut state.to)] {
            ui.label(name);
            let edit = egui::TextEdit::singleline(text)
                .hint_text("2027-01-31")
                .desired_width(88.0);
            let edit = ui.add(edit);
            show_focus(ui, &edit, palette);
            let _ = edit.accessible_name(format!("{name}, as year, month and day"));
        }
    });
    if state.dates().is_none() {
        let note = "Write two dates as year-month-day, the earlier one first.";
        ui.label(caption(note, palette).color(palette.warning));
    }
    if before != state.dates() {
        state.forget_choice();
    }
}

/// Whether anything is known about the traffic in a period.
fn is_known(used: &RangeUsage) -> bool {
    used.usage.total() > 0 || used.coverage.known_share().is_some_and(|share| share > 0.0)
}

const COLUMNS: [Column; 5] = [
    column("Period", 0.0),
    column("Down", 84.0),
    column("Up", 84.0),
    column("Total", 84.0),
    column("Measured", 72.0),
];

/// The bars, and the same numbers as a table.
fn usage(ui: &mut Ui, view: &View<'_>, state: &mut Reports, periods: &Periods) {
    let (palette, units) = (view.palette, view.settings.units);
    let plans = view.usage.map_or(&[][..], |usage| usage.plans.as_slice());
    let limit = plans
        .iter()
        .filter(|plan| state.span == Span::Billing && state.plan.as_ref() == Some(&plan.id))
        .find_map(|plan| plan.limits[2].limit);
    let selected = chosen(state, periods).map(|(period, _)| period.first_day);
    if let Some(day) = chart(ui, view, &periods.parts, selected, limit) {
        state.chosen = Some(day);
    }
    legend(ui, view, periods);
    ui.add_space(space::SM);
    table::flush(ui, |ui| {
        table::header(ui, palette, &COLUMNS, None);
        ui.spacing_mut().item_spacing.y = 0.0;
        for (period, used) in periods.parts.iter().rev() {
            let mut cells = [
                period_name(period, view),
                String::new(),
                String::new(),
                String::new(),
                share_text(used),
            ];
            if is_known(used) {
                cells[1] = units.bytes(used.usage.received);
                cells[2] = units.bytes(used.usage.transmitted);
                cells[3] = units.bytes(used.usage.total());
            }
            let style = RowStyle {
                selected: selected == Some(period.first_day),
                strong: Some(3),
                clickable: true,
                quiet: !is_known(used),
            };
            let row = ui.push_id(period.first_day, |ui| {
                table::row(ui, palette, &COLUMNS, &cells, style)
            });
            if row.inner.clicked() {
                state.chosen = Some(period.first_day);
            }
        }
    });
}

/// The share of the time for which traffic is known. Time with the computer off counts, because
/// there was no traffic then.
fn share_text(used: &RangeUsage) -> String {
    let share = used.coverage.known_share();
    share.map_or_else(String::new, |share| match share * 100.0 {
        percent if percent > 0.0 && percent < 1.0 => "<1%".to_owned(),
        percent => format!("{percent:.0}%"),
    })
}

fn legend(ui: &mut Ui, view: &View<'_>, periods: &Periods) {
    let palette = view.palette;
    ui.horizontal(|ui| {
        let entry = |ui: &mut Ui, color: Color32, name: &str| {
            let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, color);
            ui.label(caption(name, palette));
            ui.add_space(space::MD);
        };
        entry(ui, palette.down, "Download");
        entry(ui, palette.up, "Upload");
        if periods.parts.iter().any(|(_, used)| !is_known(used)) {
            entry(ui, palette.grid, "Not measured");
        }
    });
}

/// One bar per period, with uploads on top of downloads. Returns the first day of a bar that was
/// clicked.
fn chart(
    ui: &mut Ui,
    view: &View<'_>,
    parts: &[UsedIn],
    selected: Option<Date>,
    limit: Option<u64>,
) -> Option<Date> {
    let (palette, units) = (view.palette, view.settings.units);
    let (area, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), CHART_HEIGHT), Sense::click());
    response.widget_info(|| {
        let name = "Graph of used data per period. The table below has the same numbers";
        WidgetInfo::labeled(egui::Role::Image, true, name)
    });
    let plot = Rect::from_min_max(
        area.min + vec2(0.0, space::LG),
        area.max - vec2(SCALE_WIDTH, space::XL),
    );
    if parts.is_empty() || !plot.is_positive() {
        return None;
    }
    let highest = parts.iter().map(|(_, used)| used.usage.total()).max();
    let highest = highest.unwrap_or(0).max(limit.unwrap_or(0));
    // The scale of disks counts bytes in round steps too.
    let ceiling = timeline::ceiling(Metric::Disk, highest as f64, units);
    let height = |bytes: u64| (bytes as f64 / ceiling).min(1.0) as f32 * plot.height();
    let slot = plot.width() / parts.len() as f32;
    let width = (slot - space::HAIR).clamp(1.0, BAR_MAX);
    let left = |index: usize| plot.left() + slot * index as f32;
    let under = response.hover_pos().and_then(|pointer| {
        let index = ((pointer.x - plot.left()) / slot).floor();
        (index >= 0.0).then_some(index as usize)
    });
    let painter = ui.painter();
    for (index, (period, used)) in parts.iter().enumerate() {
        let band = Rect::from_min_size(pos2(left(index), plot.top()), vec2(slot, plot.height()));
        if selected == Some(period.first_day) {
            painter.rect_filled(band, 0.0, palette.selected);
        } else if under == Some(index) {
            painter.rect_filled(band, 0.0, palette.hover);
        } else if !is_known(used) {
            painter.rect_filled(band.shrink2(vec2(1.0, 0.0)), 0.0, palette.grid);
        }
    }
    for step in [0.0, 0.5, 1.0_f32] {
        let y = plot.bottom() - step * plot.height();
        let ink = if step == 0.0 {
            palette.border
        } else {
            palette.grid
        };
        painter.hline(plot.x_range(), y, Stroke::new(stroke::HAIRLINE, ink));
        let label = if step == 0.0 {
            "0".to_owned()
        } else {
            slothbar_core::units::UnitFormat {
                precision: u8::from(step < 1.0),
                ..units
            }
            .bytes((ceiling * f64::from(step)) as u64)
        };
        painter.text(
            pos2(plot.right() + space::SM, y),
            Align2::LEFT_CENTER,
            label,
            data_font(text::AXIS),
            palette.text_tertiary,
        );
    }
    let mut taken = f32::NEG_INFINITY;
    for (index, (period, used)) in parts.iter().enumerate() {
        let center = left(index) + slot / 2.0;
        let bar = |bottom: f32, height: f32| {
            Rect::from_min_max(
                pos2(center - width / 2.0, bottom - height),
                pos2(center + width / 2.0, bottom),
            )
        };
        let down = height(used.usage.received);
        painter.rect_filled(bar(plot.bottom(), down), 0.0, palette.down);
        // A gap keeps the two apart without relying on their colors.
        let gap = if down > 0.0 { space::HAIR } else { 0.0 };
        let up = height(used.usage.transmitted) - gap;
        if up > 0.0 {
            painter.rect_filled(bar(plot.bottom() - down - gap, up), 0.0, palette.up);
        }
        let label = axis_label(period, index == 0);
        let galley = painter.layout_no_wrap(label, data_font(text::AXIS), palette.text_tertiary);
        let half = galley.size().x / 2.0;
        if center - half > taken + space::SM && center + half <= plot.right() + SCALE_WIDTH {
            let at = pos2(center - half, plot.bottom() + space::XS);
            painter.galley(at, galley, palette.text_tertiary);
            taken = center + half;
        }
    }
    if let Some(limit) = limit {
        let y = plot.bottom() - height(limit);
        let ink = Stroke::new(1.5, palette.text_secondary);
        let line = [pos2(plot.left(), y), pos2(plot.right(), y)];
        painter.extend(Shape::dashed_line(&line, ink, 6.0, 4.0));
        painter.text(
            pos2(plot.left(), y - space::HAIR),
            Align2::LEFT_BOTTOM,
            format!("Limit {}", units.bytes(limit)),
            data_font(text::CAPTION),
            palette.text_secondary,
        );
    }
    let (period, used) = parts.get(under?)?;
    let clicked = response.clicked();
    response.on_hover_ui_at_pointer(|ui| {
        ui.label(RichText::new(period_name(period, view)).font(ui_medium(text::BODY)));
        if is_known(used) {
            ui.label(format!("Download {}", units.bytes(used.usage.received)));
            ui.label(format!("Upload {}", units.bytes(used.usage.transmitted)));
            ui.label(format!("Together {}", units.bytes(used.usage.total())));
            ui.label(caption(format!("Measured {}", share_text(used)), palette));
        } else {
            ui.label("Not measured");
        }
    });
    clicked.then_some(period.first_day)
}

/// The period in the side panel: the chosen one, or else all of the user's dates or the latest.
fn chosen<'a>(state: &Reports, periods: &'a Periods) -> Option<&'a UsedIn> {
    let by_choice = state.chosen.and_then(|day| {
        let mut parts = periods.parts.iter();
        parts.find(|(period, _)| period.first_day == day)
    });
    by_choice
        .or(periods.whole.as_ref())
        .or_else(|| periods.parts.last())
}

/// Everything about one period.
fn side(
    ui: &mut Ui,
    view: &View<'_>,
    state: &mut Reports,
    periods: &Periods,
    actions: &mut Vec<Action>,
    open: &mut Option<Page>,
) {
    let (palette, units) = (view.palette, view.settings.units);
    let Some((period, used)) = chosen(state, periods) else {
        return;
    };
    state.shown = Some(period.range);
    heading(ui, palette, &period_name(period, view));
    if let Some((whole, _)) = &periods.whole
        && whole != period
        && link(ui, palette, "Show all of these dates").clicked()
    {
        state.forget_choice();
    }
    if is_known(used) {
        let total = units.bytes(used.usage.total());
        ui.label(RichText::new(total).font(data_strong(text::READING)));
        facts(ui, view, used);
    } else {
        ui.add_space(space::SM);
        explain(
            ui,
            palette,
            &Explanation {
                icon: Icon::History,
                title: "Not measured".to_owned(),
                detail: Some(
                    "SlothBar was not running then, so nothing is known about this time."
                        .to_owned(),
                ),
                recovery: None,
            },
        );
    }
    group(ui, view, "Compared with");
    compare(ui, view, state, periods, (period, used));
    group(ui, view, "Internet connection");
    connection(ui, view, period.range, open);
    group(ui, view, "Save as a file");
    let plan = state.plan(&view.settings.usage.plans);
    ui.horizontal(|ui| {
        for (format, name) in [
            (ReportFormat::Pdf, "PDF"),
            (ReportFormat::Csv, "CSV"),
            (ReportFormat::Json, "JSON"),
        ] {
            let save = button(ui, palette, name).accessible_name(format!("Save as {name}"));
            if save.clicked() {
                actions.push(Action::ExportReport {
                    title: plan.map_or_else(|| "Data usage".to_owned(), |plan| plan.name.clone()),
                    scope: plan.map_or(PlanScope::Automatic, |plan| plan.scope.clone()),
                    period: *period,
                    format,
                });
            }
        }
    });
    ui.add(
        egui::Label::new(caption(
            "With every adapter and day in this period.",
            palette,
        ))
        .wrap(),
    );
}

fn group(ui: &mut Ui, view: &View<'_>, title: &str) {
    ui.add_space(space::MD);
    rule(ui, view.palette);
    ui.add_space(space::SM);
    ui.label(RichText::new(title).font(ui_medium(text::BODY)));
}

/// A name and its value at both ends of a line.
fn fact(ui: &mut Ui, view: &View<'_>, name: &str, value: &str) {
    let palette = view.palette;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    response
        .widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, format!("{name}, {value}")));
    let number = label_at(
        ui.painter(),
        rect.right_center(),
        Align2::RIGHT_CENTER,
        value,
        data_font(text::TABLE),
        palette.text,
        rect.width(),
    );
    label_at(
        ui.painter(),
        rect.left_center(),
        Align2::LEFT_CENTER,
        name,
        ui_font(text::TABLE),
        palette.text_secondary,
        number.left() - rect.left() - space::SM,
    );
}

fn facts(ui: &mut Ui, view: &View<'_>, used: &RangeUsage) {
    let units = view.settings.units;
    let usage = &used.usage;
    ui.spacing_mut().item_spacing.y = space::HAIR;
    fact(ui, view, "Download", &units.bytes(usage.received));
    fact(ui, view, "Upload", &units.bytes(usage.transmitted));
    if let Some(average) = used.per_day(Direction::Combined)
        && used.coverage.elapsed.as_secs() > 86_400
    {
        fact(ui, view, "Average per day", &units.bytes(average));
    }
    for (name, rate) in [
        ("Average download speed", usage.average(Direction::Download)),
        ("Average upload speed", usage.average(Direction::Upload)),
        ("Fastest download", usage.peak_received),
        ("Fastest upload", usage.peak_transmitted),
    ] {
        if let Some(rate) = rate {
            fact(ui, view, name, &units.rate(rate));
        }
    }
    let coverage = &used.coverage;
    for (name, time) in [
        ("Measured for", coverage.measured),
        ("Computer off or asleep", coverage.off),
        ("Not measured", coverage.missing()),
    ] {
        // Restarts leave a few seconds that nobody needs to know about.
        if time.as_secs() >= 60 {
            fact(ui, view, name, &value::duration(time.as_secs()));
        }
    }
    if usage.uncertain > 0 {
        let note = format!(
            "Old history has less detail, so up to {} may belong to the time before or after.",
            units.bytes(usage.uncertain)
        );
        ui.add(egui::Label::new(caption(note, view.palette)).wrap());
    }
}

const COMPARED: [Column; 4] = [
    column("Per day", 60.0),
    column("This", 60.0),
    column("Other", 60.0),
    column("Change", 54.0),
];

fn compare(
    ui: &mut Ui,
    view: &View<'_>,
    state: &mut Reports,
    periods: &Periods,
    (period, used): (&Period, &RangeUsage),
) {
    let (palette, units) = (view.palette, view.settings.units);
    let others: Vec<&UsedIn> = periods
        .parts
        .iter()
        .rev()
        .filter(|(other, _)| other != period)
        .collect();
    let earlier = others
        .iter()
        .find(|(other, _)| other.first_day < period.first_day);
    let Some(usual) = earlier.or_else(|| others.first()) else {
        ui.label(caption("There is no other period to compare with", palette));
        return;
    };
    let options: Vec<(Date, String)> = others
        .iter()
        .map(|(other, _)| (other.first_day, period_name(other, view)))
        .collect();
    let known = |day: &Date| options.iter().any(|(option, _)| option == day);
    let mut against = state.against.filter(known).unwrap_or(usual.0.first_day);
    if choice(ui, palette, "Compared with", &options, &mut against) {
        state.against = Some(against);
    }
    let Some((_, other)) = others.iter().find(|(other, _)| other.first_day == against) else {
        return;
    };
    let comparison = Comparison {
        before: *other,
        after: *used,
    };
    table::flush(ui, |ui| {
        table::header(ui, palette, &COMPARED, None);
        for (name, direction) in [
            ("Down", Direction::Download),
            ("Up", Direction::Upload),
            ("Both", Direction::Combined),
        ] {
            let average = |used: &RangeUsage| {
                let bytes = used.per_day(direction).filter(|_| is_known(used));
                bytes.map_or_else(String::new, |bytes| units.bytes(bytes))
            };
            let change = comparison.change(direction);
            let cells = [
                name.to_owned(),
                average(used),
                average(other),
                change.map_or_else(String::new, change_text),
            ];
            table::row(ui, palette, &COMPARED, &cells, RowStyle::default());
        }
    });
    let note = "Averages over the time that is known, so that periods of any length compare.";
    ui.add(egui::Label::new(caption(note, palette)).wrap());
}

fn change_text(change: f64) -> String {
    let percent = (change * 100.0).round();
    if percent > 999.0 {
        ">999%".to_owned()
    } else if percent == 0.0 {
        "0%".to_owned()
    } else {
        // A real minus sign is as wide as the plus sign.
        format!("{percent:+}%").replace('-', "\u{2212}")
    }
}

fn connection(ui: &mut Ui, view: &View<'_>, range: TimeRange, open: &mut Option<Page>) {
    let palette = view.palette;
    let history = match view.records.connection(range) {
        None => {
            ui.label(caption("Looking it up", palette));
            return;
        }
        Some(Err(error)) => {
            ui.add(egui::Label::new(caption(error, palette)).wrap());
            return;
        }
        Some(Ok(history)) => history,
    };
    let Some(uptime) = history.uptime_percent() else {
        ui.label(caption("It was not checked in this period", palette));
        if !view.settings.quality.enabled && button(ui, palette, "Set up checks").clicked() {
            *open = Some(Page::Settings(Section::Network));
        }
        return;
    };
    // Rounding up would hide a short outage.
    let uptime = format!("{:.2}%", (uptime * 100.0).floor() / 100.0);
    fact(ui, view, "Available", &uptime);
    let checked = value::duration(history.checked.as_secs());
    fact(ui, view, "Checked for", &checked);
    fact(ui, view, "Outages", &history.outages.len().to_string());
    for outage in history.outages.iter().rev().take(OUTAGES) {
        let zone = &view.host.time_zone;
        let millis = outage.until.saturating_sub(outage.started_at);
        let length = value::duration(u64::try_from(millis / 1000).unwrap_or(0));
        let length = match outage.end {
            OutageEnd::Recovered => length,
            OutageEnd::Ongoing => format!("{length} so far"),
            OutageEnd::Unknown => format!("{length} or more"),
        };
        let line = format!(
            "{} at {}, {length}: {}",
            day(outage.started_at, view),
            value::time_of_day(outage.started_at, zone, false),
            state_text(outage.cause)
        );
        ui.add(egui::Label::new(caption(line, palette)).wrap());
    }
}

fn date_of(unix_millis: i64, view: &View<'_>) -> Date {
    let instant = jiff::Timestamp::from_millisecond(unix_millis).unwrap_or_default();
    instant
        .to_zoned_datetime(view.host.time_zone.clone())
        .date()
}

/// The local day of a moment, such as `14 January`.
fn day(unix_millis: i64, view: &View<'_>) -> String {
    let date = date_of(unix_millis, view);
    date.strftime("%-d %B").to_string()
}

/// A period in words, and whether it is still going on.
fn period_name(period: &Period, view: &View<'_>) -> String {
    let name = dates_name(period, view);
    if period.range.contains(view.now.unix_millis) {
        format!("{name}, so far")
    } else {
        name
    }
}

/// The dates of a period, such as `Saturday 26 December`, `December` or `19 Dec to 18 Jan`. The year
/// is left out if it is the current one.
fn dates_name(period: &Period, view: &View<'_>) -> String {
    let (first, last) = (period.first_day, period.last_day());
    let this_year = date_of(view.now.unix_millis, view).year();
    let year = |date: Date| {
        if date.year() == this_year {
            String::new()
        } else {
            format!(" {}", date.year())
        }
    };
    let whole_months = first.day() == 1 && period.end_day.day() == 1;
    if first == last {
        format!("{}{}", first.strftime("%A %-d %B"), year(first))
    } else if whole_months && first.year() == last.year() && first.month() == last.month() {
        format!("{}{}", first.strftime("%B"), year(first))
    } else if whole_months
        && first.month() == 1
        && last.month() == 12
        && first.year() == last.year()
    {
        first.year().to_string()
    } else {
        let start = if first.year() == last.year() {
            String::new()
        } else {
            year(first)
        };
        let (from, to) = (first.strftime("%-d %b"), last.strftime("%-d %b"));
        format!("{from}{start} to {to}{}", year(last))
    }
}

/// A short name below a bar.
fn axis_label(period: &Period, first_bar: bool) -> String {
    let (first, last) = (period.first_day, period.last_day());
    let format = if first == last {
        if first_bar || first.day() == 1 {
            "%-d %b"
        } else {
            "%-d"
        }
    } else if first.day() == 1 && period.end_day.day() == 1 {
        if first.month() == 1 && last.month() == 12 {
            "%Y"
        } else if first.month() == 1 || first_bar {
            "%b %Y"
        } else {
            "%b"
        }
    } else {
        "%-d %b"
    };
    first.strftime(format).to_string()
}
