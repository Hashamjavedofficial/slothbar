//! The layout that the metric overlays share.

use std::time::Duration;

use egui::{Align2, Color32, Rect, Sense, pos2, vec2};
use slothbar_core::applications::Application;
use slothbar_core::disk::DiskStatus;
use slothbar_core::layout::Metric as LayoutMetric;
use slothbar_core::overlay::{AppColumn, HistoryRange, OverlayKind};
use slothbar_core::sample::{CoreKind, ProcessKey};
use slothbar_core::units::{RateUnit, UnitFormat};
use slothbar_core::{Reading, Topic};
use slothbar_theme::tokens::{icon as icon_size, space, stroke, text};
use slothbar_theme::{
    Icon, Metric, Palette, data_font, data_strong, hang_line, icon, ui_font, ui_medium,
};

use super::content::{Content, Detail, DisksHealth, Headline, columns, explain, rate_headlines};
use super::ending::{self, EndQuestion};
use super::graph::{Graph, Line, Series, graph, range_buttons, resample, round_up};
use super::paint::{Canvas, Level, Notice, age_text, duration_text, memory_text};
use super::table::{TableView, Totals, table};
use super::window::{TITLE_HEIGHT, Window};
use super::{Action, AppSpeeds, Inputs, Shared, content, past};
use crate::value::disk_rate;

const FOOTER_HEIGHT: f32 = 26.0;
const GRAPH_HEIGHT: f32 = 76.0;
/// An idle disk keeps a scale of 1 MB per second, so that small writes look small.
const LEAST_DISK_SCALE: f32 = 1_000_000.0;
/// Below these heights the table would have no room, so other parts make way for it.
const MIN_HEIGHT_FOR_GRAPH: f32 = 430.0;
const MIN_HEIGHT_FOR_DETAIL: f32 = 500.0;

pub(crate) fn show(window: &mut Window, canvas: &mut Canvas<'_>, shared: &mut Shared<'_>) {
    let inputs = shared.inputs;
    let content = match window.kind {
        OverlayKind::Cpu => content::cpu(inputs.snapshot, inputs.now, inputs.settings),
        OverlayKind::Gpu => content::gpu(
            inputs.snapshot,
            inputs.now,
            inputs.settings,
            shared.preferences.gpu.as_ref(),
            window.gpu.as_ref(),
        ),
        OverlayKind::Memory => content::memory(inputs.snapshot, inputs.now, inputs.settings),
        OverlayKind::Disk => {
            content::disk(inputs.snapshot, inputs.now, inputs.settings, inputs.usage)
        }
        OverlayKind::Network | OverlayKind::Inspector => {
            content::network(inputs.snapshot, inputs.now, inputs.settings, inputs.usage)
        }
    };
    title(window, canvas, &content, shared);
    let colors = colors(window.kind);
    bar(canvas, &colors, content.headlines.is_empty());

    if content.headlines.is_empty() && content.measured_at.is_none() {
        // There has never been a reading, so say why and show nothing else.
        canvas.y += space::LG;
        no_reading(canvas);
        if let Some(notice) = &content.notice {
            canvas.notice_block(notice);
        }
        return;
    }

    let graphs = graphs(window, inputs);
    let past_at = window.cursor;
    let headlines = match past_at {
        Some(at) => past_headlines(window.kind, &graphs, at, inputs),
        None => content.headlines.clone(),
    };
    reading(window, canvas, &content, &headlines, past_at.is_none());
    match (past_at, &content.notice) {
        (Some(at), _) => {
            back_to_now(window, canvas, at, &content, inputs);
        }
        (None, Some(notice)) => {
            canvas.notice_line(notice);
        }
        (None, None) => {}
    }

    let height = canvas.rect.height();
    if height >= MIN_HEIGHT_FOR_GRAPH {
        history(window, canvas, &colors, &graphs, inputs);
    }
    if height >= MIN_HEIGHT_FOR_DETAIL && past_at.is_none() {
        detail(canvas, &content.detail, shared);
    }
    let foot = canvas.rect.bottom() - FOOTER_HEIGHT;
    let list_end = ending::show(window, canvas, foot, shared);
    let footer = applications(window, canvas, list_end, &content, shared);
    draw_footer(canvas, foot, &footer, &content, inputs);
}

fn colors(kind: OverlayKind) -> Vec<Metric> {
    match kind {
        OverlayKind::Cpu => vec![Metric::Cpu],
        OverlayKind::Gpu => vec![Metric::Gpu],
        OverlayKind::Memory => vec![Metric::Ram],
        OverlayKind::Disk => vec![Metric::Disk],
        OverlayKind::Network | OverlayKind::Inspector => vec![Metric::Download, Metric::Upload],
    }
}

fn title(window: &mut Window, canvas: &mut Canvas<'_>, content: &Content, shared: &mut Shared<'_>) {
    let p = canvas.p;
    let center = canvas.rect.top() + TITLE_HEIGHT / 2.0;
    window.drag_area(canvas, TITLE_HEIGHT, shared.inputs.now);
    let dashboard = (Icon::OpenDashboard, "Open dashboard");
    let more = (Icon::More, "More actions");
    let extra: &[_] = if window.kind == OverlayKind::Network {
        &[dashboard, more]
    } else {
        &[dashboard]
    };
    let (buttons_left, clicked, responses) = window.title_buttons(canvas, shared.actions, extra);
    if clicked == Some(0) {
        shared.actions.push(Action::OpenDashboard(window.kind));
    }
    if let Some(more) = responses.get(1) {
        network_menu(more, shared);
    }

    let color = colors(window.kind)[0].color(p);
    icon(
        canvas.ui.painter(),
        content.icon,
        pos2(canvas.left(), center - icon_size::REGULAR / 2.0),
        icon_size::REGULAR,
        color,
    );
    let name = canvas.text(
        pos2(canvas.left() + 23.0, center),
        Align2::LEFT_CENTER,
        content.title,
        ui_medium(text::BODY),
        p.text,
    );
    let left = name.right() + 7.0;
    let several_gpus = window.kind == OverlayKind::Gpu && inputs_gpu_count(shared.inputs) > 1;
    let chevron = if several_gpus { 14.0 } else { 0.0 };
    let subtitle = canvas.clipped(
        pos2(left, center),
        buttons_left - left - chevron - space::XS,
        &content.subtitle,
        ui_font(text::CAPTION),
        p.text_secondary,
    );
    if several_gpus {
        let area = Rect::from_min_max(
            pos2(left - space::XS, center - 12.0),
            pos2(subtitle.right() + chevron + space::XS, center + 12.0),
        );
        let button = canvas.button_base(area, "Choose graphics processor", None);
        icon(
            canvas.ui.painter(),
            Icon::ChevronDown,
            pos2(subtitle.right() + 3.0, center - 5.0),
            10.0,
            p.text_secondary,
        );
        gpu_menu(&button, window, shared);
    }
    let spoken = format!("{}, {}", content.title, content.subtitle);
    canvas.describe(name.union(subtitle), "title", &spoken);
    canvas.y = canvas.rect.top() + TITLE_HEIGHT;
}

