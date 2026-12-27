//! The CPU overlay drawn in egui from the design tokens, with invented sample data.
//!
//!     cargo run -p slothbar-theme --example cpu_overlay -- [light|dark|contrast] [out.png]
//!
//! With a path it saves one frame and exits.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Painter, Rect, Sense, Stroke, StrokeKind, ViewportCommand, pos2, vec2,
};
use slothbar_theme::tokens::{overlay, radius, space, stroke, text};
use slothbar_theme::{
    Density, Icon, Metric, Mode, Palette, apply, data_font, data_strong, hang_line, icon, install_fonts, plot, ui_font,
    ui_medium,
};

struct Row {
    name: &'static str,
    children: u32,
    depth: u8,
    cpu: f32,
    memory: &'static str,
    threads: u32,
    pid: Option<u32>,
}

const fn row(
    name: &'static str,
    children: u32,
    depth: u8,
    cpu: f32,
    memory: &'static str,
    threads: u32,
    pid: Option<u32>,
) -> Row {
    Row { name, children, depth, cpu, memory, threads, pid }
}

const ROWS: [Row; 7] = [
    row("Visual Studio Code", 0, 0, 9.4, "2.1 GB", 184, Some(11204)),
    row("Extension host", 0, 1, 5.1, "820 MB", 38, Some(11880)),
    row("Language server", 0, 1, 2.6, "610 MB", 24, Some(12416)),
    row("9 more processes", 0, 1, 1.7, "720 MB", 122, None),
    row("Google Chrome", 23, 0, 6.8, "3.4 GB", 412, Some(8832)),
    row("Windows Explorer", 0, 0, 1.9, "212 MB", 96, Some(5120)),
    row("Antimalware Service", 0, 0, 1.6, "188 MB", 41, Some(3984)),
];
const TILES: [Color32; 7] = [
    Color32::from_rgb(58, 110, 165),
    Color32::TRANSPARENT,
    Color32::TRANSPARENT,
    Color32::TRANSPARENT,
    Color32::from_rgb(181, 118, 42),
    Color32::from_rgb(122, 127, 58),
    Color32::from_rgb(92, 107, 102),
];
const THREADS: [f32; 16] = [31., 22., 40., 18., 12., 28., 52., 14., 20., 9., 33., 16., 25., 11., 38., 15.];

struct Demo {
    mode: Mode,
    out: Option<String>,
    frame: u32,
    history: Vec<Option<f32>>,
}

impl eframe::App for Demo {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let p = self.mode.palette();
        let full = ui.max_rect();
        let painter = ui.painter().clone();
        painter.rect(
            full.shrink(0.5),
            CornerRadius::same(radius::SURFACE as u8),
            p.panel,
            Stroke::new(stroke::HAIRLINE, p.border_strong),
            StrokeKind::Inside,
        );
        draw(ui, &painter, full.shrink(1.0), p, &self.history);

        let Some(path) = self.out.clone() else { return };
        self.frame += 1;
        if self.frame == 3 {
            let ctx = ui.ctx().clone();
            ui.ctx().request_screenshot(move |shot| {
                let [w, h] = shot.resolution();
                image::save_buffer(&path, shot.as_raw(), w as u32, h as u32, image::ColorType::Rgba8)
                    .expect("save screenshot");
                ctx.send_viewport_cmd(ViewportCommand::Close);
            });
        }
        ui.ctx().request_repaint();
    }
}

fn label(g: &Painter, x: f32, y: f32, align: Align2, s: impl ToString, font: FontId, color: Color32) -> Rect {
    g.text(pos2(x, y), align, s, font, color)
}

