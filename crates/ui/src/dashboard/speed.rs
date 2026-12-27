//! Speed tests on the network page: the running one, the results so far, and the internet plan.

use egui::{Align2, Color32, Rect, RichText, Sense, Shape, Stroke, Ui, WidgetInfo, pos2, vec2};
use slothbar_core::layout::Metric;
use slothbar_core::speed::{SpeedTestPhase, SpeedTestResult, SpeedTestStatus, SpeedTestTrigger};
use slothbar_core::units::UnitFormat;
use slothbar_core::{Reading, UnavailableKind};
use slothbar_theme::tokens::{space, stroke, text};
use slothbar_theme::{data_font, data_strong, ui_medium};

use super::network::HIDDEN;
use crate::controls::{button, caption, explain, explanation, primary_button};
use crate::records::SPEED_TEST_DAYS;
use crate::table::{self, Column, RowStyle, column};
use crate::window::{Page, Section};
use crate::{Action, View, timeline, value};

const RESULTS: [Column; 6] = [
    column("Speed test", 116.0),
    column("Down", 88.0),
    column("Up", 88.0),
    column("Round trip", 78.0),
    column("Data used", 78.0),
    column("Server", 130.0),
];
/// How many results are listed before the user asks for the rest.
const FIRST: usize = 5;
/// How far back from the latest result the comparison with the internet plan looks.
const COMPARED_DAYS: i64 = 30;
/// One line of the graph: its name, its color and the reading that it shows.
type Line = (&'static str, Color32, fn(&SpeedTestResult) -> &Reading<f64>);

const CHART_HEIGHT: f32 = 96.0;
const SCALE_WIDTH: f32 = 60.0;

/// Draws the section. Returns another page to open.
pub fn show(
    ui: &mut Ui,
    view: &View<'_>,
    all: &mut bool,
    actions: &mut Vec<Action>,
) -> Option<Page> {
    let palette = view.palette;
    let status = view.speed_test;
    let mut open = None;
    if view.settings.speed_test.server.is_none() {
        let note = "A speed test shows how fast your internet connection is. It contacts a server that you choose first.";
        ui.add(egui::Label::new(caption(note, palette)).wrap());
        if button(ui, palette, "Set up speed tests").clicked() {
            open = Some(Page::Settings(Section::Network));
        }
    } else {
        control(ui, view, status, actions);
    }
    let results = results(view, status);
    if let Some(latest) = results.last() {
        plan(ui, view, &results, latest, &mut open);
        if results.len() > 1 {
            chart(ui, view, &results);
        }
        list(ui, view, &results, all);
    }
    open
}

/// Saved results with the latest one, which may not have been read back yet, oldest first.
fn results<'a>(view: &View<'a>, status: &'a SpeedTestStatus) -> Vec<&'a SpeedTestResult> {
    let saved = view.records.speed_tests();
    let mut results: Vec<_> = saved.iter().collect();
    if let Some(latest) = &status.latest
        && results
            .last()
            .is_none_or(|last| last.finished_at < latest.finished_at)
    {
        results.push(latest);
    }
    results
}

fn bits(bits_per_second: f64, units: UnitFormat) -> String {
    units.rate(bits_per_second / 8.0)
}

fn control(ui: &mut Ui, view: &View<'_>, status: &SpeedTestStatus, actions: &mut Vec<Action>) {
    let (palette, units) = (view.palette, view.settings.units);
    if let Some(running) = &status.running {
        ui.horizontal_wrapped(|ui| {
            if button(ui, palette, "Stop the test").clicked() {
                actions.push(Action::StopSpeedTest);
            }
            let step = match running.phase {
                SpeedTestPhase::Connecting => "Connecting",
                SpeedTestPhase::Download => "Download",
                SpeedTestPhase::Upload => "Upload",
            };
            ui.label(step);
            if let Some(speed) = running.bits_per_second {
                ui.label(RichText::new(bits(speed, units)).font(data_strong(text::READING)));
            }
            let used = units.bytes(running.received.saturating_add(running.transmitted));
            ui.label(caption(format!("{used} used so far"), palette));
        });
        return;
    }
    ui.horizontal_wrapped(|ui| {
        if primary_button(ui, palette, "Test the speed now").clicked() {
            actions.push(Action::StartSpeedTest);
        }
        let limit = u64::from(view.settings.speed_test.limit_megabytes) * 1_000_000;
        let mut note = format!("Takes about 20 seconds and up to {}.", units.bytes(limit));
        if let Some(next) = status.next_scheduled {
            let time = value::time_of_day(next, &view.host.time_zone, false);
            note.push_str(&format!(" The next automatic test is at about {time}."));
        }
        ui.label(caption(note, palette));
    });
    if let Some(problem) = &status.problem
        && problem.kind != UnavailableKind::Pending
    {
        ui.add_space(space::SM);
        explain(ui, palette, &explanation("The speed test", problem));
    }
}

/// How the usual speed compares with what the user pays for.
fn plan(
    ui: &mut Ui,
    view: &View<'_>,
    results: &[&SpeedTestResult],
    latest: &SpeedTestResult,
    open: &mut Option<Page>,
) {
    let (palette, units) = (view.palette, view.settings.units);
    let promised = view.settings.internet_plan;
    ui.add_space(space::SM);
    if promised.download.is_none() && promised.upload.is_none() {
        ui.horizontal_wrapped(|ui| {
            ui.label(caption(
                "Enter the speed that you pay for to compare it with the results.",
                palette,
            ));
            if button(ui, palette, "Enter my speed").clicked() {
                *open = Some(Page::Settings(Section::Network));
            }
        });
        return;
    }
    // Servers differ, so results of another one say nothing about this one. Old results may be
    // from another provider.
    let since = latest.finished_at - COMPARED_DAYS * 86_400_000;
    let same = results
        .iter()
        .filter(|result| result.server == latest.server && result.finished_at >= since);
    let compared = promised.compare(same.copied());
    let part = |name: &str, percent: Option<f64>, promised: Option<u64>| {
        let speed = bits(promised? as f64, units);
        Some(format!("{name} {:.0}% of {speed}", percent?))
    };
    let parts: Vec<String> = [
        part("download", compared.download_percent, promised.download),
        part("upload", compared.upload_percent, promised.upload),
    ]
    .into_iter()
    .flatten()
    .collect();
    let line = if parts.is_empty() {
        "There is no complete result to compare with your internet plan yet.".to_owned()
    } else {
        let tests = match compared.tests {
            1 => "one test".to_owned(),
            count => format!("the middle of {count} tests"),
        };
        format!(
            "Compared with your internet plan: {}, from {tests}.",
            parts.join(", ")
        )
    };
    ui.add(egui::Label::new(line).wrap());
}

fn when(result: &SpeedTestResult, view: &View<'_>) -> String {
    let zone = &view.host.time_zone;
    let at = jiff::Timestamp::from_millisecond(result.finished_at).unwrap_or_default();
    let at = at.to_zoned_datetime(zone.clone());
    at.strftime("%-d %b %H:%M").to_string()
}

fn list(ui: &mut Ui, view: &View<'_>, results: &[&SpeedTestResult], all: &mut bool) {
    let (palette, units) = (view.palette, view.settings.units);
    let shown = if *all { results.len() } else { FIRST };
    ui.add_space(space::SM);
    table::flush(ui, |ui| {
        table::header(ui, palette, &RESULTS, None);
        ui.spacing_mut().item_spacing.y = 0.0;
        for result in results.iter().rev().take(shown) {
            let speed = |reading: &Reading<f64>| {
                let speed = reading.value().map(|speed| bits(*speed, units));
                // The limit ended the test, so the real speed may be higher.
                let about = if result.limited { "about " } else { "" };
                speed.map_or_else(String::new, |speed| format!("{about}{speed}"))
            };
            let latency = result.latency_millis.value();
            let cells = [
                when(result, view),
                speed(&result.download),
                speed(&result.upload),
                latency.map_or_else(String::new, |millis| {
                    let digits = usize::from(*millis < 10.0);
                    format!("{millis:.digits$} ms")
                }),
                units.bytes(result.received.saturating_add(result.transmitted)),
                if view.settings.privacy_mode {
                    HIDDEN.to_owned()
                } else {
                    result.server.clone()
                },
            ];
            let mut notes = Vec::new();
            if result.trigger == SpeedTestTrigger::Scheduled {
                notes.push("An automatic test.");
            }
            if result.limited {
                notes.push("The data limit ended it early, so its speed is only a rough estimate.");
            }
            let row = table::row(ui, palette, &RESULTS, &cells, RowStyle::default());
            if !notes.is_empty() {
                row.on_hover_text(notes.join(" "));
            }
        }
    });
    if results.len() > FIRST {
        ui.add_space(space::SM);
        let label = if *all {
            "Show fewer".to_owned()
        } else {
            format!(
                "Show all {} of the last {SPEED_TEST_DAYS} days",
                results.len()
            )
        };
        if button(ui, palette, &label).clicked() {
            *all = !*all;
        }
    }
}

/// Every result as a dot at its time, with the promised download speed as a dashed line.
fn chart(ui: &mut Ui, view: &View<'_>, results: &[&SpeedTestResult]) {
    let (palette, units) = (view.palette, view.settings.units);
    let (Some(first), Some(last)) = (results.first(), results.last()) else {
        return;
    };
    ui.add_space(space::SM);
    let (area, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), CHART_HEIGHT), Sense::hover());
    response.widget_info(|| {
        let name = "Graph of the speed test results. The table below has the same numbers";
        WidgetInfo::labeled(egui::Role::Image, true, name)
    });
    let plot = Rect::from_min_max(
        area.min + vec2(space::SM, space::LG),
        area.max - vec2(SCALE_WIDTH, space::SM),
    );
    if !plot.is_positive() {
        return;
    }
    let promised = view
        .settings
        .internet_plan
        .download
        .map(|speed| speed as f64 / 8.0);
    let series: [Line; 2] = [
        ("Download", palette.down, |result| &result.download),
        ("Upload", palette.up, |result| &result.upload),
    ];
    let highest = results
        .iter()
        .flat_map(|result| series.iter().filter_map(|(_, _, of)| of(result).value()))
        .fold(0.0_f64, |highest, speed| highest.max(speed / 8.0))
        .max(promised.unwrap_or(0.0));
    let ceiling = timeline::ceiling(Metric::Download, highest, units);
    let length = (last.finished_at - first.finished_at).max(1) as f64;
    let x = |result: &SpeedTestResult| {
        let position = (result.finished_at - first.finished_at) as f64 / length;
        plot.left() + position as f32 * plot.width()
    };
    let y = |bytes: f64| plot.bottom() - (bytes / ceiling).clamp(0.0, 1.0) as f32 * plot.height();
    let painter = ui.painter();
    for (step, ink) in [(0.0, palette.border), (1.0, palette.grid)] {
        let at = y(ceiling * step);
        painter.hline(plot.x_range(), at, Stroke::new(stroke::HAIRLINE, ink));
        painter.text(
            pos2(plot.right() + space::SM, at),
            Align2::LEFT_CENTER,
            if step == 0.0 {
                "0".to_owned()
            } else {
                units.rate(ceiling)
            },
            data_font(text::AXIS),
            palette.text_tertiary,
        );
    }
    if let Some(promised) = promised {
        let line = [
            pos2(plot.left(), y(promised)),
            pos2(plot.right(), y(promised)),
        ];
        let ink = Stroke::new(1.5, palette.text_secondary);
        painter.extend(Shape::dashed_line(&line, ink, 6.0, 4.0));
        painter.text(
            line[0] - vec2(0.0, space::HAIR),
            Align2::LEFT_BOTTOM,
            format!("Your plan {}", units.rate(promised)),
            data_font(text::CAPTION),
            palette.text_secondary,
        );
    }
    for (_, color, of) in &series {
        let points: Vec<_> = results
            .iter()
            .filter_map(|result| Some(pos2(x(result), y(of(result).value()? / 8.0))))
            .collect();
        painter.line(points.clone(), Stroke::new(stroke::LINE, *color));
        for point in points {
            painter.circle(point, 4.0, *color, Stroke::new(2.0, palette.panel));
        }
    }
    ui.horizontal(|ui| {
        for (name, color, _) in &series {
            let (rect, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().rect_filled(rect, 0.0, *color);
            ui.label(caption(*name, palette));
            ui.add_space(space::MD);
        }
    });
    let Some(pointer) = response.hover_pos() else {
        return;
    };
    let distance = |result: &&&SpeedTestResult| (x(result) - pointer.x).abs();
    let nearest = results
        .iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)));
    if let Some(result) = nearest {
        response.on_hover_ui_at_pointer(|ui| {
            ui.label(RichText::new(when(result, view)).font(ui_medium(text::BODY)));
            for (name, _, of) in &series {
                let speed = of(result).value();
                let speed =
                    speed.map_or_else(|| "not measured".to_owned(), |speed| bits(*speed, units));
                ui.label(format!("{name} {speed}"));
            }
        });
    }
}