fn inputs_gpu_count(inputs: &Inputs<'_>) -> usize {
    inputs
        .snapshot
        .gpu
        .last_good
        .as_ref()
        .map_or(0, |(_, gpu)| gpu.devices.len())
}

fn gpu_menu(button: &egui::Response, window: &mut Window, shared: &mut Shared<'_>) {
    let Some((_, sample)) = &shared.inputs.snapshot.gpu.last_good else {
        return;
    };
    egui::Popup::menu(button).show(|ui| {
        let automatic = shared.preferences.gpu.is_none();
        if ui
            .selectable_label(automatic, "Automatic (busiest when opened)")
            .clicked()
        {
            shared.preferences.gpu = None;
            window.gpu = None;
        }
        for device in &sample.devices {
            let on = shared.preferences.gpu.as_ref() == Some(&device.id);
            if ui.selectable_label(on, &device.name).clicked() {
                shared.preferences.gpu = Some(device.id.clone());
                window.gpu = Some(device.id.clone());
            }
        }
    });
}

fn network_menu(button: &egui::Response, shared: &mut Shared<'_>) {
    let inputs = shared.inputs;
    let test = &inputs.settings.speed_test;
    let (speed_test, action) = if inputs.speed_test.running.is_some() {
        ("Stop speed test".to_owned(), Action::StopSpeedTest)
    } else if test.server.is_some() {
        let most = inputs
            .settings
            .units
            .bytes(u64::from(test.limit_megabytes) * 1_000_000)
            .replace(".0 ", " ");
        (
            format!("Speed test, uses up to {most}"),
            Action::StartSpeedTest,
        )
    } else {
        ("Set up speed test".to_owned(), Action::SetUpSpeedTest)
    };
    egui::Popup::menu(button).show(|ui| {
        for (label, action) in [
            ("Usage history", Action::OpenUsageHistory),
            ("Choose adapter", Action::ChooseAdapter),
            ("Active connections", Action::OpenConnections),
            ("Data limit", Action::OpenQuota),
            (speed_test.as_str(), action),
        ] {
            if ui.button(label).clicked() {
                shared.actions.push(action);
            }
        }
        if inputs.app_speeds == AppSpeeds::Measured
            && ui.button("Stop measuring applications").clicked()
        {
            shared.actions.push(Action::HideAppSpeeds);
        }
    });
}

/// Offers to measure applications. It says what the system is about to ask, and why, before it
/// asks. `reason` says why they are not measured.
fn offer_app_speeds(canvas: &mut Canvas<'_>, reason: &Notice, shared: &mut Shared<'_>) {
    let (title, explanation) = if shared.inputs.app_speeds == AppSpeeds::Stopped {
        let parts = [&reason.detail, &reason.recovery];
        let text: Vec<_> = parts
            .into_iter()
            .flatten()
            .map(|part| format!("{part}."))
            .collect();
        ("Use per application stopped", text.join(" "))
    } else {
        let text = "Windows asks for administrator rights for a small helper that counts bytes \
                    until you quit SlothBar.";
        ("Use per application is off", text.to_owned())
    };
    let show = canvas.offer(reason.level, title, "Show speeds", &explanation);
    if show.clicked() {
        shared.actions.push(Action::ShowAppSpeeds);
    }
}

/// The bar that everything hangs from. It is gray without a reading.
fn bar(canvas: &mut Canvas<'_>, metrics: &[Metric], missing: bool) {
    let width = canvas.rect.width() / metrics.len() as f32;
    for (index, metric) in metrics.iter().enumerate() {
        let color = if missing {
            canvas.p.border_strong
        } else {
            metric.color(canvas.p)
        };
        let left = canvas.rect.left() + width * index as f32;
        hang_line(canvas.ui.painter(), pos2(left, canvas.y), width, color);
    }
    canvas.y += stroke::BAR;
}

fn no_reading(canvas: &mut Canvas<'_>) {
    canvas.text(
        pos2(canvas.left(), canvas.y),
        Align2::LEFT_TOP,
        "No reading",
        ui_font(text::TITLE),
        canvas.p.text_secondary,
    );
    canvas.y += 28.0;
}

/// The main figures at the left and the facts at the right.
fn reading(
    window: &mut Window,
    canvas: &mut Canvas<'_>,
    content: &Content,
    headlines: &[Headline],
    live: bool,
) {
    let p = canvas.p;
    let top = canvas.y;
    let mut x = canvas.left();
    if headlines.is_empty() {
        let rect = canvas.text(
            pos2(x, top + 14.0),
            Align2::LEFT_TOP,
            "No reading",
            ui_font(text::TITLE),
            p.text_secondary,
        );
        x = rect.right();
    }
    for headline in headlines {
        let spoken = format!(
            "{} {} {}",
            headline.label.unwrap_or(content.title),
            headline.value,
            headline.unit
        );
        if let Some(label) = headline.label {
            icon(
                canvas.ui.painter(),
                headline.metric.icon(),
                pos2(x, top + 9.0),
                icon_size::SMALL,
                headline.metric.color(p),
            );
            canvas.text(
                pos2(x + 16.0, top + 8.0),
                Align2::LEFT_TOP,
                label,
                data_font(text::TABLE),
                p.text_secondary,
            );
            let value = canvas.text(
                pos2(x, top + 21.0),
                Align2::LEFT_TOP,
                &headline.value,
                data_strong(26.0),
                p.text,
            );
            let unit = canvas.text(
                pos2(value.right() + 3.0, value.bottom() - 5.0),
                Align2::LEFT_BOTTOM,
                &headline.unit,
                data_font(text::BODY),
                p.text_secondary,
            );
            // The figure is also the button that sorts the table by its direction.
            let area = Rect::from_min_max(
                pos2(x - 4.0, top + 4.0),
                pos2(unit.right() + 4.0, top + 54.0),
            );
            let Some(column) = headline.column else {
                canvas.describe(area, ("headline", label), &spoken);
                x = unit.right() + space::LG;
                continue;
            };
            let id = canvas.ui.scope_id().with(("headline", label));
            let response = canvas.ui.interact(area, id, Sense::click());
            response.widget_info(|| {
                let sorting = if window.table.sort == column {
                    "applications are sorted by it"
                } else {
                    "sort applications"
                };
                let name = format!("{spoken}, {sorting}");
                egui::WidgetInfo::labeled(egui::Role::Button, true, name)
            });
            if response.has_focus() {
                slothbar_theme::focus_ring(canvas.ui.painter(), area, p);
            }
            if response.clicked() {
                window.table.sort_by(column);
            }
            // Room for the widest rate, so that the second figure does not move.
            x = (x + 92.0).max(unit.right() + space::LG);
        } else {
            let value = canvas.text(
                pos2(x, top + 6.0),
                Align2::LEFT_TOP,
                &headline.value,
                data_strong(text::HERO),
                p.text,
            );
            let unit = canvas.text(
                pos2(value.right() + 1.0, value.bottom() - 7.0),
                Align2::LEFT_BOTTOM,
                &headline.unit,
                data_strong(20.0),
                p.text,
            );
            canvas.describe(value.union(unit), "headline", &spoken);
            x = unit.right() + space::LG;
        }
    }
    // They are only known for now, and beside an earlier reading they would look like part of it.
    if live {
        facts(canvas, content, x, top);
    }
    let two_rows = facts_per_row(content) < content.facts.len();
    canvas.y = top + if two_rows { 76.0 } else { 60.0 };
}