fn draw(ui: &mut egui::Ui, g: &Painter, r: Rect, p: &Palette, history: &[Option<f32>]) {
    let (l, right) = (r.left() + space::LG, r.right() - space::LG);
    let cpu = Metric::Cpu.color(p);
    let mut y = r.top();

    // title row, 36 px
    icon(g, Icon::Cpu, pos2(l, y + 10.0), 16.0, cpu);
    let t = label(g, l + 23.0, y + 18.0, Align2::LEFT_CENTER, "CPU", ui_medium(text::BODY), p.text);
    label(
        g,
        t.right() + 7.0,
        y + 18.0,
        Align2::LEFT_CENTER,
        "AMD Ryzen 7 7840HS",
        ui_font(text::CAPTION),
        p.text_secondary,
    );
    for (i, ic) in [Icon::Close, Icon::OpenDashboard, Icon::Pin].into_iter().enumerate() {
        let hit = Rect::from_min_size(pos2(r.right() - 32.0 - 33.0 * i as f32, y + 5.0), vec2(26.0, 26.0));
        let resp = ui.interact(hit, ui.scope_id().with(i), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, ["Close", "Open dashboard", "Pin"][i]));
        if resp.hovered() {
            g.rect_filled(hit, radius::CONTROL, p.hover);
        }
        if resp.has_focus() {
            slothbar_theme::focus_ring(g, hit, p);
        }
        icon(g, ic, hit.min + vec2(5.0, 5.0), 16.0, p.text_secondary);
    }
    y += 36.0;
    hang_line(g, pos2(r.left(), y), r.width(), cpu);
    y += stroke::BAR;

    // the reading hangs from the bar
    let big = label(g, l, y + 6.0, Align2::LEFT_TOP, "24", data_strong(text::HERO), p.text);
    label(g, big.right() + 1.0, big.bottom() - 7.0, Align2::LEFT_BOTTOM, "%", data_strong(20.0), p.text);
    let mut x = right;
    for (k, v) in [("Cores", "8 / 16 threads"), ("Temp", "61 °C"), ("Clock", "3.92 GHz")] {
        let w = g.layout_no_wrap(v.into(), data_font(text::TABLE), p.text).size().x;
        x -= w;
        label(g, x, y + 8.0, Align2::LEFT_TOP, k, data_font(text::CAPTION), p.text_tertiary);
        label(g, x, y + 23.0, Align2::LEFT_TOP, v, data_font(text::TABLE), p.text);
        x -= 18.0;
    }
    y += 58.0;

    // range
    let mut x = l;
    for (i, s) in ["60 s", "5 min", "15 min", "1 h", "24 h"].into_iter().enumerate() {
        let on = i == 1;
        let font = if on { data_strong(text::TABLE) } else { data_font(text::TABLE) };
        let color = if on { p.text } else { p.text_secondary };
        let galley = g.layout_no_wrap(s.into(), font, color);
        let cell = Rect::from_min_size(pos2(x, y), vec2(galley.size().x + 16.0, 22.0));
        if on {
            g.rect_filled(cell, radius::CONTROL, p.selected);
        }
        g.galley(cell.center() - galley.size() / 2.0, galley, color);
        x = cell.right() + space::HAIR;
    }
    y += 30.0;

    // history
    let chart = Rect::from_min_max(pos2(l, y), pos2(right - 26.0, y + 76.0));
    for (f, s) in [(0.0, "100"), (0.5, "50"), (1.0, "0")] {
        let ly = (chart.top() + chart.height() * f).round() + 0.5;
        if f < 1.0 {
            g.hline(chart.x_range(), ly, Stroke::new(stroke::HAIRLINE, p.grid));
        }
        label(
            g,
            right,
            ly.clamp(chart.top() + 5.0, chart.bottom() - 5.0),
            Align2::RIGHT_CENTER,
            s,
            data_font(text::AXIS),
            p.text_tertiary,
        );
    }
    plot(g, chart, history, 100.0, cpu);
    label(g, chart.left(), chart.bottom() + 2.0, Align2::LEFT_TOP, "5 min ago", data_font(text::AXIS), p.text_tertiary);
    label(g, chart.right(), chart.bottom() + 2.0, Align2::RIGHT_TOP, "now", data_font(text::AXIS), p.text_tertiary);
    y = chart.bottom() + 24.0;

    // one bar per thread
    let w = (right - l - 3.0 * 15.0) / 16.0;
    for (i, v) in THREADS.into_iter().enumerate() {
        let track = Rect::from_min_size(pos2(l + i as f32 * (w + 3.0), y), vec2(w, 26.0));
        g.rect_filled(track, 0.0, p.sunken);
        g.rect_filled(Rect::from_min_max(pos2(track.left(), track.bottom() - 26.0 * v / 100.0), track.max), 0.0, cpu);
    }
    label(g, l, y + 29.0, Align2::LEFT_TOP, "Per thread, 0 to 15", data_font(text::CAPTION), p.text_tertiary);
    label(g, right, y + 29.0, Align2::RIGHT_TOP, "Busiest: thread 6, 52%", data_font(text::CAPTION), p.text_tertiary);
    y += 53.0;

    // search
    let search = Rect::from_min_max(pos2(l, y), pos2(right, y + 26.0));
    g.rect_stroke(search, radius::CONTROL, Stroke::new(stroke::HAIRLINE, p.border_strong), StrokeKind::Inside);
    icon(g, Icon::Search, search.min + vec2(8.0, 6.0), 14.0, p.text_tertiary);
    label(
        g,
        l + 28.0,
        search.center().y,
        Align2::LEFT_CENTER,
        "Search applications",
        data_font(text::TABLE),
        p.text_tertiary,
    );
    y += 30.0;

    // table
    let cols = [right - 154.0, right - 100.0, right - 50.0, right];
    label(g, l, y + 12.0, Align2::LEFT_CENTER, "Application", data_font(text::TABLE), p.text_secondary);
    icon(g, Icon::ChevronDown, pos2(cols[0] - 11.0, y + 7.0), 11.0, p.text);
    label(g, cols[0] - 14.0, y + 12.0, Align2::RIGHT_CENTER, "CPU %", data_strong(text::TABLE), p.text);
    for (c, s) in cols[1..].iter().zip(["Memory", "Threads", "PID"]) {
        label(g, *c, y + 12.0, Align2::RIGHT_CENTER, s, data_font(text::TABLE), p.text_secondary);
    }
    y += 24.0;
    g.hline(r.x_range(), y.round() + 0.5, Stroke::new(stroke::HAIRLINE, p.border));
    let foot = r.bottom() - 26.0;
    for (i, a) in ROWS.iter().enumerate() {
        let line = Rect::from_min_size(pos2(r.left(), y + 1.0), vec2(r.width(), Density::Compact.row_height() - 1.0));
        if line.bottom() > foot {
            break;
        }
        if i == 0 {
            g.rect_filled(line, 0.0, p.selected);
        }
        let cy = line.center().y;
        let ink = if a.depth == 0 { p.text } else { p.text_secondary };
        if a.depth == 0 {
            if i == 0 || a.children > 0 {
                icon(
                    g,
                    if i == 0 { Icon::ChevronDown } else { Icon::ChevronRight },
                    pos2(l, cy - 6.0),
                    12.0,
                    p.text_tertiary,
                );
            }
            let tile = Rect::from_center_size(pos2(l + 26.0, cy), vec2(16.0, 16.0));
            g.rect_filled(tile, radius::CONTROL, TILES[i]);
            label(g, tile.center().x, cy, Align2::CENTER_CENTER, &a.name[..1], data_strong(text::AXIS), Color32::WHITE);
        }
        let n = label(g, l + 40.0, cy, Align2::LEFT_CENTER, a.name, data_font(text::TABLE), ink);
        if a.children > 0 {
            label(g, n.right() + 6.0, cy, Align2::LEFT_CENTER, a.children, data_font(text::TABLE), p.text_tertiary);
        }
        let strong = if a.depth == 0 { data_strong(text::TABLE) } else { data_font(text::TABLE) };
        label(g, cols[0], cy, Align2::RIGHT_CENTER, format!("{:.1}", a.cpu), strong, ink);
        label(g, cols[1], cy, Align2::RIGHT_CENTER, a.memory, data_font(text::TABLE), ink);
        label(g, cols[2], cy, Align2::RIGHT_CENTER, a.threads, data_font(text::TABLE), ink);
        if let Some(pid) = a.pid {
            label(g, cols[3], cy, Align2::RIGHT_CENTER, pid, data_font(text::TABLE), ink);
        }
        g.hline(r.x_range(), line.bottom().round() + 0.5, Stroke::new(stroke::HAIRLINE, p.grid));
        y += Density::Compact.row_height();
    }

    g.hline(r.x_range(), foot.round() + 0.5, Stroke::new(stroke::HAIRLINE, p.border));
    label(
        g,
        l,
        foot + 13.0,
        Align2::LEFT_CENTER,
        "CPU % is the share of all 16 threads.",
        data_font(text::CAPTION),
        p.text_tertiary,
    );
    label(g, right, foot + 13.0, Align2::RIGHT_CENTER, "Sample data", data_font(text::CAPTION), p.text_tertiary);
}