fn facts_per_row(content: &Content) -> usize {
    match content.facts.len() {
        count @ 0..=4 => count,
        count => count.div_ceil(2),
    }
}

/// Facts in columns of two, aligned to the right. Those that do not fit are left out from the
/// left.
fn facts(canvas: &Canvas<'_>, content: &Content, left_limit: f32, top: f32) {
    let p = canvas.p;
    let facts = &content.facts;
    let per_row = facts_per_row(content);
    if per_row == 0 {
        return;
    }
    let mut right = canvas.right();
    for column in (0..per_row).rev() {
        let cells = || facts.iter().skip(column).step_by(per_row).enumerate();
        let width = cells()
            .map(|(_, fact)| {
                canvas
                    .width_of(&fact.label, data_font(text::CAPTION))
                    .max(canvas.width_of(&fact.value, data_font(text::TABLE)))
            })
            .fold(0.0, f32::max);
        let left = right - width;
        if left < left_limit {
            break;
        }
        for (row, fact) in cells() {
            let y = top + 8.0 + row as f32 * 33.0;
            let label = canvas.text(
                pos2(left, y),
                Align2::LEFT_TOP,
                &fact.label,
                data_font(text::CAPTION),
                p.text_tertiary,
            );
            let value = canvas.text(
                pos2(left, y + 14.0),
                Align2::LEFT_TOP,
                &fact.value,
                data_font(text::TABLE),
                p.text,
            );
            let said = if fact.value == content::MISSING {
                "not reported"
            } else {
                &fact.value
            };
            let spoken = format!("{}: {said}", fact.label);
            let response = canvas.describe(label.union(value), ("fact", &fact.label), &spoken);
            match &fact.hint {
                Some(hint) => {
                    response.on_hover_text(hint);
                }
                None if fact.value == content::MISSING => {
                    response.on_hover_text("Not reported");
                }
                None => {}
            }
        }
        right = left - space::XL;
    }
}

/// Collects the graph's lines, resampled only when there is something new.
fn graphs(window: &mut Window, inputs: &Inputs<'_>) -> Vec<Series> {
    let sources: Vec<super::Series> = match window.kind {
        OverlayKind::Cpu => vec![super::Series::Metric(LayoutMetric::Cpu)],
        OverlayKind::Gpu => window
            .gpu
            .iter()
            .map(|id| super::Series::Gpu(id.clone()))
            .collect(),
        OverlayKind::Memory => vec![super::Series::Metric(LayoutMetric::Memory)],
        OverlayKind::Disk => vec![super::Series::Metric(LayoutMetric::Disk)],
        OverlayKind::Network | OverlayKind::Inspector => vec![
            super::Series::Metric(LayoutMetric::Download),
            super::Series::Metric(LayoutMetric::Upload),
        ],
    };
    let topic = match window.kind {
        OverlayKind::Cpu => Topic::Cpu,
        OverlayKind::Gpu => Topic::Gpu,
        OverlayKind::Memory => Topic::Memory,
        OverlayKind::Disk => Topic::DiskActivity,
        OverlayKind::Network | OverlayKind::Inspector => Topic::Network,
    };
    // The seconds keep the axis moving when nothing new arrives.
    let key = (
        inputs.snapshot.sequence,
        inputs.now.monotonic.as_secs(),
        window.range,
        window.gpu.clone(),
    );
    if window.graphs.key.as_ref() != Some(&key) {
        let sampling = &inputs.settings.sampling;
        window.graphs.series = sources
            .iter()
            .map(|source| {
                resample(
                    &(inputs.history)(source),
                    inputs.now,
                    window.range,
                    sampling.interval(topic, false),
                    sampling.interval(topic, true).mul_f32(2.5),
                )
            })
            .collect();
        window.graphs.key = Some(key);
    }
    window.graphs.series.clone()
}

fn past_headlines(
    kind: OverlayKind,
    graphs: &[Series],
    at: Duration,
    inputs: &Inputs<'_>,
) -> Vec<Headline> {
    let values: Option<Vec<f32>> = graphs.iter().map(|series| series.at(at)).collect();
    let Some(values) = values else {
        return Vec::new();
    };
    match (kind, values.as_slice()) {
        (OverlayKind::Network, [received, transmitted]) => rate_headlines(
            slothbar_core::sample::TransferRate {
                received: f64::from(*received),
                transmitted: f64::from(*transmitted),
            },
            inputs.settings.units,
        ),
        (OverlayKind::Disk, [rate]) => vec![content::disk_headline(
            "Read and write",
            None,
            f64::from(*rate),
            inputs.settings.units,
        )],
        (_, [percent]) => vec![Headline {
            metric: colors(kind)[0],
            label: None,
            column: None,
            value: format!("{percent:.0}"),
            unit: "%".to_owned(),
        }],
        _ => Vec::new(),
    }
}

/// Says which moment is shown, what the reading is now, and offers the way back.
fn back_to_now(
    window: &mut Window,
    canvas: &mut Canvas<'_>,
    at: Duration,
    content: &Content,
    inputs: &Inputs<'_>,
) {
    let current = content
        .headlines
        .iter()
        .map(|headline| {
            let space = if headline.unit == "%" { "" } else { " " };
            format!("{}{space}{}", headline.value, headline.unit)
        })
        .collect::<Vec<_>>()
        .join(", ");
    let ago = duration_text(inputs.now.monotonic.saturating_sub(at));
    let center = canvas.y + 10.0;
    let line = format!("{ago} ago. Now {current}");
    let area = canvas.clipped(
        pos2(canvas.left(), center),
        canvas.right() - canvas.left() - 80.0,
        &line,
        data_font(text::TABLE),
        canvas.p.text_secondary,
    );
    canvas.describe(area, "moment", &line);
    if canvas
        .link(pos2(canvas.right(), center), "Back to now")
        .clicked()
    {
        window.cursor = None;
    }
    canvas.y += 24.0;
}

fn history(
    window: &mut Window,
    canvas: &mut Canvas<'_>,
    metrics: &[Metric],
    graphs: &[Series],
    inputs: &Inputs<'_>,
) {
    let p = canvas.p;
    let center = canvas.y + 12.0;
    range_buttons(
        canvas,
        canvas.left(),
        center,
        &HistoryRange::ALL,
        &mut window.range,
    );
    let legend: &[&str] = match window.kind {
        OverlayKind::Network => &["Down", "Up"],
        OverlayKind::Disk => &["Read and write"],
        _ => &[],
    };
    if !legend.is_empty() {
        let mut x = canvas.right();
        for (metric, label) in metrics.iter().zip(legend).rev() {
            let rect = canvas.text(
                pos2(x, center),
                Align2::RIGHT_CENTER,
                *label,
                data_font(text::CAPTION),
                p.text_secondary,
            );
            let swatch =
                Rect::from_min_size(pos2(rect.left() - 14.0, center - 1.5), vec2(10.0, 3.0));
            canvas
                .ui
                .painter()
                .rect_filled(swatch, 0.0, metric.color(p));
            x = swatch.left() - space::MD;
        }
    }
    canvas.y += 32.0;

    let units = inputs.settings.units;
    let disk = window.kind == OverlayKind::Disk;
    let (max, axis) = if disk {
        // File managers count in bytes, whatever is chosen for the network.
        let bytes = UnitFormat {
            rate: RateUnit::Bytes,
            ..units
        };
        let highest = graphs.iter().map(Series::max).fold(0.0, f32::max);
        rate_axis(highest.max(LEAST_DISK_SCALE), bytes)
    } else if metrics.len() == 1 {
        (100.0, ["100".to_owned(), "50".to_owned(), "0".to_owned()])
    } else {
        rate_axis(graphs.iter().map(Series::max).fold(0.0, f32::max), units)
    };
    let label_width = axis
        .iter()
        .map(|label| canvas.width_of(label, data_font(text::AXIS)))
        .fold(20.0, f32::max);
    let rect = Rect::from_min_max(
        pos2(canvas.left(), canvas.y),
        pos2(
            canvas.right() - label_width - space::SM,
            canvas.y + GRAPH_HEIGHT,
        ),
    );
    let lines: Vec<Line<'_>> = graphs
        .iter()
        .zip(metrics)
        .map(|(series, metric)| Line {
            series,
            color: metric.color(p),
        })
        .collect();
    let describe = |at: Duration| {
        let ago = duration_text(inputs.now.monotonic.saturating_sub(at));
        let values: Option<Vec<f32>> = graphs.iter().map(|series| series.at(at)).collect();
        match values.as_deref() {
            Some([rate]) if disk => format!(
                "{} read and written {ago} ago",
                disk_rate(f64::from(*rate), units)
            ),
            Some([percent]) => format!("{percent:.0}% {ago} ago"),
            Some([received, transmitted]) => format!(
                "↓ {}  ↑ {}  {ago} ago",
                units.rate(f64::from(*received)),
                units.rate(f64::from(*transmitted))
            ),
            _ => format!("Not measured {ago} ago"),
        }
    };
    graph(
        canvas,
        rect,
        &Graph {
            name: "History",
            lines: &lines,
            max,
            axis: Some(axis),
            describe: &describe,
        },
        &mut window.cursor,
    );
    for (x, align, label) in [
        (
            rect.left(),
            Align2::LEFT_TOP,
            format!("{} ago", duration_text(window.range.duration())),
        ),
        (rect.right(), Align2::RIGHT_TOP, "now".to_owned()),
    ] {
        canvas.text(
            pos2(x, rect.bottom() + 2.0),
            align,
            label,
            data_font(text::AXIS),
            p.text_tertiary,
        );
    }
    canvas.y = rect.bottom() + 20.0;
}

/// A round top for a rate axis, in the units the user reads.
fn rate_axis(highest: f32, units: UnitFormat) -> (f32, [String; 3]) {
    use slothbar_core::units::UnitBase;
    let factor = match units.rate {
        RateUnit::Bits => 8.0,
        RateUnit::Bytes => 1.0,
    };
    let step: f64 = match units.base {
        UnitBase::Decimal => 1000.0,
        UnitBase::Binary => 1024.0,
    };
    // An idle line keeps a scale of at least 100 kbps, so that background chatter looks small.
    let shown = f64::from(highest).max(12_500.0) * factor;
    let scale = step.powf(shown.log(step).floor());
    let top = round_up(shown / scale) * scale / factor;
    let whole = UnitFormat {
        precision: if round_up(shown / scale) % 2.0 == 0.0 {
            0
        } else {
            1
        },
        ..units
    };
    let label = |rate: f64| whole.rate(rate).replace(".0 ", " ");
    (top as f32, [label(top), label(top / 2.0), "0".to_owned()])
}

fn detail(canvas: &mut Canvas<'_>, detail: &Detail, shared: &mut Shared<'_>) {
    match detail {
        Detail::None => {}
        Detail::Cores(cores) => core_bars(canvas, cores),
        Detail::Engines(engines) => engine_bars(canvas, engines),
        Detail::Memory {
            in_use,
            compressed,
            cached,
        } => memory_bar(canvas, *in_use, *compressed, *cached),
        Detail::Disks {
            health,
            text,
            hint,
            link,
        } => {
            disks_health(canvas, health, shared);
            disk_use_row(canvas, text, hint, link, shared);
        }
        Detail::Connection {
            icon: image,
            address,
            public_address,
            hidden,
            details,
        } => {
            connection(canvas, *image, address, *hidden, details, shared);
            if let Some(address) = public_address {
                public_address_row(canvas, address, *hidden);
            }
            speed_test_row(canvas, shared);
        }
    }
}