/// A repeatable made-up trace with one spike and one stretch of missing samples.
fn sample_history() -> Vec<Option<f32>> {
    let mut seed = 7u32;
    let mut drift = 0.0f32;
    (0..300)
        .map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            drift = drift * 0.8 + ((seed >> 16) as f32 / 65535.0 - 0.5) * 7.0;
            let edge = |c: f32| 1.0 / (1.0 + (-(i as f32 - c) / 2.0).exp());
            let v = 22.0 + drift + 68.0 * (edge(188.0) - edge(219.0));
            (!(84..98).contains(&i)).then_some(v.clamp(0.0, 100.0))
        })
        .collect()
}

fn main() -> eframe::Result {
    let mut args = std::env::args().skip(1);
    let mode = match args.next().as_deref() {
        Some("dark") => Mode::Dark,
        Some("contrast") => Mode::HighContrast,
        _ => Mode::Light,
    };
    let out = args.next();
    let size = vec2(overlay::WIDTH, overlay::HEIGHT);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(size).with_decorations(false).with_transparent(true),
        ..Default::default()
    };
    eframe::run_native(
        "SlothBar CPU overlay sample",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            apply(&cc.egui_ctx, mode, Density::Compact, false);
            Ok(Box::new(Demo { mode, out, frame: 0, history: sample_history() }))
        }),
    )
}