fn core_bars(canvas: &mut Canvas<'_>, cores: &[(Option<f32>, Option<CoreKind>)]) {
    if cores.is_empty() {
        return;
    }
    let p = canvas.p;
    let color = Metric::Cpu.color(p);
    let count = cores.len() as f32;
    let hybrid = cores.iter().any(|core| core.1 != cores[0].1);
    let width = canvas.right() - canvas.left();
    let gap = match cores.len() {
        0..=48 => 3.0,
        49..=128 => 1.0,
        _ => 0.0,
    };
    // A wider space separates performance cores from efficiency cores.
    let changes = cores
        .windows(2)
        .filter(|pair| pair[0].1 != pair[1].1)
        .count() as f32;
    let bar = (width - gap * (count - 1.0) - 6.0 * changes) / count;
    let mut x = canvas.left();
    for (index, (percent, kind)) in cores.iter().enumerate() {
        if index > 0 && cores[index - 1].1 != *kind {
            x += 6.0;
        }
        let track = Rect::from_min_size(pos2(x, canvas.y), vec2(bar, 26.0));
        canvas.ui.painter().rect_filled(track, 0.0, p.sunken);
        if let Some(percent) = percent {
            let height = track.height() * (percent / 100.0).clamp(0.0, 1.0);
            canvas.ui.painter().rect_filled(
                Rect::from_min_max(pos2(track.left(), track.bottom() - height), track.max),
                0.0,
                color,
            );
        }
        x += bar + gap;
    }
    let label = if hybrid {
        let of_kind = |kind| cores.iter().filter(|core| core.1 == Some(kind)).count();
        format!(
            "Per thread: {} performance, {} efficiency",
            of_kind(CoreKind::Performance),
            of_kind(CoreKind::Efficiency)
        )
    } else {
        format!("Per thread, 0 to {}", cores.len() - 1)
    };
    let busiest = cores
        .iter()
        .enumerate()
        .filter_map(|(index, core)| Some((index, core.0?)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or_else(String::new, |(index, percent)| {
            format!("Busiest: {index}, {percent:.0}%")
        });
    let area = Rect::from_min_size(pos2(canvas.left(), canvas.y), vec2(width, 44.0));
    caption_row(canvas, 29.0, &label, &busiest);
    canvas.describe(area, "cores", &format!("{label}. {busiest}"));
    canvas.y += 51.0;
}

fn caption_row(canvas: &Canvas<'_>, offset: f32, left: &str, right: &str) {
    let (font, color) = (data_font(text::CAPTION), canvas.p.text_tertiary);
    let right = canvas.text(
        pos2(canvas.right(), canvas.y + offset),
        Align2::RIGHT_TOP,
        right,
        font.clone(),
        color,
    );
    canvas.clipped(
        pos2(canvas.left(), right.center().y),
        right.left() - space::SM - canvas.left(),
        left,
        font,
        color,
    );
}

fn engine_bars(canvas: &mut Canvas<'_>, engines: &[(&'static str, Option<f32>)]) {
    let p = canvas.p;
    let gap = space::MD;
    let needed = engines
        .iter()
        .map(|(name, _)| {
            canvas.width_of(name, data_font(text::CAPTION))
                + space::XS
                + canvas.width_of("100%", data_font(text::CAPTION))
        })
        .fold(1.0, f32::max);
    let room = canvas.right() - canvas.left();
    let fitting = (((room + gap) / (needed + gap)) as usize).max(1);
    let rows = engines.len().div_ceil(fitting).max(1);
    let per_row = engines.len().div_ceil(rows).max(1);
    let width = (room - gap * (per_row as f32 - 1.0)) / per_row as f32;
    let top = canvas.y;
    let mut spoken = "Engines".to_owned();
    for (index, (name, percent)) in engines.iter().enumerate() {
        let left = canvas.left() + (index % per_row) as f32 * (width + gap);
        canvas.y = top + (index / per_row) as f32 * 28.0;
        let value = percent.map_or_else(|| "–".to_owned(), |percent| format!("{percent:.0}%"));
        canvas.text(
            pos2(left, canvas.y),
            Align2::LEFT_TOP,
            *name,
            data_font(text::CAPTION),
            p.text_secondary,
        );
        canvas.text(
            pos2(left + width, canvas.y),
            Align2::RIGHT_TOP,
            &value,
            data_font(text::CAPTION),
            p.text,
        );
        let track = Rect::from_min_size(pos2(left, canvas.y + 17.0), vec2(width, 4.0));
        canvas.ui.painter().rect_filled(track, 0.0, p.sunken);
        if let Some(percent) = percent {
            let filled = track.width() * (percent / 100.0).clamp(0.0, 1.0);
            canvas.ui.painter().rect_filled(
                Rect::from_min_size(track.min, vec2(filled, track.height())),
                0.0,
                Metric::Gpu.color(p),
            );
        }
        let said = percent.map_or_else(|| "not reported".to_owned(), |_| value.clone());
        spoken.push_str(&format!(", {name} {said}"));
    }
    let area = Rect::from_min_max(
        pos2(canvas.left(), top),
        pos2(canvas.right(), canvas.y + 21.0),
    );
    canvas.describe(area, "engines", &spoken);
    canvas.y += 32.0;
}

fn memory_bar(canvas: &mut Canvas<'_>, in_use: f32, compressed: Option<f32>, cached: Option<f32>) {
    let p = canvas.p;
    let color = Metric::Ram.color(p);
    let track = Rect::from_min_max(
        pos2(canvas.left(), canvas.y),
        pos2(canvas.right(), canvas.y + 8.0),
    );
    canvas.ui.painter().rect_filled(track, 0.0, p.sunken);
    let mix = |amount: f32| p.panel.lerp_to_gamma(color, amount);
    let parts: Vec<(&str, f32, Color32)> = [
        ("In use", Some(in_use), color),
        ("Compressed", compressed, mix(0.65)),
        ("Cached", cached, mix(0.35)),
    ]
    .into_iter()
    .filter_map(|(name, part, color)| Some((name, part?, color)))
    .collect();
    let mut x = track.left();
    for (_, part, color) in &parts {
        let width = (track.width() * part).max(0.0);
        // A one-pixel space keeps neighbors apart without relying on color.
        let drawn = Rect::from_min_size(
            pos2(x, track.top()),
            vec2((width - 1.0).max(0.0), track.height()),
        );
        canvas.ui.painter().rect_filled(drawn, 0.0, *color);
        x += width;
    }
    let free = 1.0 - parts.iter().map(|(_, part, _)| part).sum::<f32>();
    let mut x = track.left();
    let mut spoken = "Memory".to_owned();
    // Cache that the system does not report is part of what looks free.
    let rest = if cached.is_some() {
        "Free"
    } else {
        "Available"
    };
    for (name, part, color) in parts.into_iter().chain([(rest, free.max(0.0), p.sunken)]) {
        let swatch = Rect::from_min_size(pos2(x, track.bottom() + 8.0), vec2(8.0, 8.0));
        canvas.ui.painter().rect_filled(swatch, 0.0, color);
        canvas.ui.painter().rect_stroke(
            swatch,
            0.0,
            egui::Stroke::new(stroke::HAIRLINE, p.border),
            egui::StrokeKind::Inside,
        );
        let label = canvas.text(
            pos2(swatch.right() + space::XS, swatch.center().y),
            Align2::LEFT_CENTER,
            name,
            data_font(text::CAPTION),
            p.text_secondary,
        );
        x = label.right() + space::LG;
        spoken.push_str(&format!(", {name} {:.0}%", part * 100.0));
    }
    canvas.describe(
        Rect::from_min_max(track.min, pos2(track.right(), track.bottom() + 18.0)),
        "memory-parts",
        &spoken,
    );
    canvas.y = track.bottom() + 26.0;
}

fn connection(
    canvas: &mut Canvas<'_>,
    image: Icon,
    address: &Reading<String>,
    hidden: bool,
    details: &[String],
    shared: &mut Shared<'_>,
) {
    let p = canvas.p;
    let center = canvas.y + 11.0;
    icon(
        canvas.ui.painter(),
        image,
        pos2(canvas.left(), center - 7.0),
        14.0,
        p.text_secondary,
    );
    let label = canvas.text(
        pos2(canvas.left() + 20.0, center),
        Align2::LEFT_CENTER,
        "Local IP",
        data_font(text::TABLE),
        p.text_secondary,
    );
    let value = match address {
        _ if hidden => "Hidden",
        Reading::Available(address) => address,
        Reading::Unavailable(_) => "Not reported",
    };
    // Room for the button after the address, with space on both sides.
    let room = canvas.right() - label.right() - 48.0;
    let needed = canvas.width_of(value, data_font(text::TABLE));
    // The address comes first. Details that do not fit are left out, the last ones first.
    let mut shown = details;
    let mut right = shown.join("   ");
    while !shown.is_empty()
        && canvas.width_of(&right, data_font(text::TABLE)) + needed > room - space::SM
    {
        shown = &shown[..shown.len() - 1];
        right = shown.join("   ");
    }
    let address = canvas.clipped(
        pos2(label.right() + space::SM, center),
        room + space::MD,
        value,
        data_font(text::TABLE),
        p.text,
    );
    canvas
        .describe(
            label.union(address),
            "address",
            &format!("Local IP {value}"),
        )
        .on_hover_text(value);
    let eye = Rect::from_center_size(pos2(address.right() + 17.0, center), vec2(24.0, 24.0));
    let name = if hidden {
        "Show addresses"
    } else {
        "Hide addresses"
    };
    if canvas
        .icon_button(eye, Icon::HideDetails, name, Some(hidden))
        .clicked()
    {
        shared.actions.push(Action::SetPrivacyMode(!hidden));
    }
    let rect = canvas.text(
        pos2(canvas.right(), center),
        Align2::RIGHT_CENTER,
        &right,
        data_font(text::TABLE),
        p.text_secondary,
    );
    if !details.is_empty() {
        let all = details.join("   ");
        canvas
            .describe(rect, "connection", &all)
            .on_hover_text(&all);
    }
    canvas.y += 28.0;
}

const EXTRA_ROW_HEIGHT: f32 = 22.0;

/// Draws a label and a value below the local address. The value ends before `right`.
fn extra_row(canvas: &Canvas<'_>, name: &str, value: &str, right: f32) -> Rect {
    let center = canvas.y + 7.0;
    let label = canvas.text(
        pos2(canvas.left() + 20.0, center),
        Align2::LEFT_CENTER,
        name,
        data_font(text::TABLE),
        canvas.p.text_secondary,
    );
    let left = label.right() + space::SM;
    let value = canvas.clipped(
        pos2(left, center),
        right - left,
        value,
        data_font(text::TABLE),
        canvas.p.text,
    );
    label.union(value)
}

fn public_address_row(canvas: &mut Canvas<'_>, address: &Reading<String>, hidden: bool) {
    let (value, hint) = match address {
        _ if hidden => ("Hidden", None),
        Reading::Available(address) => (address.as_str(), None),
        Reading::Unavailable(reason) => {
            (content::short_reason(reason.kind), reason.detail.as_deref())
        }
    };
    let area = extra_row(canvas, "Public IP", value, canvas.right());
    let response = canvas.describe(area, "public address", &format!("Public IP {value}"));
    if let Some(hint) = hint {
        response.on_hover_text(hint);
    }
    canvas.y += EXTRA_ROW_HEIGHT;
}

fn speed_test_row(canvas: &mut Canvas<'_>, shared: &mut Shared<'_>) {
    let inputs = shared.inputs;
    let units = inputs.settings.units;
    let Some((value, age)) = content::speed_test(inputs.speed_test, inputs.now, units) else {
        return;
    };
    let end = pos2(canvas.right(), canvas.y + 7.0);
    let right = if inputs.speed_test.running.is_some() {
        let stop = canvas.link(end, "Stop");
        if stop.clicked() {
            shared.actions.push(Action::StopSpeedTest);
        }
        stop.rect
    } else {
        canvas.text(
            end,
            Align2::RIGHT_CENTER,
            &age,
            data_font(text::TABLE),
            canvas.p.text_secondary,
        )
    };
    let area = extra_row(canvas, "Speed test", &value, right.left() - space::SM);
    let spoken = format!("Speed test, {value} {age}");
    canvas
        .describe(area, "speed test", spoken.trim_end())
        .on_hover_text(&value);
    canvas.y += EXTRA_ROW_HEIGHT;
}

/// The columns of the disks, from the right: title, what it means, and width.
const DISK_COLUMNS: [(&str, &str, f32); 4] = [
    ("Temp", "Temperature", 46.0),
    (
        "TBW",
        "Everything written to the disk since it was made (total bytes written)",
        66.0,
    ),
    ("Life left", "How much of its rated life is left", 58.0),
    ("Health", "What the disk reports about its own state", 56.0),
];
const DISK_ROW_HEIGHT: f32 = 20.0;

/// A small table with the health of the disks. The name of a disk leads to its details.
fn disks_health(canvas: &mut Canvas<'_>, health: &DisksHealth, shared: &mut Shared<'_>) {
    let p = canvas.p;
    let (left, right) = (canvas.left(), canvas.right());
    if let Some((text, hint)) = &health.missing {
        let center = canvas.y + 10.0;
        let area = canvas.clipped(
            pos2(left, center),
            right - left,
            text,
            data_font(text::TABLE),
            p.text_secondary,
        );
        let response = canvas.describe(area, "disk health", text);
        if let Some(hint) = hint {
            response.on_hover_text(hint);
        }
        canvas.y += EXTRA_ROW_HEIGHT;
        return;
    }

    let center = canvas.y + 7.0;
    let caption = data_font(text::CAPTION);
    let mut x = right;
    for (title, meaning, width) in DISK_COLUMNS {
        let at = pos2(x, center);
        let area = canvas.text(
            at,
            Align2::RIGHT_CENTER,
            title,
            caption.clone(),
            p.text_secondary,
        );
        canvas
            .describe(area, ("disk column", title), meaning)
            .on_hover_text(meaning);
        x -= width;
    }
    let names_end = x - space::SM;
    let title = if health.more > 0 {
        format!("Disks, {} more", health.more)
    } else {
        "Disk".to_owned()
    };
    canvas.text(
        pos2(left, center),
        Align2::LEFT_CENTER,
        title,
        caption,
        p.text_secondary,
    );
    canvas.y += 16.0;

    for disk in &health.rows {
        let center = canvas.y + DISK_ROW_HEIGHT / 2.0;
        let row = Rect::from_min_max(
            pos2(left - space::XS, canvas.y),
            pos2(right + space::XS, canvas.y + DISK_ROW_HEIGHT),
        );
        let words: Vec<_> = disk
            .hint
            .lines()
            .map(|line| line.trim_end_matches('.'))
            .collect();
        let spoken = format!("Details of {}", words.join(", "));
        let response = canvas
            .button_with_id(("disk", &disk.id), row, &spoken, None)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&disk.hint);
        if response.clicked() {
            shared
                .actions
                .push(Action::OpenDisks(Some(disk.id.clone())));
        }
        canvas.clipped(
            pos2(left, center),
            names_end - left,
            &disk.name,
            data_font(text::TABLE),
            p.accent,
        );
        if let Some(silent) = &disk.silent {
            canvas.text(
                pos2(right, center),
                Align2::RIGHT_CENTER,
                silent,
                data_font(text::TABLE),
                p.text_secondary,
            );
        } else {
            let mut x = right;
            for (index, (_, _, width)) in DISK_COLUMNS.iter().enumerate() {
                // The cells go from left to right, and the columns from the right.
                let value = &disk.cells[DISK_COLUMNS.len() - 1 - index];
                let is_status = index == DISK_COLUMNS.len() - 1;
                let color = match disk.status {
                    Some(status) if is_status => status_color(status, p),
                    _ => p.text,
                };
                let font = if is_status { data_strong } else { data_font };
                canvas.text(
                    pos2(x, center),
                    Align2::RIGHT_CENTER,
                    value,
                    font(text::TABLE),
                    color,
                );
                x -= width;
            }
        }
        canvas.y += DISK_ROW_HEIGHT;
    }
    if let Some((status, finding)) = &health.finding {
        let area = canvas.clipped(
            pos2(left, canvas.y + 9.0),
            right - left,
            finding,
            data_font(text::TABLE),
            status_color(*status, p),
        );
        canvas
            .describe(area, "disk finding", finding)
            .on_hover_text(finding);
        canvas.y += DISK_ROW_HEIGHT;
    }
    canvas.y += space::XS;
}

const fn status_color(status: DiskStatus, p: &Palette) -> Color32 {
    match status {
        DiskStatus::Good => p.ok,
        DiskStatus::Caution => p.warning,
        DiskStatus::Bad => p.critical,
    }
}

/// One line on what was read and written in longer times, with a way to the details.
fn disk_use_row(
    canvas: &mut Canvas<'_>,
    text: &str,
    hint: &str,
    link: &str,
    shared: &mut Shared<'_>,
) {
    let center = canvas.y + 10.0;
    let link = canvas.link(pos2(canvas.right(), center), link);
    if link.clicked() {
        shared.actions.push(Action::OpenDisks(None));
    }
    let area = canvas.clipped(
        pos2(canvas.left(), center),
        link.rect.left() - canvas.left() - space::SM,
        text,
        data_font(text::TABLE),
        canvas.p.text_secondary,
    );
    canvas.describe(area, "disk use", text).on_hover_text(hint);
    canvas.y += EXTRA_ROW_HEIGHT;
}

/// Draws the table for now or for the selected moment. Returns the footer that explains it.
fn applications(
    window: &mut Window,
    canvas: &mut Canvas<'_>,
    foot: f32,
    content: &Content,
    shared: &mut Shared<'_>,
) -> String {
    let inputs = shared.inputs;
    let recorded;
    let mut footer = content.footer.clone();
    let mut last_row = None;
    let apps: &[Application] = if let Some(at) = window.cursor {
        match past::at(
            inputs.activity,
            at,
            window.range.resolution(),
            inputs.settings,
        ) {
            Ok(past) => {
                footer = past.footer();
                recorded = past.apps;
                &recorded
            }
            Err(notice) => {
                past::explain(canvas, &notice, shared.actions);
                return "Click \"Back to now\" for current applications".to_owned();
            }
        }
    } else {
        if let Some(notice) = table_notice(window.kind, inputs, shared.apps) {
            let measured = shared.apps.iter().any(|app| match window.kind {
                OverlayKind::Gpu => app.usage.gpu.value().is_some(),
                OverlayKind::Network => app.usage.network.value().is_some(),
                OverlayKind::Disk => app.usage.disk_read.value().is_some(),
                _ => true,
            });
            let offered = window.kind == OverlayKind::Network
                && matches!(inputs.app_speeds, AppSpeeds::Offered | AppSpeeds::Stopped);
            if !measured && !offered {
                // A list without a single value would answer nothing.
                canvas.y += space::MD;
                canvas.notice_block(&notice);
                return footer;
            }
            if offered {
                offer_app_speeds(canvas, &notice, shared);
            } else {
                canvas.notice_line(&notice);
            }
        }
        last_row = unattributed(window.kind, inputs);
        if window.kind == OverlayKind::Network
            && let Some((_, table)) = &inputs.snapshot.process_network.last_good
            && table.dropped_events > 0
        {
            footer = "Windows left out some transfers, so these speeds are too low".to_owned();
        }
        shared.apps
    };

    let relevant: Vec<_>;
    let apps = match window.kind {
        // Programs that never touch the GPU or the network would only be noise.
        OverlayKind::Gpu if apps.iter().any(|app| app.usage.gpu.value().is_some()) => {
            relevant = apps
                .iter()
                .filter(|app| {
                    app.usage.gpu.value().is_some_and(|gpu| {
                        gpu.engine.is_some()
                            || gpu.percent.value() != Some(&0.0)
                            || gpu.dedicated.value().is_some_and(|bytes| *bytes > 0)
                            || gpu.shared.value().is_some_and(|bytes| *bytes > 0)
                    })
                })
                .cloned()
                .collect();
            &relevant
        }
        OverlayKind::Network if apps.iter().any(|app| app.usage.network.value().is_some()) => {
            relevant = apps
                .iter()
                .filter(|app| {
                    app.usage.network.value().is_some_and(|network| {
                        network.connections.value().is_some_and(|count| *count > 0)
                            || network
                                .received
                                .value()
                                .into_iter()
                                .chain(network.transmitted.value())
                                .any(|bytes| *bytes > 0)
                            || network
                                .rate
                                .value()
                                .is_some_and(|rate| rate.received + rate.transmitted > 0.0)
                    })
                })
                .cloned()
                .collect();
            &relevant
        }
        OverlayKind::Disk => {
            let used = |app: &&Application| {
                let usage = &app.usage;
                let rates = [&usage.disk_read, &usage.disk_write];
                let totals = [&usage.disk_read_total, &usage.disk_write_total];
                rates
                    .iter()
                    .any(|rate| rate.value().is_some_and(|rate| *rate > 0.0))
                    || totals
                        .iter()
                        .any(|total| total.value().is_some_and(|total| *total > 0))
            };
            relevant = apps.iter().filter(used).cloned().collect();
            &relevant
        }
        _ => apps,
    };
    if window.kind == OverlayKind::Memory {
        let private = apps
            .iter()
            .any(|app| app.usage.private_memory.value().is_some());
        let how = if private {
            "Private memory. Memory shared with others is left out"
        } else {
            "Shared memory counts in every application that uses it"
        };
        footer = if window.cursor.is_some() {
            format!("{footer}. {how}")
        } else {
            how.to_owned()
        };
    }
    if window.kind == OverlayKind::Cpu
        && window.cursor.is_none()
        && let Some(unlisted) = unlisted_cpu(apps, inputs)
    {
        footer = format!("{unlisted:.0}% is not listed, such as short programs and system work");
    }

    let memory = inputs
        .snapshot
        .memory
        .last_good
        .as_ref()
        .map(|(_, memory)| memory.total);
    let units = inputs.settings.units;
    let trend = shared.trend;
    let live = window.cursor.is_none() && window.kind == OverlayKind::Memory;
    let growth = |app: ProcessKey| {
        let bytes = live.then(|| trend.growth(app)).flatten()?;
        Some(format!(
            "Grew by {} over 5 minutes. This is not proof of a leak",
            memory_text(units, bytes)
        ))
    };
    let output = table(
        canvas,
        foot,
        &mut window.table,
        TableView {
            apps,
            columns: columns(window.kind),
            totals: Totals { units, memory },
            names: shared.names,
            catalog: inputs.catalog,
            row_height: inputs.density.row_height(),
            last_row,
            growth: &growth,
            empty: match window.kind {
                OverlayKind::Gpu => "No application is using the GPU",
                OverlayKind::Network => "No application is using the network",
                OverlayKind::Disk => "No application has used a disk",
                _ => "No applications",
            },
            processes: false,
            // What ran earlier may be gone, and its process ids can be in use again.
            may_end: if window.cursor.is_none() {
                inputs.may_end
            } else {
                &|_, _| false
            },
        },
    );
    shared.inspect = output.open.or(shared.inspect);
    if let Some(row) = output.end {
        window.question = EndQuestion::new(row, shared);
    }
    footer
}

/// Why the table is missing something that this overlay is about.
fn table_notice(kind: OverlayKind, inputs: &Inputs<'_>, apps: &[Application]) -> Option<Notice> {
    let snapshot = inputs.snapshot;
    let max_age = |topic| inputs.settings.sampling.max_age(topic);
    if snapshot.processes.last_good.is_none() {
        return snapshot
            .processes
            .reading
            .reason()
            .map(|reason| explain(reason, "This computer"));
    }
    let reason = match kind {
        OverlayKind::Gpu => snapshot
            .process_gpu
            .fresh(inputs.now, max_age(Topic::ProcessGpu))
            .reason()
            .cloned(),
        OverlayKind::Disk if apps.iter().any(|app| app.usage.disk_read.value().is_some()) => None,
        OverlayKind::Disk => apps
            .iter()
            .find_map(|app| app.usage.disk_read.reason().cloned()),
        OverlayKind::Network if inputs.app_speeds == AppSpeeds::Asking => {
            // Known at once, before the next sample repeats it.
            return Some(
                Notice::new(Level::Info, "Waiting for your answer to the Windows prompt")
                    .detail("Connections are counted either way."),
            );
        }
        OverlayKind::Network => match snapshot
            .process_network
            .fresh(inputs.now, max_age(Topic::ProcessNetwork))
        {
            // The provider works and may still be allowed to count connections only.
            Reading::Available(table) => table
                .entries
                .iter()
                .map(|entry| &entry.rate)
                // Perhaps nothing has a connection right now.
                .chain([&table.unattributed])
                .find_map(|rate| rate.reason().cloned())
                .filter(|_| {
                    table
                        .entries
                        .iter()
                        .all(|entry| entry.rate.value().is_none())
                }),
            Reading::Unavailable(reason) => Some(reason),
        },
        _ => None,
    }?;
    let mut notice = explain(&reason, "This computer");
    notice.title = match reason.kind {
        slothbar_core::UnavailableKind::Pending => "Measuring applications".to_owned(),
        slothbar_core::UnavailableKind::PermissionDenied => {
            "Use per application needs a permission".to_owned()
        }
        _ => "Use per application is not reported".to_owned(),
    };
    Some(notice)
}

/// The part of the processor use that no listed application explains, in percent. Programs that
/// start and end between two samples are in the total but never in the list.
///
/// The total and the applications are not measured at the same instant, so a small difference
/// means nothing and is left out.
fn unlisted_cpu(apps: &[Application], inputs: &Inputs<'_>) -> Option<f32> {
    const NOTABLE: f32 = 5.0;
    let max_age = inputs.settings.sampling.max_age(Topic::Cpu);
    let cpu = inputs.snapshot.cpu.fresh(inputs.now, max_age);
    let total = *cpu.value()?.utilization.value()?;
    let mut measured = apps
        .iter()
        .filter_map(|app| app.usage.cpu.value().copied())
        .peekable();
    measured.peek()?;
    let unlisted = total - measured.sum::<f32>();
    (unlisted >= NOTABLE).then_some(unlisted)
}

fn unattributed(
    kind: OverlayKind,
    inputs: &Inputs<'_>,
) -> Option<(&'static str, Vec<(AppColumn, String)>)> {
    if kind != OverlayKind::Network {
        return None;
    }
    let network = inputs.snapshot.process_network.fresh(
        inputs.now,
        inputs.settings.sampling.max_age(Topic::ProcessNetwork),
    );
    let table = network.value()?;
    let units = inputs.settings.units;
    let mut cells = Vec::new();
    if let Reading::Available(rate) = table.unattributed {
        let text = |rate: f64| {
            if rate == 0.0 {
                "0".to_owned()
            } else {
                units.rate(rate)
            }
        };
        cells.push((AppColumn::Download, text(rate.received)));
        cells.push((AppColumn::Upload, text(rate.transmitted)));
    }
    if table.unattributed_connections > 0 {
        cells.push((
            AppColumn::Connections,
            table.unattributed_connections.to_string(),
        ));
    }
    (!cells.is_empty()).then_some(("Unattributed", cells))
}

fn draw_footer(
    canvas: &Canvas<'_>,
    top: f32,
    text_left: &str,
    content: &Content,
    inputs: &Inputs<'_>,
) {
    let p = canvas.p;
    canvas.rule(top, p.border);
    let center = top + FOOTER_HEIGHT / 2.0;
    let age = content.measured_at.map_or_else(String::new, |at| {
        format!("Updated {}", age_text(inputs.now.elapsed_since(at)))
    });
    let right = canvas.text(
        pos2(canvas.right(), center),
        Align2::RIGHT_CENTER,
        &age,
        data_font(text::CAPTION),
        p.text_tertiary,
    );
    let width = right.left() - canvas.left() - space::MD;
    let left = canvas.clipped(
        pos2(canvas.left(), center),
        width,
        text_left,
        data_font(text::CAPTION),
        p.text_tertiary,
    );
    let response = canvas.describe(left.union(right), "footer", &format!("{text_left}. {age}"));
    if canvas.width_of(text_left, data_font(text::CAPTION)) > width {
        response.on_hover_text(text_left);
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::units::UnitFormat;

    use super::*;

    #[test]
    fn rate_axes_are_round_in_the_units_shown() {
        // 14 MB/s is 112 Mbps.
        let (top, labels) = rate_axis(14_000_000.0, UnitFormat::default());
        assert_eq!(labels, ["150 Mbps", "75 Mbps", "0"]);
        assert!((f64::from(top) - 18_750_000.0).abs() < 1.0);
        let (_, idle) = rate_axis(0.0, UnitFormat::default());
        assert_eq!(idle[0], "100 kbps");
    }
}
